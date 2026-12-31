//! A plan's preview: the pods it replaces, the data and the fields it removes. It predicts no
//! node fit: a full node shows as the rollout's reason after apply. The pods a plan adds are
//! dry-run and held against the project's quotas.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Pod, ResourceQuota};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    fn cluster(quota_used: &str) -> MemoryCluster {
        let namespace: Namespace =
            serde_json::from_value(json!({"metadata": {"name": "shop"}})).unwrap();
        let web: Deployment = serde_json::from_value(json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "41"},
            "spec": {
                "replicas": 1,
                "selector": {"matchLabels": {"app": "web"}},
                "strategy": {"type": "RollingUpdate",
                    "rollingUpdate": {"maxSurge": "25%", "maxUnavailable": "25%"}},
                "template": {
                    "metadata": {"labels": {"app": "web"}},
                    "spec": {
                        "containers": [{"name": "app", "image": "example/app:1",
                            "resources": {"requests": {"cpu": "200m", "memory": "128Mi"}},
                            "env": [{"name": "MODE", "value": "production"}],
                            "volumeMounts": [{"name": "cache", "mountPath": "/cache"}]}],
                        "volumes": [{"name": "cache", "emptyDir": {}}]
                    }
                }
            }
        }))
        .unwrap();
        let quota: ResourceQuota = serde_json::from_value(json!({
            "metadata": {"name": "compute", "namespace": "shop"},
            "status": {"hard": {"requests.cpu": "1"}, "used": {"requests.cpu": quota_used}}
        }))
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
                ..Identity::default()
            },
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![web],
                    pods: pods("web", 1, &json!({"cpu": "200m", "memory": "128Mi"})),
                    ..NamespaceObjects::default()
                },
            )]),
            resource_quotas: BTreeMap::from([("shop".to_owned(), vec![quota])]),
            ..State::default()
        })
    }

    async fn preview(cluster: &MemoryCluster, changes: Value) -> Value {
        let app = app(cluster);
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({ "changes": changes })),
        )
        .await;
        assert_eq!(status.as_u16(), 200, "{body}");
        body["preview"].clone()
    }

    fn workload() -> Value {
        json!({"kind": "Deployment", "name": "web"})
    }

    async fn refused(cluster: &MemoryCluster, changes: Value) -> Value {
        let (status, body) = send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({ "changes": changes })),
        )
        .await;
        assert_eq!(status.as_u16(), 403, "{body}");
        body
    }

    fn scale(replicas: u32) -> Value {
        json!([{"op": "scale", "workload": workload(), "replicas": replicas}])
    }

    #[tokio::test]
    async fn a_scale_within_the_quota_is_previewed_without_a_fit_verdict() {
        let preview = preview(&cluster("700m"), scale(2)).await;
        assert_eq!(preview["rollouts"][0]["actions"], json!(["scale"]));
        assert_eq!(preview["rollouts"][0]["fromReplicas"], 1);
        assert_eq!(preview.get("fit"), None, "{preview}");
        assert_eq!(preview["dataLoss"], json!([]));
    }

    /// Two more pods of 200m go past a quota of 1 CPU with 700m used: the plan is refused at the
    /// scale, with the quota's numbers.
    #[tokio::test]
    async fn a_scale_past_the_quota_is_refused_at_its_change() {
        let problem = refused(&cluster("700m"), scale(3)).await;
        assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
        assert_eq!(problem["at"]["change"], 0, "{problem}");
        assert_eq!(
            problem["why"]["params"],
            json!({"quota": "compute", "resource": "requests.cpu", "hard": "1", "used": "700m"})
        );
    }

    /// `count` running pods of the Deployment `name`, each with `asks` as its requests.
    fn pods(name: &str, count: usize, asks: &Value) -> Vec<Pod> {
        let pod = |i: usize| {
            json!({
                "metadata": {"name": format!("{name}-abc-{i}"), "namespace": "shop",
                    "labels": {"pod-template-hash": "abc"},
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                        "name": format!("{name}-abc"), "uid": "o", "controller": true}]},
                "spec": {"containers": [{"name": "app", "resources": {"requests": asks}}]},
                "status": {"phase": "Running"}
            })
        };
        (0..count)
            .map(|i| serde_json::from_value(pod(i)).unwrap())
            .collect()
    }

    /// `web` runs three pods of 200m and `api` one of 200m. The quota `compute` is full with these
    /// four; `roomy` is not.
    fn full() -> MemoryCluster {
        let cluster = cluster("800m");
        let asks = json!({"cpu": "200m", "memory": "128Mi"});
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            let mut api = shop.deployments[0].clone();
            api.metadata.name = Some("api".to_owned());
            shop.deployments[0].spec.as_mut().unwrap().replicas = Some(3);
            shop.deployments.push(api);
            shop.pods = [pods("web", 3, &asks), pods("api", 1, &asks)].concat();
            let quota = |name: &str, hard: Value, used: Value| {
                serde_json::from_value(json!({"metadata": {"name": name, "namespace": "shop"},
                    "status": {"hard": hard, "used": used}}))
                .unwrap()
            };
            s.resource_quotas.insert(
                "shop".to_owned(),
                vec![
                    quota("roomy", json!({"pods": "50"}), json!({"pods": "4"})),
                    quota(
                        "compute",
                        json!({"requests.cpu": "800m"}),
                        json!({"requests.cpu": "800m"}),
                    ),
                ],
            );
        });
        cluster
    }

    /// kube-apiserver refuses one more pod of `name`, as `status`.
    fn refuses_pod(cluster: &MemoryCluster, name: &str, code: u16, reason: &str, message: &str) {
        let status = zeabur_core::problem::Status::new(code, reason, message);
        cluster.update(|s| {
            s.admission_refusals
                .insert(format!("Pod/{name}-dry-run-"), status);
        });
    }

    const NO_ROOM: &str = "pods \"api-dry-run\" is forbidden: exceeded quota: compute, requested: \
                           requests.cpu=200m, used: requests.cpu=800m, limited: requests.cpu=800m";

    fn scaled(name: &str, replicas: u32) -> Value {
        json!({"op": "scale", "workload": {"kind": "Deployment", "name": name},
               "replicas": replicas})
    }

    fn asks(name: &str, cpu: &str) -> Value {
        json!({"op": "resources", "workload": {"kind": "Deployment", "name": name},
               "requests": {"cpu": cpu}})
    }

    /// Two pods go and two come: the quota that is full before is full after.
    #[tokio::test]
    async fn pods_that_the_plan_removes_make_room_for_those_it_adds() {
        let gone = json!({"op": "delete", "name": "web",
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"},
            "resourceVersion": "41"});
        for changes in [
            json!([scaled("web", 1), scaled("api", 3)]),
            json!([scaled("api", 3), scaled("web", 1)]),
            json!([scaled("api", 4), gone]),
            json!([scaled("api", 2), asks("web", "100m")]),
        ] {
            let cluster = full();
            refuses_pod(&cluster, "api", 403, "Forbidden", NO_ROOM);
            preview(&cluster, changes).await;
        }
    }

    /// One pod goes and two come: the refusal is at the workload that grows, wherever it is in the
    /// plan, and names the quota that is full.
    #[tokio::test]
    async fn a_refusal_is_at_the_change_that_adds_more_than_the_plan_removes() {
        for (changes, at) in [
            (json!([scaled("web", 2), scaled("api", 3)]), 1),
            (json!([scaled("api", 3), scaled("web", 2)]), 0),
            (json!([asks("web", "150m"), scaled("api", 3)]), 1),
        ] {
            let cluster = full();
            refuses_pod(&cluster, "api", 403, "Forbidden", NO_ROOM);
            let problem = refused(&cluster, changes).await;
            assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
            assert_eq!(problem["at"]["change"], at, "{problem}");
            assert_eq!(
                problem["why"]["params"],
                json!({"quota": "compute", "resource": "requests.cpu", "hard": "800m",
                       "used": "800m"})
            );
        }
    }

    /// `web` and `api` have one pod each, with 200m that a `LimitRange` gave it, and the quota
    /// `compute` is full with the two. The template of `web` has `containers` more, and `web`
    /// `replicas`.
    fn defaulted(web: &Value, replicas: i32) -> MemoryCluster {
        let cluster = cluster("400m");
        let asks = json!({"cpu": "200m", "memory": "128Mi"});
        let running = usize::try_from(replicas).unwrap();
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            let mut api = shop.deployments[0].clone();
            api.metadata.name = Some("api".to_owned());
            let template = |d: &mut Deployment, resources: &Value| {
                let spec = d.spec.as_mut().unwrap().template.spec.as_mut().unwrap();
                spec.containers[0].resources = serde_json::from_value(resources.clone()).unwrap();
            };
            template(&mut api, &json!({"requests": {"memory": "128Mi"}}));
            template(&mut shop.deployments[0], web);
            shop.deployments[0].spec.as_mut().unwrap().replicas = Some(replicas);
            shop.deployments.push(api);
            shop.pods = [pods("web", running, &asks), pods("api", 1, &asks)].concat();
            let quota = json!({"metadata": {"name": "compute", "namespace": "shop"},
                "status": {"hard": {"requests.cpu": "400m"}, "used": {"requests.cpu": "400m"}}});
            s.resource_quotas.insert(
                "shop".to_owned(),
                vec![serde_json::from_value(quota).unwrap()],
            );
        });
        for name in ["web", "api"] {
            let message = NO_ROOM.replace("800m", "400m");
            refuses_pod(&cluster, name, 403, "Forbidden", &message);
        }
        cluster
    }

    fn requests(name: &str, requests: &Value) -> Value {
        json!({"op": "resources", "workload": {"kind": "Deployment", "name": name},
               "requests": requests})
    }

    /// The new pods of `web` get the CPU of the `LimitRange` again, so they free none.
    #[tokio::test]
    async fn an_amount_that_the_template_leaves_out_makes_no_room() {
        let cluster = defaulted(&json!({"requests": {"memory": "128Mi"}}), 1);
        let changes = json!([
            requests("web", &json!({"memory": "64Mi"})),
            scaled("api", 2)
        ]);
        let problem = refused(&cluster, changes).await;
        assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
        assert_eq!(problem["at"]["change"], 1, "{problem}");
    }

    /// A limit without a request is the request too.
    #[tokio::test]
    async fn an_amount_that_the_template_states_makes_room() {
        let api = requests("api", &json!({"cpu": "300m"}));
        let cluster = defaulted(&json!({"requests": {"memory": "128Mi"}}), 1);
        let web = requests("web", &json!({"cpu": "100m"}));
        preview(&cluster, json!([web, api])).await;

        let cluster = defaulted(&json!({"limits": {"cpu": "200m"}}), 1);
        let web = json!({"op": "resources", "workload": {"kind": "Deployment", "name": "web"},
                         "limits": {"cpu": "100m"}});
        preview(&cluster, json!([web, api])).await;
        let more = requests("api", &json!({"cpu": "350m"}));
        assert_eq!(
            refused(&cluster, json!([web, more])).await["at"]["change"],
            1
        );
    }

    /// The first pod of `web` would get its CPU from the `LimitRange`.
    #[tokio::test]
    async fn a_refusal_stands_for_a_first_pod_that_leaves_out_an_amount() {
        let cluster = defaulted(&json!({}), 0);
        let api = requests("api", &json!({"cpu": "150m"}));
        let problem = refused(&cluster, json!([api, scaled("web", 1)])).await;
        assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
        assert_eq!(problem["at"]["change"], 1, "{problem}");
    }

    /// The replicas stay, so the full quota does not stop a smaller reservation.
    #[tokio::test]
    async fn a_smaller_request_is_allowed_beside_an_amount_that_is_not_known() {
        let cluster = defaulted(&json!({"requests": {"memory": "128Mi"}}), 1);
        let smaller = json!([requests("web", &json!({"memory": "64Mi"}))]);
        preview(&cluster, smaller).await;

        let cluster = defaulted(&json!({"requests": {"cpu": "200m"}}), 1);
        with_runtime_class(&cluster);
        preview(&cluster, json!([asks("web", "100m")])).await;
    }

    /// The memory of the new pod comes from the `LimitRange`, and its CPU is more than before or
    /// was not stated.
    #[tokio::test]
    async fn a_refusal_stands_for_a_larger_request_beside_an_amount_that_is_left_out() {
        for (before, cpu) in [
            (json!({"requests": {"cpu": "200m"}}), "300m"),
            (json!({}), "300m"),
        ] {
            let cluster = defaulted(&before, 1);
            cluster.update(|s| {
                let mut memory = read_quota(&json!([]), "requests.memory", "1Gi");
                memory.metadata.name = Some("memory".to_owned());
                s.resource_quotas.get_mut("shop").unwrap().push(memory);
            });
            let problem = refused(&cluster, json!([asks("web", cpu)])).await;
            assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
            assert_eq!(problem["at"]["change"], 0, "{problem}");
        }
    }

    fn with_runtime_class(cluster: &MemoryCluster) {
        cluster.update(|s| {
            for workload in &mut s.objects.get_mut("shop").unwrap().deployments {
                let template = &mut workload.spec.as_mut().unwrap().template;
                template.spec.as_mut().unwrap().runtime_class_name = Some("gvisor".to_owned());
            }
        });
    }

    /// The four pods of 200m fill the quota of 800m, and the `RuntimeClass` can add an overhead to
    /// each.
    #[tokio::test]
    async fn a_refusal_stands_for_a_pod_with_a_runtime_class() {
        let changes = json!([scaled("web", 0), scaled("api", 4)]);
        let cluster = full();
        refuses_pod(&cluster, "api", 403, "Forbidden", NO_ROOM);
        preview(&cluster, changes.clone()).await;
        with_runtime_class(&cluster);
        let problem = refused(&cluster, changes).await;
        assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
        assert_eq!(problem["at"]["change"], 1, "{problem}");
    }

    /// kube-apiserver names one full quota. The plan makes room in that one, but nothing tells
    /// whether it does in the other.
    #[tokio::test]
    async fn a_refusal_stands_beside_a_quota_for_some_pods_only() {
        let cluster = full();
        refuses_pod(&cluster, "api", 403, "Forbidden", NO_ROOM);
        let changes = json!([scaled("web", 1), scaled("api", 3)]);
        let add = |scopes: Value, resource: &str| {
            let mut quota = read_quota(&scopes, resource, "4");
            quota.metadata.name = Some("other".to_owned());
            cluster.update(|s| {
                let quotas = s.resource_quotas.get_mut("shop").unwrap();
                quotas.retain(|q| q.metadata.name.as_deref() != Some("other"));
                quotas.push(quota);
            });
        };
        for resource in ["count/secrets", "services", "requests.storage"] {
            add(json!([]), resource);
            preview(&cluster, changes.clone()).await;
        }
        for (scopes, resource) in [
            (json!(["NotTerminating"]), "requests.cpu"),
            (json!([]), "requests.ephemeral-storage"),
        ] {
            add(scopes, resource);
            let problem = refused(&cluster, changes.clone()).await;
            assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
            assert_eq!(problem["at"]["change"], 1, "{problem}");
        }
    }

    /// What the plan removes is not known to make room in a quota for some pods only, nor for a
    /// resource other than CPU, memory and pods, so kube-apiserver's answer stands.
    #[tokio::test]
    async fn a_refusal_that_the_plan_cannot_judge_stands() {
        for (scopes, resource, used) in [
            (json!(["NotTerminating"]), "requests.cpu", "800m"),
            (json!([]), "requests.example.com/gpu", "4"),
        ] {
            let cluster = full();
            cluster.update(|s| {
                let quota = read_quota(&scopes, resource, used);
                s.resource_quotas.insert("shop".to_owned(), vec![quota]);
            });
            let message = format!(
                "pods \"api-dry-run\" is forbidden: exceeded quota: compute, requested: \
                 {resource}=1, used: {resource}={used}, limited: {resource}={used}"
            );
            refuses_pod(&cluster, "api", 403, "Forbidden", &message);
            let problem = refused(&cluster, json!([scaled("web", 1), scaled("api", 3)])).await;
            assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
            assert_eq!(problem["at"]["change"], 1, "{problem}");
        }
    }

    fn read_quota(scopes: &Value, resource: &str, amount: &str) -> ResourceQuota {
        serde_json::from_value(json!({"metadata": {"name": "compute", "namespace": "shop"},
            "spec": {"scopes": scopes},
            "status": {"hard": {resource: amount}, "used": {resource: amount}}}))
        .unwrap()
    }

    /// Each scale fits alone. The first one is admitted, so the refusal is at the second.
    #[tokio::test]
    async fn of_two_scales_that_fit_alone_the_second_is_refused() {
        let cluster = full();
        cluster.update(|s| {
            let quota = &mut s.resource_quotas.get_mut("shop").unwrap()[1];
            let status = quota.status.as_mut().unwrap();
            status.hard = serde_json::from_value(json!({"requests.cpu": "1"})).unwrap();
        });
        for one in [scaled("web", 4), scaled("api", 2)] {
            preview(&cluster, json!([one])).await;
        }
        let problem = refused(&cluster, json!([scaled("web", 4), scaled("api", 2)])).await;
        assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
        assert_eq!(problem["at"]["change"], 1, "{problem}");
    }

    /// The replicas stay and each reserves more.
    #[tokio::test]
    async fn a_larger_request_is_held_to_the_quota() {
        let problem = refused(&full(), json!([asks("api", "300m")])).await;
        assert_eq!(problem["kind"], "quota-exceeded", "{problem}");
        assert_eq!(problem["at"]["change"], 0, "{problem}");
        preview(&full(), json!([asks("web", "100m"), scaled("web", 6)])).await;
    }

    /// A `LimitRange` maximum refuses the Pod, and its default limit makes a request above it
    /// invalid. Neither shows in the Deployment's own dry run.
    #[tokio::test]
    async fn a_request_that_the_limit_range_does_not_allow_refuses_the_plan() {
        for (code, reason, kind, words) in [
            (
                403,
                "Forbidden",
                "policy-denied",
                "maximum cpu usage per Container is 250m, but request is 300m",
            ),
            (
                422,
                "Invalid",
                "invalid",
                "must be less than or equal to cpu limit of 250m",
            ),
        ] {
            let cluster = cluster("0");
            refuses_pod(&cluster, "web", code, reason, words);
            let (_, problem) = send(
                &app(&cluster),
                "POST",
                "/api/v1/projects/shop/plan",
                Some(&json!({"changes": [asks("web", "300m")]})),
            )
            .await;
            assert_eq!(problem["kind"], kind, "{problem}");
            assert_eq!(problem["at"]["change"], 0, "{problem}");
            assert!(problem.to_string().contains(words), "{problem}");
        }
    }

    /// A roll replaces pods without adding any, so a full quota does not refuse it.
    #[tokio::test]
    async fn a_roll_is_not_held_to_the_quota() {
        let preview = preview(
            &cluster("1"),
            json!([{"op": "env", "workload": workload(),
                "changes": [{"op": "set", "name": "MODE", "value": "maintenance"}]}]),
        )
        .await;
        assert_eq!(preview["rollouts"][0]["actions"], json!(["roll"]));
    }

    /// A person who may not create Pods cannot dry-run one, so the quota is not known and the
    /// plan goes on.
    #[tokio::test]
    async fn without_the_right_to_create_pods_a_scale_is_not_held_to_the_quota() {
        let cluster = cluster("700m");
        cluster.update(|s| {
            s.forbidden_writes.insert("Pod/web-dry-run-".to_owned());
            s.refused_rights.insert("create pods".to_owned());
        });
        let preview = preview(&cluster, scale(3)).await;
        assert_eq!(preview["rollouts"][0]["actions"], json!(["scale"]));
    }

    /// Pod Security admits a Deployment and refuses its Pods; the plan is refused at the change.
    #[tokio::test]
    async fn a_pod_that_pod_security_refuses_refuses_the_plan() {
        let cluster = cluster("0");
        cluster.update(|s| {
            s.admission_refusals.insert(
                "Pod/web-dry-run-".to_owned(),
                zeabur_core::problem::Status::new(
                    403,
                    "Forbidden",
                    "pods \"web-dry-run\" is forbidden: violates PodSecurity \"restricted:latest\": \
                     runAsNonRoot != true",
                ),
            );
        });
        let problem = refused(&cluster, scale(2)).await;
        assert_eq!(problem["kind"], "policy-denied", "{problem}");
        assert_eq!(problem["at"]["change"], 0, "{problem}");
    }

    #[tokio::test]
    async fn a_roll_names_its_fields_and_the_empty_dir_it_loses() {
        let preview = preview(
            &cluster("0"),
            json!([{"op": "env", "workload": workload(),
                "changes": [{"op": "set", "name": "MODE", "value": "maintenance"}]}]),
        )
        .await;
        let rollout = &preview["rollouts"][0];
        assert_eq!(rollout["actions"], json!(["roll"]));
        assert_eq!(rollout["strategy"], "RollingUpdate");
        assert_eq!(rollout["downtime"], false);
        assert_eq!(
            rollout["fields"],
            json!(["spec.template.spec.containers[name=app].env[name=MODE].value"])
        );
        assert_eq!(
            preview["dataLoss"],
            json!([{"kind": "emptyDir", "workload": workload(), "volume": "cache",
                "mountPaths": ["/cache"]}])
        );
        assert_eq!(preview["removals"], json!([]));
    }

    /// The dry run answers with the strategy, and the changed container's readiness probe holds the
    /// old pod until the new command works.
    #[tokio::test]
    async fn a_start_command_warns_when_the_old_pods_do_not_wait_for_it() {
        let checked = json!({"tcpSocket": {"port": 80}});
        for (strategy, probe, replicas, warned) in [
            ("RollingUpdate", json!(null), 1, Some("noReadinessProbe")),
            ("RollingUpdate", checked.clone(), 1, None),
            ("Recreate", checked, 1, Some("stopsFirst")),
            ("Recreate", json!(null), 0, None),
        ] {
            let cluster = cluster("0");
            cluster.update(|s| {
                let spec = s.objects.get_mut("shop").unwrap().deployments[0]
                    .spec
                    .as_mut()
                    .unwrap();
                spec.replicas = Some(replicas);
                if strategy == "Recreate" {
                    spec.strategy = serde_json::from_value(json!({"type": strategy})).unwrap();
                }
                spec.template.spec.as_mut().unwrap().containers[0].readiness_probe =
                    serde_json::from_value(probe.clone()).unwrap();
            });
            let (_, body) = send(
                &app(&cluster),
                "POST",
                "/api/v1/projects/shop/plan",
                Some(
                    &json!({"changes": [{"op": "startCommand", "workload": workload(),
                    "set": {"type": "shell", "line": "exec web"}}]}),
                ),
            )
            .await;
            let expected: Vec<Value> = warned
                .iter()
                .map(|reason| {
                    json!({"type": "commandUnproven", "workload": workload(), "reason": reason})
                })
                .collect();
            assert_eq!(
                body["warnings"],
                json!(expected),
                "{strategy} {probe}: {body}"
            );
        }
    }

    #[tokio::test]
    async fn a_roll_says_whether_the_serving_container_has_a_readiness_check() {
        let probe = json!({"tcpSocket": {"port": 80}});
        let side =
            |probe: &Value| json!({"name": "side", "image": "side:1", "readinessProbe": probe});
        let web = |probe: &Value| {
            json!({"name": "web", "image": "web:1", "ports": [{"containerPort": 80}],
                "readinessProbe": probe})
        };
        for (containers, ready) in [
            (json!([side(&probe), web(&json!(null))]), false),
            (json!([side(&json!(null)), web(&probe)]), true),
            (json!([side(&probe)]), true),
        ] {
            let cluster = cluster("0");
            cluster.update(|s| {
                let deployment = &mut s.objects.get_mut("shop").unwrap().deployments[0];
                let spec = deployment
                    .spec
                    .as_mut()
                    .unwrap()
                    .template
                    .spec
                    .as_mut()
                    .unwrap();
                spec.containers = serde_json::from_value(containers.clone()).unwrap();
            });
            let preview =
                preview(&cluster, json!([{"op": "restart", "workload": workload()}])).await;
            assert_eq!(
                preview["rollouts"][0]["readinessProbe"], ready,
                "{containers}"
            );
        }
    }

    #[tokio::test]
    async fn a_field_left_out_of_an_edit_is_listed_as_removed() {
        let yaml = "apiVersion: apps/v1\nkind: Deployment\nmetadata: {name: web, namespace: shop}\nspec:\n  replicas: 1\n  strategy: {type: Recreate}\n  selector: {matchLabels: {app: web}}\n  template:\n    metadata: {labels: {app: web}}\n    spec:\n      containers:\n      - name: app\n        image: example/app:1\n        resources: {requests: {cpu: 200m, memory: 128Mi}}\n        volumeMounts: [{name: cache, mountPath: /cache}]\n      volumes: [{name: cache, emptyDir: {}}]\n";
        let preview = preview(
            &cluster("0"),
            json!([{"op": "edit",
                "resource": {"group": "apps", "version": "v1", "resource": "deployments"},
                "name": "web", "yaml": yaml}]),
        )
        .await;
        assert_eq!(preview["rollouts"][0]["strategy"], "Recreate");
        assert_eq!(preview["rollouts"][0]["downtime"], true);
        let removals = preview["removals"].as_array().unwrap();
        assert!(
            removals
                .iter()
                .any(|r| r["path"].as_str().unwrap().contains("env") && r["leftOutOfEdit"] == true),
            "{preview}"
        );
    }

    #[tokio::test]
    async fn an_edit_may_name_its_resource_by_kind() {
        let yaml = "apiVersion: apps/v1\nkind: Deployment\nmetadata: {name: web, namespace: shop}\nspec:\n  replicas: 1\n  strategy: {type: Recreate}\n  selector: {matchLabels: {app: web}}\n  template:\n    metadata: {labels: {app: web}}\n    spec:\n      containers:\n      - name: app\n        image: example/app:1\n";
        let edit = |resource: &str| {
            json!([{"op": "edit",
                "resource": {"group": "apps", "version": "v1", "resource": resource},
                "name": "web", "yaml": yaml}])
        };
        let by_kind = preview(&cluster("0"), edit("Deployment")).await;
        assert_eq!(by_kind["rollouts"][0]["strategy"], "Recreate", "{by_kind}");
        assert_eq!(by_kind, preview(&cluster("0"), edit("deployments")).await);
    }

    #[tokio::test]
    async fn maintenance_on_a_serving_domain_does_not_list_it_as_starting() {
        let cluster = cluster("0");
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "traefik.io",
                "v1alpha1",
                "middlewares",
                "Middleware",
                true,
            ));
            let objects = s.objects.get_mut("shop").unwrap();
            objects.services.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "error-pages", "namespace": "shop",
                        "labels": {"zeabur.com/page-server": "true"}},
                    "spec": {"ports": [{"name": "pages", "port": 8080},
                        {"name": "maintenance", "port": 8081}]}
                }))
                .unwrap(),
            );
            objects.ingresses.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "web", "namespace": "shop", "uid": "u-1"},
                    "spec": {"ingressClassName": "traefik", "rules": [{"host": "shop.example.com",
                        "http": {"paths": [{"path": "/", "pathType": "Prefix",
                            "backend": {"service": {"name": "web", "port": {"number": 80}}}}]}}]}
                }))
                .unwrap(),
            );
        });
        let preview = preview(
            &cluster,
            json!([{"op": "maintenance", "route": {"kind": "Ingress", "name": "web"},
                "hostname": "shop.example.com", "enabled": true}]),
        )
        .await;
        assert_eq!(preview["domains"], json!([]), "{preview}");
    }

    /// A route that may not be read is not a route that is gone, and no page server helps it.
    #[tokio::test]
    async fn a_page_on_a_route_that_was_not_read_says_what_was_not_read() {
        for (resource, op) in [
            ("ingresses.networking.k8s.io", "maintenance"),
            ("ingresses.networking.k8s.io", "errorPages"),
            ("services", "errorPages"),
        ] {
            let cluster = cluster("0");
            cluster.update(|s| {
                s.served.push(ServedResource::readable(
                    "traefik.io",
                    "v1alpha1",
                    "middlewares",
                    "Middleware",
                    true,
                ));
                s.forbidden_in_namespaces.insert(resource.to_owned());
                s.forbidden_resources.insert(resource.to_owned());
                let objects = s.objects.get_mut("shop").unwrap();
                objects.ingresses.push(
                    serde_json::from_value(json!({
                        "metadata": {"name": "web", "namespace": "shop", "uid": "u-1"},
                        "spec": {"ingressClassName": "traefik",
                            "rules": [{"host": "shop.example.com"}]}
                    }))
                    .unwrap(),
                );
            });
            let mut change = json!({"op": op, "enabled": true,
                "route": {"kind": "Ingress", "name": "web"}});
            if op == "maintenance" {
                change["hostname"] = json!("shop.example.com");
            }
            let (status, problem) = send(
                &app(&cluster),
                "POST",
                "/api/v1/projects/shop/plan",
                Some(&json!({"changes": [change]})),
            )
            .await;
            assert_eq!(status.as_u16(), 503, "{resource}: {problem}");
            assert_eq!(problem["code"], "unread", "{problem}");
            assert!(problem.to_string().contains(resource), "{problem}");
        }
    }
}
