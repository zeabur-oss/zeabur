//! Choosing the nodes a service may use, against an in-memory cluster.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, Identity, NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    const WEB: &str = "/api/v1/projects/shop/servers/deployments.apps/web";

    fn read<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn node(name: &str, spec: &Value) -> Value {
        json!({
            "metadata": {"name": name, "uid": format!("uid-{name}"),
                         "labels": {"kubernetes.io/hostname": format!("{name}.example"),
                                    "kubernetes.io/arch": "amd64", "disk": "ssd"}},
            "spec": spec,
            "status": {"conditions": [{"type": "Ready", "status": "True"}],
                       "allocatable": {"cpu": "2", "memory": "1Gi", "pods": "110"}}
        })
    }

    /// `web` asks for 600 MiB and runs on vps-1. vps-2 is full, vps-3 is reserved.
    fn cluster(pod_spec: &Value) -> MemoryCluster {
        let asks = json!({"requests": {"memory": "600Mi"}});
        let pod = |name: &str, node: &str| {
            json!({
                "metadata": {"name": format!("{name}-abc-1"), "namespace": "shop",
                    "uid": format!("p-{name}"), "labels": {"pod-template-hash": "abc"},
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                        "name": format!("{name}-abc"), "uid": "o", "controller": true}]},
                "spec": {"nodeName": node,
                         "containers": [{"name": "main", "image": "x", "resources": asks}],
                         "volumes": pod_spec["volumes"]},
                "status": {"phase": "Running"}
            })
        };
        let mut template = json!({"containers": [{"name": "main", "image": "x"}]});
        json_patch::merge(&mut template, pod_spec);
        let shop = NamespaceObjects {
            namespace: "shop".to_owned(),
            deployments: vec![read(json!({
                "metadata": {"name": "web", "namespace": "shop", "uid": "d", "generation": 1},
                "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "web"}},
                         "template": {"metadata": {"labels": {"app": "web"}}, "spec": template}}
            }))],
            pods: vec![read(pod("web", "vps-1")), read(pod("other", "vps-2"))],
            persistent_volume_claims: vec![read(json!({
                "metadata": {"name": "files", "namespace": "shop"},
                "spec": {"volumeName": "pv-files"}
            }))],
            ..NamespaceObjects::default()
        };
        let taint = json!({"taints": [{"key": "dedicated", "value": "vps-3",
                                       "effect": "NoSchedule"}]});
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec![],
                ..Identity::default()
            },
            namespaces: vec![read(json!({"metadata": {"name": "shop",
                                         "labels": {"zeabur.com/project": "shop"}}}))],
            nodes: vec![
                read(node("vps-1", &json!({}))),
                read(node("vps-2", &json!({}))),
                read(node("vps-3", &taint)),
            ],
            objects: BTreeMap::from([("shop".to_owned(), shop)]),
            served: vec![ServedResource::readable(
                "",
                "v1",
                "persistentvolumes",
                "PersistentVolume",
                false,
            )],
            dynamic: vec![read::<DynamicObject>(json!({
                "apiVersion": "v1", "kind": "PersistentVolume",
                "metadata": {"name": "pv-files"},
                "spec": {"nodeAffinity": {"required": {"nodeSelectorTerms": [
                    {"matchExpressions": [{"key": "kubernetes.io/hostname", "operator": "In",
                                           "values": ["vps-1.example"]}]}]}}}
            }))],
            ..State::default()
        })
    }

    async fn servers(cluster: &MemoryCluster) -> Value {
        let (status, body) = send(&app(cluster), "GET", WEB, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn plan(cluster: &MemoryCluster, choice: Value) -> (StatusCode, Value) {
        let request = json!({"changes": [{"op": "servers", "name": "web", "choice": choice,
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"}}]});
        let path = "/api/v1/projects/shop/plan";
        send(&app(cluster), "POST", path, Some(&request)).await
    }

    #[tokio::test]
    async fn each_node_says_what_keeps_a_replica_off() {
        let body = servers(&cluster(&json!({}))).await;
        assert_eq!(body["choice"], json!({"type": "all", "reserved": []}));
        assert_eq!(body.get("dataOn"), None);
        let said: Vec<Value> = body["servers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| json!([s["name"], s["room"], s["here"]]))
            .collect();
        assert_eq!(
            said,
            [
                json!(["vps-1", false, true]),
                json!(["vps-2", false, false]),
                json!(["vps-3", true, false]),
            ],
            "room is for one more replica"
        );
    }

    #[tokio::test]
    async fn a_volume_of_one_node_keeps_the_service_there() {
        let mounts = json!({"volumes": [{"name": "files",
                                         "persistentVolumeClaim": {"claimName": "files"}}]});
        let cluster = cluster(&mounts);
        assert_eq!(servers(&cluster).await["dataOn"], "vps-1");
        cluster.update(|s| s.objects.get_mut("shop").unwrap().pods.clear());
        assert_eq!(
            servers(&cluster).await["dataOn"],
            "vps-1",
            "a stopped service still has its data"
        );
    }

    /// CloudNativePG makes the pods of a database itself, without a StatefulSet.
    #[tokio::test]
    async fn a_volume_of_one_node_keeps_a_database_there() {
        let cluster = cluster(&json!({}));
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "postgresql.cnpg.io",
                "v1",
                "clusters",
                "Cluster",
                true,
            ));
            s.dynamic.push(read(json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "orders", "namespace": "shop", "uid": "c"},
                "spec": {"instances": 1}
            })));
            s.objects.get_mut("shop").unwrap().pods.push(read(json!({
                "metadata": {"name": "orders-1", "namespace": "shop", "uid": "p-orders",
                    "ownerReferences": [{"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                        "name": "orders", "uid": "c", "controller": true}]},
                "spec": {"nodeName": "vps-1", "containers": [{"name": "postgres", "image": "x"}],
                    "volumes": [{"name": "pgdata",
                                 "persistentVolumeClaim": {"claimName": "files"}}]},
                "status": {"phase": "Running"}
            })));
        });
        let path = "/api/v1/projects/shop/servers/clusters.postgresql.cnpg.io/orders";
        let (status, body) = send(&app(&cluster), "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["dataOn"], "vps-1");
    }

    #[tokio::test]
    async fn a_label_of_the_system_shows_only_where_the_service_uses_it() {
        let labels = |body: &Value| body["servers"][0]["labels"].clone();
        let plain = servers(&cluster(&json!({}))).await;
        assert_eq!(labels(&plain), json!({"disk": "ssd"}));
        let arch = json!({"nodeSelector": {"kubernetes.io/arch": "amd64"}});
        let by_arch = servers(&cluster(&arch)).await;
        assert_eq!(by_arch["choice"]["type"], "labels");
        assert_eq!(
            labels(&by_arch),
            json!({"disk": "ssd", "kubernetes.io/arch": "amd64"})
        );
    }

    #[tokio::test]
    async fn one_choice_writes_the_affinity_and_the_toleration() {
        let choice = json!({"type": "servers", "servers": ["vps-3"], "otherwise": "wait"});
        let (status, body) = plan(&cluster(&json!({})), choice).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let after = body["objects"][0]["afterYaml"].as_str().unwrap();
        for written in ["vps-3.example", "key: dedicated"] {
            assert!(after.contains(written), "{after}");
        }
        assert_eq!(
            body["preview"]["rollouts"][0]["workload"]["name"], "web",
            "the plan says that the replicas are replaced: {body}"
        );
    }

    #[tokio::test]
    async fn a_choice_does_not_replace_rules_it_cannot_show() {
        let apart = json!({"affinity": {"nodeAffinity": {
            "requiredDuringSchedulingIgnoredDuringExecution": {"nodeSelectorTerms": [
                {"matchExpressions": [{"key": "disk", "operator": "NotIn", "values": ["hdd"]}]}]}}}});
        let cluster = cluster(&apart);
        assert_eq!(servers(&cluster).await["choice"], json!(null));
        let (status, body) = plan(&cluster, json!({"type": "all"})).await;
        assert!(status.is_client_error(), "{body}");
        assert!(body.to_string().contains("custom_servers"), "{body}");
    }

    #[tokio::test]
    async fn a_choice_of_nothing_is_refused_and_a_person_without_nodes_gets_the_reason() {
        let cluster = cluster(&json!({}));
        let nothing = json!({"type": "servers", "servers": [], "otherwise": "wait"});
        let (status, body) = plan(&cluster, nothing).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        cluster.update(|s| {
            s.forbidden_resources.insert("nodes".to_owned());
        });
        let (status, body) = send(&app(&cluster), "GET", WEB, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }
}
