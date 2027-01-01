//! Node maintenance: stopping and resuming scheduling, removing a node, and the pods the node list
//! counts per node, against an in-memory cluster.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::core::v1::{Node, Pod};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, Identity, NamespaceObjects, ServedResource};
    use zeabur_telemetry::Feature;

    use crate::common::{app, send};
    use crate::support::{TestApi, recorder, taken};

    fn node(name: &str) -> Node {
        serde_json::from_value(json!({
            "metadata": {"name": name, "uid": format!("uid-{name}"),
                         "labels": {"kubernetes.io/hostname": name}},
            "spec": {},
            "status": {"conditions": [{"type": "Ready", "status": "True"}],
                       "allocatable": {"cpu": "4", "memory": "8Gi", "pods": "110"}}
        }))
        .unwrap()
    }

    fn pod(name: &str, owner: Option<&str>) -> Pod {
        let owners = owner.map_or_else(
            || json!([]),
            |kind| {
                json!([{"apiVersion": "apps/v1", "kind": kind, "name": "web-5d8",
                          "uid": "o", "controller": true}])
            },
        );
        serde_json::from_value(json!({
            "metadata": {"name": name, "namespace": "shop", "uid": format!("uid-{name}"),
                         "labels": {"app": name}, "ownerReferences": owners},
            "spec": {"nodeName": "vps-3", "containers": [{"name": "main", "image": "x",
                "resources": {"requests": {"cpu": "250m", "memory": "256Mi"}}}]},
            "status": {"phase": "Running"}
        }))
        .unwrap()
    }

    pub(crate) fn cluster() -> MemoryCluster {
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec![],
                ..Identity::default()
            },
            namespaces: vec![
                serde_json::from_value(json!({"metadata": {"name": "shop"}})).unwrap(),
            ],
            nodes: vec![node("vps-1"), node("vps-3")],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    pods: vec![
                        pod("web", Some("ReplicaSet")),
                        pod("agent", Some("DaemonSet")),
                        pod("debug", None),
                    ],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn unschedulable(cluster: &MemoryCluster) -> bool {
        cluster
            .inspect(|s| {
                s.nodes
                    .iter()
                    .find(|n| n.metadata.name.as_deref() == Some("vps-3"))
                    .and_then(|n| n.spec.as_ref()?.unschedulable)
            })
            .flatten()
            .unwrap_or(false)
    }

    async fn plan(app: &axum::Router, action: &str) -> Value {
        let (status, body) = send(
            app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/plan",
            Some(&json!({"action": action})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// The apply body of `planned`.
    fn applied(planned: &Value) -> Value {
        json!({"request": {"action": planned["action"]}, "writes": planned["writes"]})
    }

    #[tokio::test]
    async fn a_node_is_shown_as_yaml_without_its_status() {
        let app = app(&cluster());
        let (status, body) = send(&app, "GET", "/api/v1/cluster/nodes/vps-3/manifest", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let yaml = body["yaml"].as_str().unwrap();
        assert!(yaml.starts_with("apiVersion: v1\nkind: Node\n"), "{yaml}");
        assert!(yaml.contains("kubernetes.io/hostname: vps-3"), "{yaml}");
        assert!(!yaml.contains("allocatable"), "{yaml}");

        let (status, _) = send(&app, "GET", "/api/v1/cluster/nodes/gone/manifest", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_node_replaced_after_the_plan_is_not_removed() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, "remove").await;
        cluster.update(|s| {
            let node = s
                .nodes
                .iter_mut()
                .find(|n| n.metadata.name.as_deref() == Some("vps-3"));
            node.unwrap().metadata.uid = Some("uid-new".to_owned());
        });
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/apply",
            Some(&applied(&planned)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(cluster.inspect(|s| s.nodes.len()), Some(2));
    }

    #[tokio::test]
    async fn a_removal_sent_as_a_cordon_is_refused() {
        let cluster = cluster();
        let app = app(&cluster);
        let mut planned = plan(&app, "remove").await;
        planned["action"] = json!("cordon");
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/apply",
            Some(&applied(&planned)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(cluster.inspect(|s| s.nodes.len()), Some(2));
    }

    #[tokio::test]
    async fn stopping_and_resuming_scheduling_patch_the_node_after_a_plan() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, "cordon").await;
        assert_eq!(planned["cordoned"], false);
        assert!(!unschedulable(&cluster), "a plan writes nothing");
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/apply",
            Some(&applied(&planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(unschedulable(&cluster));

        let planned = plan(&app, "uncordon").await;
        let (status, _) = send(
            &app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/apply",
            Some(&applied(&planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(!unschedulable(&cluster));
    }

    #[tokio::test]
    async fn removing_a_node_warns_about_its_pods_and_deletes_it() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, "remove").await;
        assert_eq!(
            planned["warnings"],
            json!([{"type": "podsLeft", "pods": 2}])
        );
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/apply",
            Some(&applied(&planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["removed"], true);
        let names = cluster.inspect(|s| {
            s.nodes
                .iter()
                .filter_map(|n| n.metadata.name.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(names, Some(vec!["vps-1".to_owned()]));
    }

    /// The rights of a person who may read the node, but not list `refused`.
    fn reads_without(refused: &str) -> BTreeSet<String> {
        let lists = ["nodes", "pods", "persistentvolumes"];
        let lists = lists.into_iter().filter(|resource| *resource != refused);
        lists
            .map(|resource| format!("list {resource}"))
            .chain(["get nodes".to_owned()])
            .collect()
    }

    /// The kinds that `errors` of `body` names.
    fn unread(body: &Value) -> Vec<&str> {
        let errors = body["errors"].as_array().unwrap();
        let kinds = errors.iter().map(|e| e["details"]["kind"].as_str());
        kinds.map(Option::unwrap).collect()
    }

    #[tokio::test]
    async fn a_removal_says_what_could_not_be_read() {
        let pods_left = json!({"type": "podsLeft", "pods": 2});
        let (servers, data) = (
            json!({"type": "serversNotChecked"}),
            json!({"type": "dataNotChecked"}),
        );
        for (refused, warnings) in [
            ("nodes", json!([servers, pods_left])),
            ("pods", json!([data])),
            ("persistentvolumes", json!([pods_left, data])),
        ] {
            let cluster = cluster();
            cluster.update(|s| {
                let web = &mut s.objects.get_mut("shop").unwrap().pods[0];
                web.spec.as_mut().unwrap().volumes =
                    serde_json::from_value(json!([{"name": "data",
                    "persistentVolumeClaim": {"claimName": "data"}}]))
                    .unwrap();
                s.granted_reads = Some(reads_without(refused));
            });
            let planned = plan(&app(&cluster), "remove").await;
            assert_eq!(planned["warnings"], warnings, "{refused}");
            assert_eq!(unread(&planned), [refused]);
        }
        let planned = plan(&app(&cluster()), "remove").await;
        assert_eq!(unread(&planned), Vec::<&str>::new());
    }

    #[tokio::test]
    async fn a_list_of_servers_that_failed_is_not_a_cluster_of_one() {
        let cluster = cluster();
        cluster.update(|s| {
            s.granted_reads = Some(reads_without("nodes"));
        });
        let planned = plan(&app(&cluster), "cordon").await;
        assert_eq!(planned["warnings"], json!([{"type": "serversNotChecked"}]));
        assert_eq!(unread(&planned), ["nodes"]);
    }

    async fn left_on_vps3(app: &axum::Router) -> Value {
        let (status, nodes) = send(app, "GET", "/api/v1/cluster/nodes", None).await;
        assert_eq!(status, StatusCode::OK, "{nodes}");
        let vps3 = nodes["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == "vps-3")
            .unwrap();
        vps3["movablePods"].clone()
    }

    /// `db` with its data on a volume only `vps-3` has, and scratch files.
    fn with_local_data(s: &mut State, running: bool) {
        if running {
            let mut db = pod("db", Some("StatefulSet"));
            db.spec.as_mut().unwrap().volumes = serde_json::from_value(json!([
                {"name": "data", "persistentVolumeClaim": {"claimName": "data-db-0"}},
                {"name": "tmp", "emptyDir": {"medium": "Memory"}}
            ]))
            .unwrap();
            s.objects.get_mut("shop").unwrap().pods.push(db);
        }
        s.served.push(ServedResource::readable(
            "",
            "v1",
            "persistentvolumes",
            "PersistentVolume",
            false,
        ));
        for (name, claim, phase) in [
            ("pvc-1", "data-db-0", "Bound"),
            ("pvc-0", "data-old-0", "Released"),
        ] {
            s.dynamic.push(
                serde_json::from_value::<DynamicObject>(json!({
                    "apiVersion": "v1", "kind": "PersistentVolume",
                    "metadata": {"name": name},
                    "spec": {"claimRef": {"namespace": "shop", "name": claim},
                             "nodeAffinity": {"required": {"nodeSelectorTerms": [
                                 {"matchExpressions": [{"key": "kubernetes.io/hostname",
                                     "operator": "In", "values": ["vps-3"]}]}]}}},
                    "status": {"phase": phase}
                }))
                .unwrap(),
            );
        }
    }

    #[tokio::test]
    async fn a_removal_names_the_disk_of_a_database_scaled_to_zero() {
        let cluster = cluster();
        cluster.update(|s| with_local_data(s, false));
        let planned = plan(&app(&cluster), "remove").await;
        let warnings = planned["warnings"].as_array().unwrap();
        assert!(
            warnings.contains(&json!({"type": "localDisks", "disks": ["shop/data-db-0"]})),
            "{planned}"
        );
    }

    async fn drain(cluster: &MemoryCluster) -> Value {
        let path = "/api/v1/cluster/nodes/vps-3/drain";
        let (status, body) = send(&app(cluster), "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// A budget for the pods labelled `app`; `allowed` is absent before its first status.
    fn budget(name: &str, app: &str, allowed: Option<i32>) -> DynamicObject {
        let status = allowed.map(|allowed| {
            json!({"disruptionsAllowed": allowed, "currentHealthy": 1, "desiredHealthy": 1, "expectedPods": 1})
        });
        serde_json::from_value(json!({
            "apiVersion": "policy/v1", "kind": "PodDisruptionBudget",
            "metadata": {"name": name, "namespace": "shop"},
            "spec": {"minAvailable": 1, "selector": {"matchLabels": {"app": app}}},
            "status": status
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn a_drain_names_what_is_only_on_the_node_and_the_budgets_that_allow_nothing() {
        let cluster = cluster();
        cluster.update(|s| {
            with_local_data(s, true);
            let db = s.objects.get_mut("shop").unwrap().pods.last_mut().unwrap();
            db.metadata.deletion_timestamp =
                Some(serde_json::from_value(json!("2026-10-26T09:00:00Z")).unwrap());
            let mut terminal = pod("zeabur-tools", None);
            let labels = terminal.metadata.labels.get_or_insert_default();
            labels.insert("zeabur.com/tools".to_owned(), "true".to_owned());
            s.objects.get_mut("shop").unwrap().pods.push(terminal);
            s.served.push(ServedResource::readable(
                "policy",
                "v1",
                "poddisruptionbudgets",
                "PodDisruptionBudget",
                true,
            ));
            s.dynamic.push(budget("web-budget", "web", Some(0)));
            s.dynamic.push(budget("db-budget", "db", None));
        });
        let body = drain(&cluster).await;
        let facts: Vec<Value> = body["services"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                json!([
                    s["workload"]["kind"],
                    s["workload"]["name"],
                    s["localDisks"],
                    s["emptyDir"],
                    s["budgets"]
                ])
            })
            .collect();
        assert_eq!(
            facts,
            [
                json!(["Pod", "debug", [], false, []]),
                json!(["ReplicaSet", "web-5d8", [], false, ["web-budget"]]),
                json!(["StatefulSet", "web-5d8", ["data-db-0"], true, []]),
            ],
            "{body}"
        );

        cluster.update(|s| s.dynamic.push(budget("web-other", "web", Some(1))));
        let body = drain(&cluster).await;
        let web = &body["services"][1];
        assert_eq!(
            web["conflictingBudgets"],
            json!(["web-budget", "web-other"])
        );
        assert_eq!(web["budgets"], json!([]), "{body}");

        cluster.update(|s| {
            s.forbidden_resources
                .insert("poddisruptionbudgets.policy".to_owned());
        });
        let body = drain(&cluster).await;
        assert_eq!(unread(&body), ["poddisruptionbudgets"]);
    }

    #[tokio::test]
    async fn a_node_in_maintenance_names_the_pods_the_scheduler_finds_no_node_for() {
        let cluster = cluster();
        let message = "0/2 nodes are available: 1 node(s) were unschedulable.";
        cluster.update(|s| {
            let mut waiting = pod("web-2", Some("ReplicaSet"));
            waiting.spec.as_mut().unwrap().node_name = None;
            waiting.status = serde_json::from_value(json!({
                "phase": "Pending", "conditions": [{"type": "PodScheduled", "status": "False",
                    "reason": "Unschedulable", "message": message}]
            }))
            .unwrap();
            s.objects.get_mut("shop").unwrap().pods.push(waiting);
        });
        assert_eq!(drain(&cluster).await["waiting"], json!([]));

        let app = app(&cluster);
        let planned = plan(&app, "cordon").await;
        let path = "/api/v1/cluster/nodes/vps-3/maintenance/apply";
        send(&app, "POST", path, Some(&applied(&planned))).await;
        let body = drain(&cluster).await;
        assert_eq!(body["waiting"][0]["pod"], "web-2", "{body}");
        assert_eq!(body["waiting"][0]["message"], message);
        assert_eq!(body["waitingPartial"], false);
    }

    async fn services(app: &axum::Router, node: &str) -> Value {
        let path = format!("/api/v1/cluster/nodes/{node}/services");
        let (status, body) = send(app, "GET", &path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn services_include_the_node_reading_only_when_allowed() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "metrics.k8s.io",
                "v1beta1",
                "nodes",
                "NodeMetrics",
                false,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion":"metrics.k8s.io/v1beta1","kind":"NodeMetrics",
                    "metadata":{"name":"vps-3"}, "usage":{"cpu":"480m","memory":"1Gi"}
                }))
                .unwrap(),
            );
        });
        let body = services(&app(&cluster), "vps-3").await;
        assert_eq!(
            body.get("nodeUsage"),
            Some(&json!({"cpu":"480m","memory":"1Gi"}))
        );
        cluster.update(|s| {
            s.forbidden_resources
                .insert("nodes.metrics.k8s.io".to_owned());
        });
        assert!(
            services(&app(&cluster), "vps-3")
                .await
                .get("nodeUsage")
                .is_none()
        );
    }

    #[tokio::test]
    async fn services_need_a_known_namespace() {
        let cluster = cluster();
        assert!(
            services(&app(&cluster), "vps-3")
                .await
                .pointer("/items/0")
                .is_some()
        );
        cluster.update(|s| {
            s.granted_reads = Some(BTreeSet::from(["list pods".to_owned()]));
        });
        let body = services(&app(&cluster), "vps-3").await;
        assert_eq!(
            body.pointer("/errors/0/denied/resource"),
            Some(&json!("namespaces"))
        );
        assert_eq!(body.get("items"), Some(&json!([])));
        assert_eq!(body.get("podScan"), Some(&json!("unreadable")));
    }

    #[tokio::test]
    async fn a_debugger_cannot_stand_in_for_a_sidecar() {
        let cluster = cluster();
        cluster.update(|s| {
            let mut replica = pod("web", None);
            replica.spec.as_mut().unwrap().init_containers = Some(
                serde_json::from_value(json!([
                    {"name":"prepare"}, {"name":"proxy","restartPolicy":"Always"}
                ]))
                .unwrap(),
            );
            s.objects.get_mut("shop").unwrap().pods = vec![replica];
            s.served.push(ServedResource::readable(
                "metrics.k8s.io",
                "v1beta1",
                "pods",
                "PodMetrics",
                true,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion":"metrics.k8s.io/v1beta1","kind":"PodMetrics",
                    "metadata":{"namespace":"shop","name":"web"},
                    "containers":[{"name":"main","usage":{"memory":"40Mi"}},
                                  {"name":"debug","usage":{"memory":"55Mi"}}]
                }))
                .unwrap(),
            );
        });
        let body = services(&app(&cluster), "vps-3").await;
        assert!(body.pointer("/items/0/usage").is_none(), "{body}");
        cluster.update(|s| {
            s.dynamic
                .first_mut()
                .unwrap()
                .data
                .get_mut("containers")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(json!({"name":"proxy","usage":{"memory":"2Mi"}}));
        });
        let body = services(&app(&cluster), "vps-3").await;
        assert_eq!(body.pointer("/items/0/usage/memory"), Some(&json!("42Mi")));
    }

    #[tokio::test]
    async fn a_replica_at_its_limit_marks_the_service_even_when_the_other_is_idle() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces
                .push(serde_json::from_value(json!({"metadata":{"name":"kube-system"}})).unwrap());
            let mut dns = pod("dns", None);
            dns.metadata.namespace = Some("kube-system".to_owned());
            s.objects.insert(
                "kube-system".to_owned(),
                NamespaceObjects {
                    namespace: "kube-system".to_owned(),
                    pods: vec![dns],
                    ..NamespaceObjects::default()
                },
            );
            let shop = s.objects.get_mut("shop").unwrap();
            shop.pods = ["web-1", "web-2"]
                .map(|name| {
                    let mut replica = pod(name, Some("ReplicaSet"));
                    let container = replica
                        .spec
                        .as_mut()
                        .unwrap()
                        .containers
                        .first_mut()
                        .unwrap();
                    container.resources =
                        Some(serde_json::from_value(json!({"limits":{"memory":"100Mi"}})).unwrap());
                    replica
                })
                .to_vec();
            s.served.push(ServedResource::readable(
                "metrics.k8s.io",
                "v1beta1",
                "pods",
                "PodMetrics",
                true,
            ));
            for (namespace, name, usage) in [
                ("shop", "web-1", json!({"cpu":"20m","memory":"90Mi"})),
                ("shop", "web-2", json!({"cpu":"5m","memory":"2Mi"})),
                ("kube-system", "dns", json!({"memory":"4Mi"})),
            ] {
                s.dynamic.push(
                    serde_json::from_value(json!({
                        "apiVersion":"metrics.k8s.io/v1beta1","kind":"PodMetrics",
                        "metadata":{"namespace":namespace,"name":name},
                        "containers":[{"name":"main","usage":usage}]
                    }))
                    .unwrap(),
                );
            }
        });
        let body = services(&app(&cluster), "vps-3").await;
        let rows = body.get("items").and_then(Value::as_array).unwrap();
        let find = |namespace: &str| {
            rows.iter()
                .find(|row| {
                    row.pointer("/workload/namespace").and_then(Value::as_str) == Some(namespace)
                })
                .unwrap()
        };
        let web = find("shop");
        assert_eq!(web.get("nearLimit"), Some(&json!(true)));
        assert_eq!(
            web.get("usage"),
            Some(&json!({"cpu":"25m","memory":"92Mi","pods":"2"}))
        );
        let dns = find("kube-system");
        assert_eq!(dns.get("component"), Some(&json!(true)));
        assert_eq!(dns.get("usage"), Some(&json!({"memory":"4Mi","pods":"1"})));
        cluster.update(|s| {
            s.dynamic
                .retain(|m| m.metadata.name.as_deref() != Some("web-1"));
        });
        let body = services(&app(&cluster), "vps-3").await;
        let web = body
            .get("items")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .find(|row| row.pointer("/workload/namespace") == Some(&json!("shop")))
            .unwrap();
        assert!(web.get("usage").is_none());
        assert_eq!(web.get("nearLimit"), Some(&json!(false)));
    }

    #[tokio::test]
    async fn a_nodes_services_count_their_replicas_here_and_everywhere() {
        let cluster = cluster();
        cluster.update(|s| {
            let mut other = pod("web-2", Some("ReplicaSet"));
            other.spec.as_mut().unwrap().node_name = Some("vps-1".to_owned());
            s.objects.get_mut("shop").unwrap().pods.push(other);
        });
        let body = services(&app(&cluster), "vps-3").await;
        let counts: BTreeMap<&str, (u64, u64)> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                (
                    i["workload"]["kind"].as_str().unwrap(),
                    (
                        i["replicas"].as_u64().unwrap(),
                        i["total"].as_u64().unwrap(),
                    ),
                )
            })
            .collect();
        assert_eq!(
            counts,
            BTreeMap::from([
                ("DaemonSet", (1, 1)),
                ("Pod", (1, 1)),
                ("ReplicaSet", (1, 2))
            ])
        );
        assert_eq!(body["podScan"], "complete");
    }

    #[tokio::test]
    async fn a_member_gets_the_services_of_the_projects_they_may_open() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces = ["shop", "billing"]
                .map(|name| {
                    serde_json::from_value(json!({"metadata": {"name": name,
                        "labels": {"zeabur.com/project": "true"}}}))
                    .unwrap()
                })
                .to_vec();
            let mut ledger = pod("ledger", Some("StatefulSet"));
            ledger.metadata.namespace = Some("billing".to_owned());
            s.objects.insert(
                "billing".to_owned(),
                NamespaceObjects {
                    namespace: "billing".to_owned(),
                    pods: vec![ledger],
                    ..NamespaceObjects::default()
                },
            );
            s.forbidden_resources.insert("pods".to_owned());
            s.forbidden_namespaces.insert("billing".to_owned());
        });
        let body = services(&app(&cluster), "vps-3").await;
        assert_eq!(body["podScan"], "unreadable", "{body}");
        let items = body["items"].as_array().unwrap();
        assert!(!items.is_empty(), "{body}");
        assert!(
            items
                .iter()
                .all(|i| i.pointer("/workload/namespace") == Some(&json!("shop"))),
            "{body}"
        );
        cluster.update(|s| s.forbidden_resources.clear());
        let body = services(&app(&cluster), "vps-3").await;
        assert_eq!(body.get("podScan"), Some(&json!("unreadable")));
        assert!(
            body.get("items")
                .and_then(Value::as_array)
                .unwrap()
                .iter()
                .all(|i| i.pointer("/workload/namespace") == Some(&json!("shop")))
        );
    }

    /// The wide read of the pods stops before it reaches the ones on this node.
    #[tokio::test]
    async fn a_removal_finds_the_replicas_of_the_node_in_a_cluster_too_large_for_one_read() {
        let cluster = cluster();
        cluster.update(|s| {
            let elsewhere = (0..=5_000).map(|n| {
                let mut pod = pod(&format!("load-{n}"), None);
                pod.spec.as_mut().unwrap().node_name = Some("vps-1".to_owned());
                pod
            });
            s.objects.insert(
                "aaa".to_owned(),
                NamespaceObjects {
                    namespace: "aaa".to_owned(),
                    pods: elsewhere.collect(),
                    ..NamespaceObjects::default()
                },
            );
        });
        let app = app(&cluster);
        let planned = plan(&app, "remove").await;
        assert_eq!(
            planned["warnings"],
            json!([{"type": "podsLeft", "pods": 2}]),
            "{planned}"
        );
        assert_eq!(
            left_on_vps3(&app).await,
            Value::Null,
            "a list that stopped early does not say what is left on a node"
        );
    }

    #[tokio::test]
    async fn a_person_who_may_not_patch_nodes_is_refused() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_writes.insert("Node/vps-3".to_owned());
        });
        let app = app(&cluster);
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/plan",
            Some(&json!({"action": "cordon"})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["denied"]["resource"], "nodes", "{body}");
    }

    #[tokio::test]
    async fn only_a_cordon_that_succeeds_is_sent() {
        let cluster = cluster();
        let (used, seen) = recorder();
        let app = TestApi::new(&cluster).with_used(used).router();
        let apply = |planned: Value| {
            let app = app.clone();
            async move {
                send(
                    &app,
                    "POST",
                    "/api/v1/cluster/nodes/vps-3/maintenance/apply",
                    Some(&applied(&planned)),
                )
                .await
                .0
            }
        };
        assert_eq!(apply(plan(&app, "cordon").await).await, StatusCode::OK);
        assert_eq!(taken(&seen), [Feature::NodeMaintenance]);
        assert_eq!(apply(plan(&app, "uncordon").await).await, StatusCode::OK);
        assert_eq!(taken(&seen), [Feature::NodeMaintenance]);

        let refused = self::cluster();
        let (used, seen) = recorder();
        let app = TestApi::new(&refused).with_used(used).router();
        let planned = plan(&app, "cordon").await;
        refused.update(|s| {
            s.forbidden_writes.insert("Node/vps-3".to_owned());
        });
        let (status, _) = send(
            &app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/apply",
            Some(&applied(&planned)),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(taken(&seen), Vec::<Feature>::new());
    }

    /// A person who may not list every pod gets the projects they may open.
    #[tokio::test]
    async fn the_services_of_a_server_name_the_project_that_did_not_read() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_resources.insert("pods".to_owned());
            for project in ["shop", "blog"] {
                s.namespaces
                    .retain(|n| n.metadata.name.as_deref() != Some(project));
                s.namespaces.push(
                    serde_json::from_value(json!({"metadata": {"name": project,
                        "labels": {"zeabur.com/project": "true"}}}))
                    .unwrap(),
                );
            }
        });
        let path = "/api/v1/cluster/nodes/vps-1/services";
        let named = |body: &Value| {
            let errors = body["errors"].as_array().unwrap();
            errors.iter().any(|e| e["details"]["name"] == "blog")
        };
        let (_, body) = send(&app(&cluster), "GET", path, None).await;
        assert!(!named(&body), "{body}");

        cluster.update(|s| {
            s.failing_namespaces.insert("blog".to_owned());
        });
        let (status, body) = send(&app(&cluster), "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(named(&body), "{body}");

        cluster.update(|s| {
            s.failing_namespaces.clear();
            s.broken.insert("list pods".to_owned());
        });
        let (_, body) = send(&app(&cluster), "GET", path, None).await;
        let errors = body["errors"].as_array().unwrap();
        for project in ["shop", "blog"] {
            assert!(
                errors.iter().any(|e| e["code"] == 503
                    && e["details"]["kind"] == "namespaces"
                    && e["details"]["name"] == project),
                "{body}"
            );
        }
    }

    #[tokio::test]
    async fn a_workload_of_another_group_is_not_the_service_with_its_name() {
        let cluster = cluster();
        cluster.update(|s| {
            let mut other = json!(pod("other", Some("StatefulSet")));
            other["metadata"]["ownerReferences"][0]["apiVersion"] = json!("apps.kruise.io/v1beta1");
            let other = serde_json::from_value(other).unwrap();
            let pods = &mut s.objects.get_mut("shop").unwrap().pods;
            pods.extend([pod("db", Some("StatefulSet")), other]);
        });
        let body = services(&app(&cluster), "vps-3").await;
        let items = body["items"].as_array().unwrap();
        let sets = items
            .iter()
            .filter(|i| i["workload"]["kind"] == "StatefulSet");
        let linked: BTreeMap<&str, bool> = sets
            .filter_map(|i| Some((i["workload"]["group"].as_str()?, i.get("service").is_some())))
            .collect();
        let expected = BTreeMap::from([("apps", true), ("apps.kruise.io", false)]);
        assert_eq!(linked, expected, "{body}");
    }
}
