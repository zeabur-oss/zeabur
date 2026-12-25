//! Node maintenance: stopping and resuming scheduling, removing a node, and the pods the node list
//! counts per node, against an in-memory cluster.

#[cfg(test)]
mod tests {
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

    fn cluster() -> MemoryCluster {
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

    async fn vps3_counts(app: &axum::Router) -> (Value, Value) {
        let (status, nodes) = send(app, "GET", "/api/v1/cluster/nodes", None).await;
        assert_eq!(status, StatusCode::OK, "{nodes}");
        let vps3 = nodes["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == "vps-3")
            .unwrap();
        (vps3["movablePods"].clone(), vps3["pinnedPods"].clone())
    }

    #[tokio::test]
    async fn a_pod_whose_volume_only_this_node_has_is_pinned_not_movable() {
        let cluster = cluster();
        cluster.update(|s| {
            let mut db = pod("db", Some("StatefulSet"));
            db.spec.as_mut().unwrap().volumes = Some(vec![
                serde_json::from_value(
                    json!({"name": "data", "persistentVolumeClaim": {"claimName": "data-db-0"}}),
                )
                .unwrap(),
            ]);
            s.objects.get_mut("shop").unwrap().pods.push(db);
            s.served.push(ServedResource::readable(
                "",
                "v1",
                "persistentvolumes",
                "PersistentVolume",
                false,
            ));
            s.dynamic.push(
                serde_json::from_value::<DynamicObject>(json!({
                    "apiVersion": "v1", "kind": "PersistentVolume",
                    "metadata": {"name": "pvc-1"},
                    "spec": {"claimRef": {"namespace": "shop", "name": "data-db-0"},
                             "nodeAffinity": {"required": {"nodeSelectorTerms": [
                                 {"matchExpressions": [{"key": "kubernetes.io/hostname",
                                     "operator": "In", "values": ["vps-3"]}]}]}}}
                }))
                .unwrap(),
            );
        });
        let app = app(&cluster);
        assert_eq!(vps3_counts(&app).await, (json!(2), json!(1)));

        cluster.update(|s| {
            s.forbidden_resources.insert("persistentvolumes".to_owned());
        });
        assert_eq!(
            vps3_counts(&app).await,
            (Value::Null, Value::Null),
            "without PersistentVolumes no pod is known to be movable or pinned"
        );
        let (_, nodes) = send(&app, "GET", "/api/v1/cluster/nodes", None).await;
        assert!(
            nodes["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u["details"]["kind"] == "persistentvolumes"),
            "{nodes}"
        );
    }

    #[tokio::test]
    async fn a_drain_preview_names_the_budget_that_refuses_and_says_what_it_could_not_read() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "policy",
                "v1",
                "poddisruptionbudgets",
                "PodDisruptionBudget",
                true,
            ));
            s.dynamic.push(
                serde_json::from_value::<DynamicObject>(json!({
                    "apiVersion": "policy/v1", "kind": "PodDisruptionBudget",
                    "metadata": {"name": "web-budget", "namespace": "shop"},
                    "spec": {"minAvailable": 1, "selector": {"matchLabels": {"app": "web"}}},
                    "status": {"disruptionsAllowed": 0, "currentHealthy": 1,
                               "desiredHealthy": 1, "expectedPods": 1}
                }))
                .unwrap(),
            );
        });
        let app = app(&cluster);
        let (status, body) = send(&app, "GET", "/api/v1/cluster/nodes/vps-3/drain", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let services = body["services"].as_array().unwrap();
        assert_eq!(services[0]["workload"]["name"], "debug", "{body}");
        assert_eq!(services[0]["effects"], json!([{"type": "unmanaged"}]));
        assert_eq!(services[1]["workload"]["name"], "web-5d8", "{body}");
        assert_eq!(
            services[1]["effects"],
            json!([{"type": "held", "budget": "web-budget", "disruptionsAllowed": 0,
                    "onlyHere": true}]),
            "the eviction API refuses its only replica, so it does not stop"
        );
        assert_eq!(body["errors"], json!([]));

        cluster.update(|s| {
            s.forbidden_resources
                .insert("poddisruptionbudgets.policy".to_owned());
        });
        let (status, body) = send(&app, "GET", "/api/v1/cluster/nodes/vps-3/drain", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["services"][1]["effects"],
            json!([{"type": "interrupted"}])
        );
        let errors = body["errors"].as_array().unwrap();
        assert!(
            errors.iter().any(|e| e["code"] == 403
                && e["details"]["kind"] == "poddisruptionbudgets"
                && e["details"]["group"] == "policy"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn only_a_ready_replica_on_another_node_keeps_a_service_running() {
        for (ready, effects) in [
            ("False", json!([{"type": "interrupted"}])),
            ("True", json!([])),
        ] {
            let cluster = cluster();
            cluster.update(|s| {
                let mut other = pod("web-2", Some("ReplicaSet"));
                other.spec.as_mut().unwrap().node_name = Some("vps-1".to_owned());
                other.status = serde_json::from_value(json!({
                    "phase": "Running", "conditions": [{"type": "Ready", "status": ready}]
                }))
                .unwrap();
                s.objects.get_mut("shop").unwrap().pods.push(other);
            });
            let app = app(&cluster);
            let (_, body) = send(&app, "GET", "/api/v1/cluster/nodes/vps-3/drain", None).await;
            let web = body["services"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["workload"]["name"] == "web-5d8")
                .unwrap_or_else(|| panic!("{body}"));
            assert_eq!(web["effects"], effects, "Ready is {ready}");
            assert_eq!(body["podScan"], "complete");
        }
    }

    async fn drained(cluster: &MemoryCluster, name: &str) -> Value {
        let (status, body) = send(
            &app(cluster),
            "GET",
            "/api/v1/cluster/nodes/vps-3/drain",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let services = body["services"].as_array().unwrap();
        let found = services.iter().find(|s| s["workload"]["name"] == name);
        found.unwrap_or_else(|| panic!("{body}")).clone()
    }

    #[tokio::test]
    async fn a_node_that_does_not_take_the_pod_is_no_place_to_go() {
        let tainted = |key: &str, effect: &str| {
            json!({"spec": {"taints": [{"key": key,
            "value": "vps-1", "effect": effect}]}})
        };
        let not_ready = json!({"status": {"conditions": [{"type": "Ready", "status": "False"}]}});
        let tolerates = json!([{"key": "dedicated", "operator": "Exists"}]);
        let (stuck, moves) = (
            json!([{"type": "noOtherNode"}]),
            json!([{"type": "interrupted"}]),
        );
        for (why, other, tolerations, effects) in [
            ("open", json!({}), json!([]), &moves),
            ("not ready", not_ready, tolerates.clone(), &stuck),
            (
                "reserved",
                tainted("dedicated", "NoSchedule"),
                json!([]),
                &stuck,
            ),
            (
                "reserved now",
                tainted("dedicated", "NoExecute"),
                json!([]),
                &stuck,
            ),
            (
                "tolerated",
                tainted("dedicated", "NoSchedule"),
                tolerates,
                &moves,
            ),
            (
                "only preferred",
                tainted("dedicated", "PreferNoSchedule"),
                json!([]),
                &moves,
            ),
            (
                "full disk",
                tainted("node.kubernetes.io/disk-pressure", "NoSchedule"),
                json!([]),
                &stuck,
            ),
        ] {
            let cluster = cluster();
            cluster.update(|s| {
                let mut node = json!(s.nodes[0]);
                json_patch::merge(&mut node, &other);
                s.nodes[0] = serde_json::from_value(node).unwrap();
                let spec = s.objects.get_mut("shop").unwrap().pods[0].spec.as_mut();
                spec.unwrap().tolerations = serde_json::from_value(tolerations).unwrap();
            });
            assert_eq!(
                &drained(&cluster, "web-5d8").await["effects"],
                effects,
                "{why}"
            );
        }
    }

    #[tokio::test]
    async fn a_place_that_could_not_be_checked_is_not_called_free() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_resources.insert("persistentvolumes".to_owned());
            let web = &mut s.objects.get_mut("shop").unwrap().pods[0];
            web.spec.as_mut().unwrap().volumes = serde_json::from_value(json!([{"name": "data",
                "persistentVolumeClaim": {"claimName": "data"}}]))
            .unwrap();
        });
        assert_eq!(
            drained(&cluster, "web-5d8").await["effects"],
            json!([{"type": "notChecked"}])
        );
    }

    #[tokio::test]
    async fn a_drain_names_the_pods_whose_scratch_files_go() {
        let cluster = cluster();
        cluster.update(|s| {
            let pods = &mut s.objects.get_mut("shop").unwrap().pods;
            let mut memory = pod("web-memory", Some("ReplicaSet"));
            memory.spec.as_mut().unwrap().volumes =
                serde_json::from_value(json!([{"name": "shm", "emptyDir": {"medium": "Memory"}}]))
                    .unwrap();
            pods.push(memory);
            pods[0].spec.as_mut().unwrap().volumes =
                serde_json::from_value(json!([{"name": "cache", "emptyDir": {}}])).unwrap();
        });
        assert_eq!(
            drained(&cluster, "web-5d8").await["scratchPods"],
            json!(["web"])
        );
        assert_eq!(drained(&cluster, "debug").await["scratchPods"], json!([]));
    }

    #[tokio::test]
    async fn a_finished_job_is_not_interrupted() {
        let cluster = cluster();
        cluster.update(|s| {
            let mut done = pod("nightly-1", Some("Job"));
            done.status.as_mut().unwrap().phase = Some("Succeeded".to_owned());
            s.objects.get_mut("shop").unwrap().pods.push(done);
        });
        let app = app(&cluster);
        let (_, body) = send(&app, "GET", "/api/v1/cluster/nodes/vps-3/drain", None).await;
        let services = body["services"].as_array().unwrap();
        assert!(
            services.iter().all(|s| s["workload"]["kind"] != "Job"),
            "{body}"
        );
    }

    async fn services(app: &axum::Router, node: &str) -> Value {
        let path = format!("/api/v1/cluster/nodes/{node}/services");
        let (status, body) = send(app, "GET", &path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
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
            items.iter().all(|i| i["workload"]["namespace"] == "shop"),
            "{body}"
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
    }

    #[tokio::test]
    async fn a_person_who_may_not_patch_nodes_is_refused() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_writes.insert("Node/vps-3".to_owned());
        });
        let app = app(&cluster);
        let planned = plan(&app, "cordon").await;
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/cluster/nodes/vps-3/maintenance/apply",
            Some(&applied(&planned)),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(!unschedulable(&cluster));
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
        refused.update(|s| {
            s.forbidden_writes.insert("Node/vps-3".to_owned());
        });
        let (used, seen) = recorder();
        let app = TestApi::new(&refused).with_used(used).router();
        let planned = plan(&app, "cordon").await;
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

        // The project reads, its pods do not.
        cluster.update(|s| {
            s.failing_namespaces.clear();
            s.broken.insert("list pods".to_owned());
        });
        let (_, body) = send(&app(&cluster), "GET", path, None).await;
        let errors = body["errors"].as_array().unwrap();
        assert!(
            errors
                .iter()
                .any(|e| e["code"] == 503 && e["details"]["kind"] == "pods"),
            "{body}"
        );
    }
}
