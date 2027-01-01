//! Keeping a node for chosen services or for builds, and the labels of a node, against an
//! in-memory cluster.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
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
        let api_version = if kind == "Job" { "batch/v1" } else { "apps/v1" };
        json!({
            "metadata": {"name": format!("{name}-{node}"), "namespace": namespace,
                         "uid": format!("p-{name}-{node}"),
                         "labels": {"pod-template-hash": "abc"},
                         "ownerReferences": [{"apiVersion": api_version, "kind": kind,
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
        let group = match kind {
            "MariaDB" => "k8s.mariadb.com",
            "CronJob" => "batch",
            _ => "apps",
        };
        json!({"namespace": "shop", "group": group, "kind": kind, "name": name})
    }

    async fn get(app: &axum::Router) -> Value {
        let (status, body) = send(app, "GET", &format!("{NODE}/reservation"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn is_reserved(app: &axum::Router) -> bool {
        let (_, body) = send(app, "GET", "/api/v1/cluster/nodes", None).await;
        let nodes = body["items"].as_array().unwrap();
        let node = nodes.iter().find(|n| n["name"] == "vps-3").unwrap();
        node["reserved"].as_bool().unwrap()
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
        assert_eq!(plan["system"][0]["name"], "agent");
        assert_eq!(
            taints(&cluster),
            json!([{"key": "dedicated", "value": "vps-3", "effect": "NoSchedule"}])
        );
        assert!(is_reserved(&app).await);

        let body = get(&app).await;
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
            shop.pods.push(on_local_disk(run));
        })
    }

    #[tokio::test]
    async fn a_running_job_stands_for_its_cron_job() {
        let cluster = with_nightly();
        add_local_disk(&cluster);
        let app = app(&cluster);
        let now = get(&app).await;
        let services = now["services"].as_array().unwrap();
        let nightly = service("CronJob", "nightly");
        let listed = services.iter().find(|s| s["workload"] == nightly).unwrap();
        assert_eq!(listed["here"], true);

        let left_out = plan(&app, json!({"type": "chosen", "services": []})).await;
        assert_eq!(left_out["stranded"], json!([nightly]));
    }

    #[tokio::test]
    async fn the_rollout_strategy_says_what_a_change_stops() {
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
        let chosen = json!({"type": "chosen", "services": [in_place, by_hand]});
        let first = reserve(&app, chosen).await;
        assert_eq!(
            first["replaced"],
            json!([{"workload": in_place, "stops": true}])
        );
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

    /// The same as [`cluster`], with a volume of the database orders that only vps-3 has.
    fn with_local_disk() -> MemoryCluster {
        let cluster = cluster_with(|shop| {
            shop.pods.pop();
            shop.pods.push(on_local_disk(pod(
                "shop",
                ("StatefulSet", "orders"),
                "vps-3",
            )));
        });
        add_local_disk(&cluster);
        cluster
    }

    /// `pod` with the disk of [`add_local_disk`].
    fn on_local_disk(mut pod: Value) -> Pod {
        pod["spec"]["volumes"] =
            json!([{"name": "data", "persistentVolumeClaim": {"claimName": "data-orders-0"}}]);
        read(pod)
    }

    /// A disk that only vps-3 has.
    fn add_local_disk(cluster: &MemoryCluster) {
        add_disk(
            cluster,
            "data-orders-0",
            &json!({"key": "kubernetes.io/hostname", "operator": "In", "values": ["vps-3"]}),
        );
    }

    /// The disk of `claim`, on the nodes that match `requirement`.
    fn add_disk(cluster: &MemoryCluster, claim: &str, requirement: &Value) {
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "",
                "v1",
                "persistentvolumes",
                "PersistentVolume",
                false,
            ));
            s.dynamic.push(read(json!({
                "apiVersion": "v1", "kind": "PersistentVolume", "metadata": {"name": format!("pv-{claim}")},
                "spec": {"claimRef": {"namespace": "shop", "name": claim},
                         "nodeAffinity": {"required": {"nodeSelectorTerms": [
                             {"matchExpressions": [requirement]}]}}},
                "status": {"phase": "Bound"}
            })));
        });
    }

    #[tokio::test]
    async fn a_service_left_out_whose_disk_is_only_there_is_named() {
        let cluster = with_local_disk();
        let app = app(&cluster);
        let (api, orders) = (service("Deployment", "api"), service("MariaDB", "orders"));
        let both = json!({"type": "chosen", "services": [api, orders]});
        let none = json!({"type": "chosen", "services": []});
        let later = plan(&app, none.clone()).await;
        assert_eq!(later["stranded"], json!([orders]));
        assert_eq!(
            later["replaced"],
            json!([]),
            "it runs on until its next restart"
        );
        assert_eq!(reserve(&app, both).await["stranded"], json!([]));

        let now = plan(&app, none.clone()).await;
        assert_eq!(now["stranded"], json!([orders]));
        assert_eq!(now["replaced"].as_array().unwrap().len(), 2);
        assert_eq!(now["system"], json!([]), "nothing changes for the system");

        cluster.update(|s| {
            let orders = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.name.as_deref() == Some("orders"));
            orders.unwrap().data["spec"]["updateStrategy"] = json!({"type": "OnDelete"});
        });
        let by_hand = plan(&app, none.clone()).await;
        assert_eq!(by_hand["stranded"], json!([orders]));
        assert_eq!(
            by_hand["replaced"],
            json!([{"workload": api, "stops": true}]),
            "orders runs on until its next restart"
        );

        cluster.update(|s| {
            s.forbidden_resources
                .extend(["persistentvolumes".to_owned()]);
        });
        assert_eq!(plan(&app, none).await["stranded"], Value::Null);
    }

    /// A stopped service and a task between its runs have no pod on the node, and start again only
    /// where their disk is. The third replica of `cache` is gone, so its disk holds nothing back.
    /// The replicas of `queue` start at 5, so it does not use a disk numbered 0.
    #[tokio::test]
    async fn a_service_left_out_that_does_not_run_now_is_named_too() {
        let set = |name: &str, first: u32, replicas: u32| {
            read(json!({
                "metadata": {"name": name, "namespace": "shop"},
                "spec": {"replicas": replicas, "serviceName": name, "ordinals": {"start": first},
                         "selector": {"matchLabels": {"app": name}},
                         "template": {"spec": {"containers": []}},
                         "volumeClaimTemplates": [{"metadata": {"name": "data"}}]}
            }))
        };
        let cluster = cluster_with(|shop| {
            shop.stateful_sets
                .extend([set("files", 5, 0), set("cache", 0, 1), set("queue", 5, 1)]);
            shop.cron_jobs.push(read(json!({
                "metadata": {"name": "nightly", "namespace": "shop", "uid": "c"},
                "spec": {"schedule": "0 3 * * *", "jobTemplate": {"spec": {"template": {"spec": {
                    "containers": [{"name": "main", "image": "x"}],
                    "volumes": [{"name": "out",
                                 "persistentVolumeClaim": {"claimName": "dumps"}}]}}}}}
            })));
        });
        let here = json!({"key": "kubernetes.io/hostname", "operator": "In", "values": ["vps-3"]});
        for claim in ["data-files-5", "data-cache-2", "data-queue-0", "dumps"] {
            add_disk(&cluster, claim, &here);
        }
        let app = app(&cluster);
        let (nightly, files) = (
            service("CronJob", "nightly"),
            service("StatefulSet", "files"),
        );
        let none = plan(&app, json!({"type": "chosen", "services": []})).await;
        assert_eq!(none["stranded"], json!([nightly, files]));
        let chosen = plan(&app, json!({"type": "chosen", "services": [files]})).await;
        assert_eq!(chosen["stranded"], json!([nightly]));
    }

    /// A disk of a cloud can be used on every node of its zone.
    #[tokio::test]
    async fn a_disk_of_a_zone_holds_a_service_back_while_no_other_node_is_in_it() {
        let cluster = cluster_with(|shop| {
            shop.pods.pop();
            shop.pods.push(on_local_disk(pod(
                "shop",
                ("StatefulSet", "orders"),
                "vps-3",
            )));
        });
        let zone = "topology.kubernetes.io/zone";
        let put = |at: usize, name: &str| {
            cluster.update(|s| {
                let labels = s.nodes[at].metadata.labels.as_mut().unwrap();
                labels.insert(zone.to_owned(), name.to_owned());
            });
        };
        add_disk(
            &cluster,
            "data-orders-0",
            &json!({"key": zone, "operator": "In", "values": ["a"]}),
        );
        let app = app(&cluster);
        let none = json!({"type": "chosen", "services": []});
        put(1, "a");
        for (other, stranded) in [
            ("b", json!([service("MariaDB", "orders")])),
            ("a", json!([])),
        ] {
            put(0, other);
            assert_eq!(plan(&app, none.clone()).await["stranded"], stranded);
        }
    }

    #[tokio::test]
    async fn opening_a_node_reads_only_the_node() {
        let own = json!([{"key": "dedicated", "value": "vps-3", "effect": "NoSchedule"}]);
        let cluster = with_taints(cluster(), own);
        cluster.update(|s| {
            let others = ["deployments", "mariadbs", "namespaces", "pods"];
            s.forbidden_resources.extend(others.map(str::to_owned));
        });
        reserve(&app(&cluster), json!({"type": "all"})).await;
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
        assert!(
            !is_reserved(&app).await,
            "another tool's taint is not a reservation"
        );
        assert_eq!(body["limited"], true);
        assert_eq!(body["others"], theirs);

        let api = service("Deployment", "api");
        let request = json!({"type": "chosen", "services": [api]});
        let plan = reserve(&app, request).await;
        assert_eq!(written(&plan), ["Deployment/api", "Node/vps-3"]);
        let body = get(&app).await;
        assert!(is_reserved(&app).await);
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
        let chart = service("Deployment", "chart");
        let here = reserve(&app, json!({"type": "chosen", "services": []})).await;
        assert_eq!(here["stillAllowed"], json!([chart]));
        assert_eq!(with(&get(&app).await, "allowed"), ["chart"]);
    }

    #[tokio::test]
    async fn an_apply_writes_only_what_a_reservation_writes() {
        let app = app(&cluster());
        let path = format!("{NODE}/reservation/apply");
        for target in [
            json!({"apiVersion": "v1", "kind": "Node", "plural": "nodes", "name": "vps-1"}),
            json!({"apiVersion": "v1", "kind": "Pod", "plural": "pods",
                   "namespace": "shop", "name": "api-vps-3"}),
            json!({"apiVersion": "v1", "kind": "Secret", "plural": "secrets",
                   "namespace": "shop", "name": "a"}),
        ] {
            let body = json!({"writes": [{"target": target,
                "write": {"type": "patch", "operations": []}}]});
            let (status, body) = send(&app, "POST", &path, Some(&body)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
    }

    const TAINT: &str = "builder.zeabur.com/builds";

    /// The same cluster with Zeabur Builder, installed from the components page with these
    /// settings.
    fn with_builder(settings: &Value) -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| {
            s.version = "v1.37.2+k3s1".to_owned();
            for (resource, kind) in [
                ("helmcharts", "HelmChart"),
                ("helmchartconfigs", "HelmChartConfig"),
            ] {
                s.served.push(ServedResource::readable(
                    "helm.cattle.io",
                    "v1",
                    resource,
                    kind,
                    true,
                ));
            }
            s.served.push(ServedResource::readable(
                "apiextensions.k8s.io",
                "v1",
                "customresourcedefinitions",
                "CustomResourceDefinition",
                false,
            ));
            let labels = json!({"app.kubernetes.io/managed-by": "zeabur",
                                "catalog.zeabur.com/component": "zeabur-builder"});
            s.dynamic.extend(
                [
                    json!({"apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                           "metadata": {"name": "traefik", "namespace": "kube-system"},
                           "spec": {"chart": "traefik"}}),
                    json!({"apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                           "metadata": {"name": "builder", "namespace": "kube-system",
                                        "uid": "hc", "labels": labels},
                           "spec": {"targetNamespace": "builder-system"}}),
                    json!({"apiVersion": "helm.cattle.io/v1", "kind": "HelmChartConfig",
                           "metadata": {"name": "builder", "namespace": "kube-system",
                                        "uid": "hcc", "resourceVersion": "5", "labels": labels},
                           "spec": {"failurePolicy": "retry", "values": settings}}),
                    json!({"apiVersion": "apiextensions.k8s.io/v1",
                           "kind": "CustomResourceDefinition",
                           "metadata": {"name": "helmchartconfigs.helm.cattle.io"},
                           "spec": {"group": "helm.cattle.io", "scope": "Namespaced",
                               "names": {"kind": "HelmChartConfig", "plural": "helmchartconfigs"},
                               "versions": [{"name": "v1", "served": true, "storage": true,
                                   "schema": {"openAPIV3Schema": {"type": "object", "properties":
                                       {"spec": {"type": "object", "properties": {"values":
                                           {"x-kubernetes-preserve-unknown-fields": true}}}}}}}]}}),
                ]
                .map(read::<DynamicObject>),
            );
        });
        cluster
    }

    fn settings(cluster: &MemoryCluster) -> Value {
        let found = cluster.inspect(|s| {
            let config = s.dynamic.iter().find(|o| {
                o.types
                    .as_ref()
                    .is_some_and(|t| t.kind == "HelmChartConfig")
                    && o.metadata.name.as_deref() == Some("builder")
            });
            config.unwrap().data["spec"]["values"].clone()
        });
        found.unwrap()
    }

    fn label(cluster: &MemoryCluster) -> Option<String> {
        cluster
            .inspect(|s| {
                let labels = s.nodes.last().unwrap().metadata.labels.as_ref();
                labels.unwrap().get(TAINT).cloned()
            })
            .flatten()
    }

    #[tokio::test]
    async fn a_node_for_builds_takes_every_build_and_no_service_until_it_is_opened() {
        let cached = json!({"buildkitd": {"cacheSize": "20Gi"}});
        let cluster = with_builder(&cached);
        let app = app(&cluster);
        assert_eq!(
            get(&app).await["builds"],
            json!({"servers": [], "only": false})
        );

        let plan = reserve(&app, json!({"type": "builds"})).await;
        assert_eq!(
            written(&plan),
            ["Node/vps-3", "HelmChartConfig/builder"],
            "the node is ready before builds are sent there"
        );
        assert_eq!(plan["buildsMove"], true);
        assert_eq!(plan["replaced"], json!([]));
        assert_eq!(plan["system"][0]["name"], "agent");
        assert_eq!(
            taints(&cluster),
            json!([{"key": TAINT, "value": "true", "effect": "NoSchedule"}])
        );
        assert_eq!(label(&cluster).as_deref(), Some("true"));
        assert_eq!(
            settings(&cluster),
            json!({"buildkitd": {"cacheSize": "20Gi"},
                   "builds": {"nodeSelector": {TAINT: "true"},
                              "tolerations": [{"key": TAINT, "operator": "Equal",
                                               "value": "true"}]}})
        );
        let now = get(&app).await;
        assert_eq!(now["builds"], json!({"servers": ["vps-3"], "only": true}));
        assert_eq!(now["others"], json!([]));
        let (_, nodes) = send(&app, "GET", "/api/v1/cluster/nodes", None).await;
        assert_eq!(nodes["items"][1]["builds"], true);
        assert_eq!(nodes["items"][1]["labels"], json!({"disk": "hdd"}));
        let again = self::plan(&app, json!({"type": "builds"})).await;
        assert_eq!(written(&again), Vec::<String>::new());

        let plan = reserve(&app, json!({"type": "all"})).await;
        assert_eq!(
            written(&plan),
            ["HelmChartConfig/builder", "Node/vps-3"],
            "no build waits for a node that is gone"
        );
        assert_eq!(settings(&cluster), cached);
        assert_eq!(taints(&cluster), Value::Null);
        assert_eq!(label(&cluster), None);
    }

    #[tokio::test]
    async fn builds_stay_on_the_other_nodes_for_builds_when_one_is_opened() {
        let cluster = with_builder(&json!({}));
        let app = app(&cluster);
        reserve(&app, json!({"type": "builds"})).await;
        let other = "/api/v1/cluster/nodes/vps-1/reservation";
        let (_, plan) = send(
            &app,
            "POST",
            &format!("{other}/plan"),
            Some(&json!({"type": "builds"})),
        )
        .await;
        assert_eq!(written(&plan), ["Node/vps-1"], "builds go there already");
        let body = json!({"writes": plan["writes"]});
        send(&app, "POST", &format!("{other}/apply"), Some(&body)).await;

        let request = json!({"type": "chosen", "services": [service("Deployment", "api")]});
        let plan = reserve(&app, request).await;
        assert_eq!(written(&plan), ["Deployment/api", "Node/vps-3"]);
        assert_eq!(plan["buildsMove"], false);
        assert_eq!(
            get(&app).await["builds"],
            json!({"servers": ["vps-1"], "only": true})
        );
    }

    #[tokio::test]
    async fn builds_that_wait_for_a_removed_node_run_again_from_the_one_that_is_left() {
        let cluster = with_builder(&json!({}));
        let app = app(&cluster);
        let path = "/api/v1/cluster/nodes/vps-1/reservation";
        let request = json!({"type": "builds"});
        let (_, plan) = send(&app, "POST", &format!("{path}/plan"), Some(&request)).await;
        let body = json!({"writes": plan["writes"]});
        send(&app, "POST", &format!("{path}/apply"), Some(&body)).await;
        cluster.update(|s| {
            s.nodes.remove(0);
        });
        assert_eq!(
            get(&app).await["builds"],
            json!({"servers": [], "only": true})
        );
        let plan = reserve(&app, json!({"type": "all"})).await;
        assert_eq!(written(&plan), ["HelmChartConfig/builder"]);
        assert_eq!(settings(&cluster), json!({}));
        assert_eq!(
            get(&app).await.get("builds"),
            None,
            "one node has no choice"
        );
    }

    #[tokio::test]
    async fn settings_someone_changes_during_the_review_are_kept() {
        let cluster = with_builder(&json!({}));
        let app = app(&cluster);
        let plan = plan(&app, json!({"type": "builds"})).await;
        let theirs = json!({"buildkitd": {"cacheSize": "50Gi"}});
        cluster.update(|s| {
            for object in &mut s.dynamic {
                if object.metadata.uid.as_deref() == Some("hcc") {
                    object.metadata.resource_version = Some("6".to_owned());
                    object.data["spec"]["values"] = theirs.clone();
                }
            }
        });
        let (status, body) = send(
            &app,
            "POST",
            &format!("{NODE}/reservation/apply"),
            Some(&json!({"writes": plan["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(settings(&cluster), theirs);
    }

    #[tokio::test]
    async fn a_node_without_a_label_that_builds_select_is_refused() {
        let cluster = with_builder(&json!({"builds": {"nodeSelector": {"disk": "nvme"}}}));
        let app = app(&cluster);
        let plan = async || {
            let path = format!("{NODE}/reservation/plan");
            send(&app, "POST", &path, Some(&json!({"type": "builds"}))).await
        };
        let (status, body) = plan().await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body["detail"].as_str().unwrap().contains("disk=nvme"),
            "{body}"
        );
        cluster.update(|s| {
            let labels = &mut s.nodes.last_mut().unwrap().metadata.labels;
            labels
                .get_or_insert_default()
                .insert("disk".to_owned(), "nvme".to_owned());
        });
        assert_eq!(plan().await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_builder_of_another_tool_keeps_its_nodes() {
        let cluster = with_builder(&json!({}));
        cluster.update(|s| {
            for object in &mut s.dynamic {
                if object.metadata.uid.as_deref() == Some("hc") {
                    object.metadata.labels = None;
                }
            }
            let node = s.nodes.last_mut().unwrap();
            node.metadata
                .labels
                .get_or_insert_default()
                .insert(TAINT.to_owned(), "true".to_owned());
            node.spec.get_or_insert_default().taints =
                read(json!([{"key": TAINT, "value": "true", "effect": "NoSchedule"}]));
        });
        let app = app(&cluster);
        let now = get(&app).await;
        assert_eq!(now.get("builds"), None);
        assert_eq!(now["others"][0]["key"], TAINT);
        let (status, _) = send(
            &app,
            "POST",
            &format!("{NODE}/reservation/plan"),
            Some(&json!({"type": "builds"})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let plan = plan(&app, json!({"type": "all"})).await;
        assert_eq!(written(&plan), Vec::<String>::new());
    }

    #[tokio::test]
    async fn an_apply_writes_no_other_component_and_only_for_an_administrator() {
        let cluster = with_builder(&json!({}));
        let app = app(&cluster);
        let plan = plan(&app, json!({"type": "builds"})).await;
        let path = format!("{NODE}/reservation/apply");
        let mut other = plan["writes"][1].clone();
        other["target"]["name"] = json!("traefik");
        other["write"]["body"]["metadata"]["name"] = json!("traefik");
        let (status, body) = send(&app, "POST", &path, Some(&json!({"writes": [other]}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

        cluster.update(|s| {
            s.refused_rights.insert("* *".to_owned());
        });
        let body = json!({"writes": plan["writes"]});
        let (status, body) = send(&app, "POST", &path, Some(&body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(taints(&cluster), Value::Null);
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

    async fn planned(app: &axum::Router, request: &Value) -> Value {
        let path = format!("{NODE}/labels/plan");
        let (status, plan) = send(app, "POST", &path, Some(request)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        json!({"writes": plan["writes"]})
    }

    async fn applied(app: &axum::Router, writes: &Value) -> (StatusCode, Value) {
        send(app, "POST", &format!("{NODE}/labels/apply"), Some(writes)).await
    }

    #[tokio::test]
    async fn two_people_change_different_labels_of_a_node_at_the_same_time() {
        for without_labels in [false, true] {
            let cluster = cluster();
            if without_labels {
                cluster.update(|s| s.nodes[1].metadata.labels = None);
            }
            let app = app(&cluster);
            let one = planned(&app, &json!({"set": {"disk": "ssd"}})).await;
            let other = planned(
                &app,
                &json!({"set": {"example.com/rack": "7"}, "remove": ["gone"]}),
            )
            .await;
            for writes in [&one, &other] {
                let (status, body) = applied(&app, writes).await;
                assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
            }
            let labels = cluster.inspect(|s| s.nodes[1].metadata.labels.clone());
            let labels = labels.unwrap().unwrap();
            assert_eq!(labels["disk"], "ssd");
            assert_eq!(labels["example.com/rack"], "7");
        }
    }

    #[tokio::test]
    async fn labels_are_not_set_on_a_node_that_replaced_the_one_in_the_plan() {
        let cluster = cluster();
        let app = app(&cluster);
        let writes = planned(&app, &json!({"set": {"disk": "ssd"}})).await;
        cluster.update(|s| s.nodes[1].metadata.uid = Some("another".to_owned()));
        let (status, problem) = applied(&app, &writes).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(
            problem["summary"]["key"], "problem.summary.replaced",
            "{problem}"
        );
    }

    #[tokio::test]
    async fn an_apply_of_labels_takes_only_labels_of_people_on_that_node() {
        let cluster = cluster();
        let app = app(&cluster);
        let writes = planned(&app, &json!({"set": {"disk": "ssd"}})).await;
        for (path, value) in [
            ("/target/name", json!("vps-1")),
            ("/write/uid", Value::Null),
            (
                "/write/body",
                json!({"metadata": {"labels": {"kubernetes.io/hostname": "vps-1"}}}),
            ),
            (
                "/write/body",
                json!({"metadata": {"labels": {"disk": "ssd"}, "annotations": {"a": "b"}}}),
            ),
            (
                "/write/body",
                json!({"metadata": {"labels": {"disk": "ssd"}}, "spec": {"unschedulable": true}}),
            ),
            ("/write/body", json!({"metadata": {"labels": null}})),
            ("/write/body", json!({"metadata": {"labels": {"disk": 1}}})),
        ] {
            let mut changed = writes.clone();
            *changed["writes"][0].pointer_mut(path).unwrap() = value.clone();
            let (status, problem) = applied(&app, &changed).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{value}: {problem}");
        }
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// The form of the panel finds most of these first.
    #[tokio::test]
    async fn a_label_kubernetes_does_not_accept_is_refused_in_its_words() {
        let words = "Node \"vps-3\" is invalid: metadata.labels: Invalid value: \"a b\": a valid \
                     label must be an empty string";
        let cluster = cluster();
        cluster.update(|s| {
            s.admission_refusals.insert(
                "Node/vps-3".to_owned(),
                zeabur_core::problem::Status::new(422, "Invalid", words),
            );
        });
        let (status, problem) = send(
            &app(&cluster),
            "POST",
            &format!("{NODE}/labels/plan"),
            Some(&json!({"set": {"disk": "a b"}})),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["kubernetes"]["message"], words, "{problem}");
    }

    #[tokio::test]
    async fn a_workload_of_another_group_is_not_chosen_for_the_service_with_its_name() {
        let mut other = service("Deployment", "api");
        other["group"] = json!("apps.kruise.io");
        let request = json!({"type": "chosen", "services": [other]});
        let path = format!("{NODE}/reservation/plan");
        let (status, body) = send(&app(&cluster()), "POST", &path, Some(&request)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }

    #[tokio::test]
    async fn a_pod_of_another_group_does_not_put_a_service_on_the_node() {
        let cluster = cluster_with(|shop| {
            for pod in &mut shop.pods {
                let mut changed = json!(pod);
                if let Some(owner) = changed.pointer_mut("/metadata/ownerReferences/0")
                    && owner["kind"] == "StatefulSet"
                {
                    owner["apiVersion"] = json!("apps.kruise.io/v1beta1");
                    *pod = read(changed);
                }
            }
        });
        let body = get(&app(&cluster)).await;
        assert_eq!(with(&body, "here"), ["api", "chart", "web"]);
    }
}
