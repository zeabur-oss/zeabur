//! Reserving a node for chosen services, and the labels of a node, against an in-memory cluster.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, Identity, NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    const NODE: &str = "/api/v1/cluster/nodes/vps-3";

    fn read<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn deployment(name: &str, extra: &Value) -> Value {
        let mut object = json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": "shop", "uid": format!("d-{name}"),
                         "generation": 1},
            "spec": {"replicas": 1, "selector": {"matchLabels": {"app": name}},
                     "strategy": {"type": "RollingUpdate",
                                  "rollingUpdate": {"maxSurge": "25%", "maxUnavailable": "25%"}},
                     "template": {"metadata": {"labels": {"app": name}},
                                  "spec": {"containers": [{"name": "main", "image": "x"}]}}}
        });
        json_patch::merge(&mut object, extra);
        object
    }

    /// A pod of `kind` `owner` on `node`, ready.
    fn pod(namespace: &str, owner: (&str, &str), node: &str) -> Value {
        let (kind, name) = owner;
        json!({
            "metadata": {"name": format!("{name}-{node}"), "namespace": namespace,
                         "uid": format!("p-{name}-{node}"),
                         "labels": {"pod-template-hash": "abc"},
                         "ownerReferences": [{"apiVersion": "apps/v1", "kind": kind,
                             "name": if kind == "ReplicaSet" { format!("{name}-abc") }
                                     else { name.to_owned() },
                             "uid": "o", "controller": true}]},
            "spec": {"nodeName": node, "containers": [{"name": "main", "image": "x"}],
                     "tolerations": [{"key": "node.kubernetes.io/not-ready",
                         "operator": "Exists", "effect": "NoExecute",
                         "tolerationSeconds": 300}]},
            "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}]}
        })
    }

    /// `shop` has the services api and web, chart from Helm, and the database orders. Each runs on
    /// vps-3; web also on vps-1.
    fn cluster() -> MemoryCluster {
        cluster_with(|_| {})
    }

    /// The same, with `change` made to `shop`.
    fn cluster_with(change: impl FnOnce(&mut NamespaceObjects)) -> MemoryCluster {
        let node = |name: &str| {
            read(json!({
                "metadata": {"name": name, "uid": format!("uid-{name}"),
                             "labels": {"kubernetes.io/hostname": name, "disk": "hdd"}},
                "spec": {"podCIDR": "10.42.0.0/24"},
                "status": {"conditions": [{"type": "Ready", "status": "True"}]}
            }))
        };
        let helm = json!({"metadata": {"annotations": {"meta.helm.sh/release-name": "chart"}}});
        let mut shop = NamespaceObjects {
            namespace: "shop".to_owned(),
            deployments: vec![
                read(deployment(
                    "api",
                    &json!({"spec": {"strategy": {"type": "Recreate"}}}),
                )),
                read(deployment("web", &json!({}))),
                read(deployment("chart", &helm)),
            ],
            stateful_sets: vec![read(json!({
                "metadata": {"name": "orders", "namespace": "shop",
                    "ownerReferences": [{"apiVersion": "k8s.mariadb.com/v1alpha1",
                        "kind": "MariaDB", "name": "orders", "uid": "m", "controller": true}]},
                "spec": {"replicas": 1, "serviceName": "orders",
                         "selector": {"matchLabels": {"app": "orders"}},
                         "template": {"spec": {"containers": []}}}
            }))],
            pods: vec![
                read(
                    json!({"metadata": {"name": "toolbox", "namespace": "shop", "uid": "t"},
                            "spec": {"nodeName": "vps-3", "containers": []},
                            "status": {"phase": "Running"}}),
                ),
                read(
                    json!({"metadata": {"name": "done", "namespace": "shop", "uid": "n"},
                            "spec": {"nodeName": "vps-3", "containers": []},
                            "status": {"phase": "Succeeded"}}),
                ),
                read(pod("shop", ("ReplicaSet", "api"), "vps-3")),
                read(pod("shop", ("ReplicaSet", "web"), "vps-3")),
                read(pod("shop", ("ReplicaSet", "web"), "vps-1")),
                read(pod("shop", ("ReplicaSet", "chart"), "vps-3")),
                read(pod("shop", ("StatefulSet", "orders"), "vps-3")),
            ],
            ..NamespaceObjects::default()
        };
        change(&mut shop);
        let system = NamespaceObjects {
            namespace: "monitoring".to_owned(),
            pods: vec![read(pod("monitoring", ("DaemonSet", "agent"), "vps-3"))],
            ..NamespaceObjects::default()
        };
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec![],
                ..Identity::default()
            },
            namespaces: vec![
                read(json!({"metadata": {"name": "shop",
                                         "labels": {"zeabur.com/project": "shop"}}})),
                read(json!({"metadata": {"name": "monitoring"}})),
            ],
            nodes: vec![node("vps-1"), node("vps-3")],
            objects: BTreeMap::from([("shop".to_owned(), shop), ("monitoring".to_owned(), system)]),
            served: vec![ServedResource::readable(
                "k8s.mariadb.com",
                "v1alpha1",
                "mariadbs",
                "MariaDB",
                true,
            )],
            dynamic: vec![read::<DynamicObject>(json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "orders", "namespace": "shop", "generation": 1},
                "spec": {"replicas": 1}
            }))],
            ..State::default()
        })
    }

    fn service(kind: &str, name: &str) -> Value {
        json!({"namespace": "shop", "kind": kind, "name": name})
    }

    async fn get(app: &axum::Router) -> Value {
        let (status, body) = send(app, "GET", &format!("{NODE}/reservation"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn plan(app: &axum::Router, request: Value) -> Value {
        let path = format!("{NODE}/reservation/plan");
        let (status, body) = send(app, "POST", &path, Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn reserve(app: &axum::Router, request: Value) -> Value {
        let plan = plan(app, request).await;
        let path = format!("{NODE}/reservation/apply");
        let body = json!({"writes": plan["writes"]});
        let (status, answer) = send(app, "POST", &path, Some(&body)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        plan
    }

    /// The names of the services in `body` that `field` is true of.
    fn with<'a>(body: &'a Value, field: &str) -> Vec<&'a str> {
        body["services"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s[field] == true)
            .map(|s| s["workload"]["name"].as_str().unwrap())
            .collect()
    }

    /// Whether `plan` has `workload` in its list of effects `list`.
    fn told(plan: &Value, list: &str, workload: &Value) -> bool {
        let effects = plan[list].as_array().unwrap();
        effects.iter().any(|effect| effect["workload"] == *workload)
    }

    /// The services whose replicas have no other place.
    fn stuck(plan: &Value) -> Vec<&Value> {
        let effects = plan["stuck"].as_array().unwrap();
        effects.iter().map(|effect| &effect["workload"]).collect()
    }

    fn written(plan: &Value) -> Vec<String> {
        plan["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| {
                let target = &w["target"];
                let text = |v: &Value| v.as_str().unwrap().to_owned();
                format!("{}/{}", text(&target["kind"]), text(&target["name"]))
            })
            .collect()
    }

    fn taints(cluster: &MemoryCluster) -> Value {
        let taints = cluster.inspect(|s| s.nodes[1].spec.as_ref().unwrap().taints.clone());
        json!(taints.flatten())
    }

    #[tokio::test]
    async fn an_open_node_lists_what_a_person_can_choose() {
        let body = get(&app(&cluster())).await;
        assert_eq!(body["reserved"], false, "{body}");
        assert_eq!(with(&body, "here"), ["api", "chart", "web", "orders"]);
        assert_eq!(with(&body, "allowed"), Vec::<&str>::new());
        let fixed = |name: &str| {
            let services = body["services"].as_array().unwrap();
            let found = services.iter().find(|s| s["workload"]["name"] == name);
            found.unwrap().get("fixed").cloned()
        };
        assert_eq!(
            fixed("chart"),
            Some(json!({"type": "tool", "tool": "Helm"}))
        );
        assert_eq!(fixed("orders"), None);
        let database = service("MariaDB", "orders");
        let services = body["services"].as_array().unwrap();
        assert!(
            services.iter().any(|s| s["workload"] == database),
            "a database stands for its StatefulSet: {body}"
        );
    }

    #[tokio::test]
    async fn the_chosen_services_may_stay_before_the_node_is_reserved() {
        let cluster = cluster();
        let app = app(&cluster);
        let request = json!({"type": "chosen",
            "services": [service("Deployment", "api"), service("MariaDB", "orders")]});
        let plan = reserve(&app, request.clone()).await;
        assert_eq!(
            written(&plan),
            ["Deployment/api", "MariaDB/orders", "Node/vps-3"]
        );
        assert_eq!(
            plan["replaced"],
            json!([{"workload": service("Deployment", "api"), "stops": true},
                   {"workload": service("MariaDB", "orders"), "stops": true}])
        );
        assert_eq!(plan["leaving"], json!([]));
        assert_eq!(plan["system"][0]["name"], "agent");
        assert_eq!(
            taints(&cluster),
            json!([{"key": "dedicated", "value": "vps-3", "effect": "NoSchedule"}])
        );

        let body = get(&app).await;
        assert_eq!(body["reserved"], true);
        assert_eq!(body["now"], false);
        assert_eq!(with(&body, "allowed"), ["api", "orders"]);
        let again = self::plan(&app, request).await;
        assert_eq!(
            written(&again),
            Vec::<String>::new(),
            "nothing is left to write"
        );
    }

    /// `shop` with the `CronJob` nightly, whose Job runs on vps-3.
    fn with_nightly() -> MemoryCluster {
        cluster_with(|shop| {
            shop.cron_jobs = vec![read(json!({
                "metadata": {"name": "nightly", "namespace": "shop"},
                "spec": {"schedule": "0 3 * * *", "jobTemplate": {"spec": {"template":
                    {"spec": {"containers": [{"name": "main", "image": "x"}]}}}}}
            }))];
            shop.jobs = vec![read(json!({
                "metadata": {"name": "nightly-1", "namespace": "shop",
                    "ownerReferences": [{"apiVersion": "batch/v1", "kind": "CronJob",
                        "name": "nightly", "uid": "c", "controller": true}]},
                "spec": {"template": {"spec": {"containers": []}}}
            }))];
            // Its own toleration ends after 30 s.
            let mut run = pod("shop", ("Job", "nightly-1"), "vps-3");
            run["spec"]["tolerations"] =
                json!([{"operator": "Exists", "effect": "NoExecute", "tolerationSeconds": 30}]);
            shop.pods.push(read(run));
        })
    }

    #[tokio::test]
    async fn a_running_job_of_a_chosen_cron_job_stays() {
        let app = app(&with_nightly());
        let nightly = service("CronJob", "nightly");
        let now = get(&app).await;
        let services = now["services"].as_array().unwrap();
        let listed = services.iter().find(|s| s["workload"] == nightly).unwrap();
        assert_eq!(listed["here"], true);

        let plan = plan(
            &app,
            json!({"type": "chosen", "services": [nightly], "now": true}),
        )
        .await;
        let writes = plan["writes"].as_array().unwrap();
        assert!(
            writes
                .iter()
                .any(|w| w["target"]["kind"] == "Pod" && w["target"]["name"] == "nightly-1-vps-3"),
            "{plan}"
        );
    }

    #[tokio::test]
    async fn a_running_job_of_a_cron_job_left_out_stays_until_it_ends() {
        let app = app(&with_nightly());
        let nightly = service("CronJob", "nightly");
        let chosen = json!({"type": "chosen", "services": [nightly], "now": true});
        let kept = reserve(&app, chosen).await;
        assert_eq!(kept["staying"], json!([]));
        let left = reserve(&app, json!({"type": "chosen", "services": [], "now": true})).await;
        assert_eq!(left["staying"], json!([nightly]));
    }

    #[tokio::test]
    async fn the_others_leave_at_once_only_when_asked_and_the_chosen_stay() {
        let cluster = cluster();
        let app = app(&cluster);
        let plan = reserve(
            &app,
            json!({"type": "chosen", "services": [service("Deployment", "api")], "now": true}),
        )
        .await;
        assert_eq!(
            written(&plan),
            ["Pod/api-vps-3", "Deployment/api", "Node/vps-3"],
            "the running pod may stay before the others have to go"
        );
        assert_eq!(
            plan["leaving"],
            json!([{"workload": service("Deployment", "chart"), "stops": true},
                   {"workload": service("Deployment", "web"), "stops": false},
                   {"workload": service("MariaDB", "orders"), "stops": true}])
        );
        assert_eq!(plan["lost"], json!([service("Pod", "toolbox")]));
        assert_eq!(taints(&cluster)[0]["effect"], "NoExecute");
    }

    /// `orders` with its data on a disk of vps-3.
    fn with_local_disk() -> MemoryCluster {
        let cluster = cluster_with(|shop| {
            let orders = shop.pods.last_mut().and_then(|pod| pod.spec.as_mut());
            orders.unwrap().volumes = Some(vec![read(json!({"name": "storage",
                "persistentVolumeClaim": {"claimName": "storage-orders-0"}}))]);
        });
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "",
                "v1",
                "persistentvolumes",
                "PersistentVolume",
                false,
            ));
            s.dynamic.push(read(json!({
                "apiVersion": "v1", "kind": "PersistentVolume", "metadata": {"name": "pvc-1"},
                "spec": {"claimRef": {"namespace": "shop", "name": "storage-orders-0"},
                         "nodeAffinity": {"required": {"nodeSelectorTerms": [
                             {"matchExpressions": [{"key": "kubernetes.io/hostname",
                                 "operator": "In", "values": ["vps-3"]}]}]}}}
            })));
        });
        cluster
    }

    #[tokio::test]
    async fn a_database_with_its_disk_here_is_named_as_unable_to_start_elsewhere() {
        let orders = service("MariaDB", "orders");
        for now in [true, false] {
            let app = app(&with_local_disk());
            let chosen =
                |services: Value| json!({"type": "chosen", "services": services, "now": now});
            let others = plan(&app, chosen(json!([]))).await;
            assert_eq!(stuck(&others), [&orders], "now: {now}");
            assert!(
                !told(&others, "leaving", &orders),
                "it does not move: {others}"
            );
            let kept = reserve(&app, chosen(json!([orders]))).await;
            assert_eq!(kept["stuck"], json!([]), "a chosen service comes back here");
            let left_out = plan(&app, chosen(json!([]))).await;
            assert_eq!(stuck(&left_out), [&orders], "now: {now}");
            assert!(!told(&left_out, "replaced", &orders), "{left_out}");
        }
    }

    #[tokio::test]
    async fn a_reservation_that_leaves_no_other_place_names_every_service() {
        let cluster = cluster();
        cluster.update(|s| {
            s.nodes[0].status = read(json!({"conditions": [{"type": "Ready", "status": "False"}]}));
        });
        let plan = plan(&app(&cluster), json!({"type": "chosen", "services": []})).await;
        assert_eq!(
            stuck(&plan),
            [
                service("Deployment", "api"),
                service("Deployment", "chart"),
                service("Deployment", "web"),
                service("MariaDB", "orders")
            ]
            .each_ref(),
            "a pod that nothing starts again has no place to look for"
        );
    }

    #[tokio::test]
    async fn the_rollout_strategy_says_what_a_change_stops_or_leaves_here() {
        let cluster = cluster_with(|shop| {
            shop.deployments.push(read(deployment(
                "in-place",
                &json!({"spec": {"strategy": {"type": "RollingUpdate",
                    "rollingUpdate": {"maxSurge": 0, "maxUnavailable": 1}}}}),
            )));
            shop.stateful_sets.push(read(json!({
                "metadata": {"name": "by-hand", "namespace": "shop"},
                "spec": {"replicas": 1, "serviceName": "by-hand",
                         "updateStrategy": {"type": "OnDelete"},
                         "selector": {"matchLabels": {"app": "by-hand"}},
                         "template": {"spec": {"containers": []}}}
            })));
            shop.pods
                .push(read(pod("shop", ("StatefulSet", "by-hand"), "vps-3")));
        });
        let app = app(&cluster);
        let (in_place, by_hand) = (
            service("Deployment", "in-place"),
            service("StatefulSet", "by-hand"),
        );
        let chosen = json!({"type": "chosen", "services": [in_place, by_hand], "now": true});
        let first = reserve(&app, chosen).await;
        assert_eq!(
            first["replaced"],
            json!([{"workload": in_place, "stops": true}])
        );
        let left = reserve(&app, json!({"type": "chosen", "services": [], "now": true})).await;
        assert_eq!(left["staying"], json!([by_hand]));
        // With no other node to take them, the running pod still stays.
        cluster.update(|s| {
            s.nodes[0].status = read(json!({"conditions": [{"type": "Ready", "status": "False"}]}));
        });
        let again = plan(&app, json!({"type": "chosen", "services": [], "now": true})).await;
        assert_eq!(again["staying"], json!([by_hand]));
        let stuck = stuck(&again);
        assert!(!stuck.is_empty() && !stuck.contains(&&by_hand), "{again}");
    }

    #[tokio::test]
    async fn a_replica_with_no_other_place_stops_at_once_only_where_something_ends_it() {
        // `rolling` starts its new pod first; `api` takes the old one down first.
        let cluster = cluster_with(|shop| {
            shop.deployments.push(read(deployment(
                "rolling",
                &json!({"spec": {"strategy": {"type": "RollingUpdate",
                    "rollingUpdate": {"maxSurge": 1, "maxUnavailable": 0}}}}),
            )));
            shop.pods
                .push(read(pod("shop", ("Deployment", "rolling"), "vps-3")));
        });
        let app = app(&cluster);
        let (api, rolling) = (
            service("Deployment", "api"),
            service("Deployment", "rolling"),
        );
        let web = service("Deployment", "web");
        let chosen = json!({"type": "chosen", "services": [api, rolling], "now": true});
        reserve(&app, chosen).await;
        cluster.update(|s| {
            s.nodes[0].status = read(json!({"conditions": [{"type": "Ready", "status": "False"}]}));
        });
        for now in [true, false] {
            let plan = plan(&app, json!({"type": "chosen", "services": [], "now": now})).await;
            let stops = |of: &Value| {
                let effects = plan["stuck"].as_array().unwrap();
                let effect = effects.iter().find(|effect| effect["workload"] == *of);
                effect.map(|effect| effect["stops"] == true)
            };
            assert_eq!(stops(&rolling), Some(false), "the rollout waits: {plan}");
            assert_eq!(stops(&api), Some(true), "{plan}");
            if now {
                assert_eq!(stops(&web), Some(true), "the taint ends it: {plan}");
            }
        }
    }

    #[tokio::test]
    async fn a_service_left_out_loses_its_place_and_an_open_node_restarts_nothing() {
        let cluster = cluster();
        let app = app(&cluster);
        let both = [service("Deployment", "api"), service("Deployment", "web")];
        reserve(&app, json!({"type": "chosen", "services": both})).await;
        let plan = reserve(&app, json!({"type": "chosen", "services": [&both[0]]})).await;
        assert_eq!(written(&plan), ["Deployment/web"]);
        assert_eq!(with(&get(&app).await, "allowed"), ["api"]);

        let open = reserve(&app, json!({"type": "all"})).await;
        assert_eq!(written(&open), ["Node/vps-3"]);
        assert_eq!(taints(&cluster), Value::Null);
    }

    /// vps-3 with `taints` that someone else set.
    fn with_taints(cluster: MemoryCluster, taints: Value) -> MemoryCluster {
        cluster.update(|s| s.nodes[1].spec.as_mut().unwrap().taints = Some(read(taints)));
        cluster
    }

    #[tokio::test]
    async fn the_taints_of_other_tools_stay_and_the_chosen_services_get_past_them() {
        let theirs = json!([
            {"key": "spot", "value": "true", "effect": "PreferNoSchedule"},
            {"key": "nvidia.com/gpu", "value": "present", "effect": "NoSchedule"},
            {"key": "disk", "value": "ssd", "effect": "NoSchedule"}
        ]);
        let cluster = with_taints(cluster(), theirs.clone());
        let app = app(&cluster);
        let body = get(&app).await;
        assert_eq!(
            body["reserved"], false,
            "another tool's taint is not a reservation"
        );
        assert_eq!(body["limited"], true);
        assert_eq!(body["others"], theirs);

        let api = service("Deployment", "api");
        let request = json!({"type": "chosen", "services": [api]});
        let plan = reserve(&app, request).await;
        assert_eq!(written(&plan), ["Deployment/api", "Node/vps-3"]);
        let body = get(&app).await;
        assert_eq!(body["reserved"], true);
        assert_eq!(body["others"], theirs);
        assert_eq!(with(&body, "allowed"), ["api"]);

        reserve(&app, json!({"type": "all"})).await;
        assert_eq!(taints(&cluster), theirs);
        assert_eq!(get(&app).await["limited"], true);
    }

    #[tokio::test]
    async fn a_preference_limits_nothing() {
        let soft = json!([{"key": "spot", "value": "true", "effect": "PreferNoSchedule"}]);
        let body = get(&app(&with_taints(cluster(), soft.clone()))).await;
        assert_eq!(body["limited"], false);
        assert_eq!(body["others"], soft);
    }

    #[tokio::test]
    async fn a_node_someone_dedicated_with_kubectl_is_not_taken_over() {
        let theirs = json!([{"key": "dedicated", "value": "team", "effect": "NoSchedule"}]);
        let cluster = with_taints(cluster(), theirs.clone());
        let app = app(&cluster);
        let path = format!("{NODE}/reservation/plan");
        let request = json!({"type": "chosen", "services": []});
        let (status, body) = send(&app, "POST", &path, Some(&request)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(
            body["detail"].as_str().unwrap().contains("dedicated=team"),
            "{body}"
        );
        reserve(&app, json!({"type": "all"})).await;
        assert_eq!(taints(&cluster), theirs);
    }

    #[tokio::test]
    async fn a_service_of_another_tool_cannot_be_chosen() {
        let app = app(&cluster());
        let path = format!("{NODE}/reservation/plan");
        for services in [
            json!([service("Deployment", "chart")]),
            json!([service("Deployment", "nothing")]),
        ] {
            let request = json!({"type": "chosen", "services": services});
            let (status, body) = send(&app, "POST", &path, Some(&request)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
    }

    /// Its toleration covers the taint only while the others stay for now.
    #[tokio::test]
    async fn a_service_of_another_tool_follows_its_own_tolerations() {
        let tolerations = json!([{"key": "dedicated", "value": "vps-3", "effect": "NoSchedule"}]);
        let cluster = cluster_with(|shop| {
            let chart = shop.deployments.iter_mut();
            for chart in chart.filter(|d| d.metadata.name.as_deref() == Some("chart")) {
                let spec = chart.spec.as_mut().unwrap().template.spec.as_mut().unwrap();
                spec.tolerations = Some(read(tolerations.clone()));
            }
        });
        let app = app(&cluster);
        let chosen = |now: bool| json!({"type": "chosen", "services": [], "now": now});
        let chart = service("Deployment", "chart");
        let here = reserve(&app, chosen(false)).await;
        assert_eq!(here["stillAllowed"], json!([chart]));
        assert_eq!(with(&get(&app).await, "allowed"), ["chart"]);

        let gone = plan(&app, chosen(true)).await;
        assert_eq!(gone["stillAllowed"], json!([]));
        let leaving = gone["leaving"].as_array().unwrap();
        assert!(leaving.iter().any(|e| e["workload"] == chart), "{gone}");
    }

    #[tokio::test]
    async fn an_apply_writes_only_what_a_reservation_writes() {
        let app = app(&cluster());
        let path = format!("{NODE}/reservation/apply");
        for target in [
            json!({"apiVersion": "v1", "kind": "Node", "plural": "nodes", "name": "vps-1"}),
            json!({"apiVersion": "v1", "kind": "Secret", "plural": "secrets",
                   "namespace": "shop", "name": "a"}),
        ] {
            let body = json!({"writes": [{"target": target,
                "write": {"type": "patch", "operations": []}}]});
            let (status, body) = send(&app, "POST", &path, Some(&body)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
    }

    #[tokio::test]
    async fn labels_change_without_touching_those_of_kubernetes() {
        let cluster = cluster();
        let app = app(&cluster);
        let request = json!({"set": {"disk": "ssd", "gpu": ""}});
        let (status, plan) =
            send(&app, "POST", &format!("{NODE}/labels/plan"), Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let (status, body) = send(
            &app,
            "POST",
            &format!("{NODE}/labels/apply"),
            Some(&json!({"writes": plan["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let labels = cluster
            .inspect(|s| s.nodes[1].metadata.labels.clone())
            .unwrap();
        assert_eq!(
            json!(labels),
            json!({"kubernetes.io/hostname": "vps-3", "disk": "ssd", "gpu": ""})
        );
        let (_, nodes) = send(&app, "GET", "/api/v1/cluster/nodes", None).await;
        assert_eq!(
            nodes["items"][1]["labels"],
            json!({"disk": "ssd", "gpu": ""})
        );

        let (status, _) = send(
            &app,
            "POST",
            &format!("{NODE}/labels/plan"),
            Some(&json!({"remove": ["kubernetes.io/hostname"]})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
