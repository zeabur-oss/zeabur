//! Opening a database or object store to the internet: the Service a plan writes, and the ones it
//! refuses because no password protects the data or the list of addresses may not hold.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    fn object<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn postgresql() -> DynamicObject {
        object(json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop", "uid": "u-pg"},
            "spec": {"instances": 1, "storage": {"size": "10Gi"}}
        }))
    }

    /// Dragonfly without a password.
    fn cache() -> DynamicObject {
        object(json!({
            "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
            "metadata": {"name": "cache", "namespace": "shop", "uid": "u-cache"},
            "spec": {"replicas": 1}
        }))
    }

    /// `SeaweedFS` without an access key.
    fn files() -> DynamicObject {
        object(json!({
            "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Seaweed",
            "metadata": {"name": "files", "namespace": "shop", "uid": "u-files"},
            "spec": {"s3": {"replicas": 1}}
        }))
    }

    fn service(name: &str, spec: &Value) -> zeabur_kube::k8s_openapi::api::core::v1::Service {
        object(json!({
            "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                         "resourceVersion": "7"},
            "spec": spec
        }))
    }

    /// The Service the Dragonfly Operator makes for `cache`.
    fn cache_service() -> zeabur_kube::k8s_openapi::api::core::v1::Service {
        object(json!({
            "metadata": {"name": "cache", "namespace": "shop", "uid": "u-cache",
                         "resourceVersion": "7",
                         "ownerReferences": [{"apiVersion": "dragonflydb.io/v1alpha1",
                                              "kind": "Dragonfly", "name": "cache", "uid": "u-df"}]},
            "spec": {"selector": {"app": "cache", "role": "master"}, "ports": [{"port": 6379}]}
        }))
    }

    fn cluster(version: &str) -> MemoryCluster {
        let served = [
            ("postgresql.cnpg.io", "v1", "clusters", "Cluster"),
            ("dragonflydb.io", "v1alpha1", "dragonflies", "Dragonfly"),
            ("seaweed.seaweedfs.com", "v1", "seaweeds", "Seaweed"),
            ("seaweed.seaweedfs.com", "v1", "buckets", "Bucket"),
            (
                "networking.k8s.io",
                "v1",
                "networkpolicies",
                "NetworkPolicy",
            ),
        ]
        .into_iter()
        .map(|(group, version, resource, kind)| {
            ServedResource::readable(group, version, resource, kind, true)
        })
        .collect();
        let policy = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "only-the-project", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"cnpg.io/cluster": "pg"}},
                     "ingress": [{"from": [{"podSelector": {}}]}]}
        }));
        MemoryCluster::new(State {
            version: version.to_owned(),
            served,
            dynamic: vec![postgresql(), cache(), files(), policy],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    services: vec![
                        service(
                            "pg-rw",
                            &json!({"type": "ClusterIP", "ipFamilies": ["IPv4"],
                                   "selector": {"cnpg.io/cluster": "pg",
                                                "cnpg.io/instanceRole": "primary"},
                                   "ports": [{"name": "postgres", "port": 5432, "protocol": "TCP",
                                              "targetPort": 5432}]}),
                        ),
                        cache_service(),
                        service(
                            "cache-public-6379",
                            &json!({"type": "LoadBalancer",
                                   "selector": {"app": "cache", "role": "master"},
                                   "ports": [{"port": 6379}]}),
                        ),
                        service(
                            "files-filer",
                            &json!({"selector": {"app": "files"}, "ports": [{"port": 8333}]}),
                        ),
                    ],
                    pods: vec![object(json!({
                        "metadata": {"name": "pg-1", "namespace": "shop",
                                     "labels": {"cnpg.io/cluster": "pg",
                                                "cnpg.io/instanceRole": "primary"}}
                    }))],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    /// The change of a port of the database or store `name`, with `more` fields.
    fn port(
        (group, version, resource): (&str, &str, &str),
        name: &str,
        service: &str,
        port: u16,
        more: &Value,
    ) -> Value {
        let mut change = json!({"op": "publicPort",
            "root": {"resource": {"group": group, "version": version, "resource": resource},
                     "name": name},
            "service": service, "port": port});
        change
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        change
    }

    const PG: (&str, &str, &str) = ("postgresql.cnpg.io", "v1", "clusters");
    const CACHE: (&str, &str, &str) = ("dragonflydb.io", "v1alpha1", "dragonflies");
    const FILES: (&str, &str, &str) = ("seaweed.seaweedfs.com", "v1", "seaweeds");

    async fn plan(cluster: &MemoryCluster, change: &Value) -> (StatusCode, Value) {
        send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [change]})),
        )
        .await
    }

    /// Given a k3s cluster, when a database is opened to one address, then the plan makes a Service
    /// that the database owns, that names the address and has no node port; and it says which
    /// policy keeps the internet out of the pods.
    #[tokio::test]
    async fn a_database_opened_to_one_address_gets_a_service_it_owns_without_a_node_port() {
        let (status, planned) = plan(
            &cluster("v1.37.4+k3s1"),
            &port(
                PG,
                "pg",
                "pg-rw",
                5432,
                &json!({"sourceRanges": ["198.51.100.7"]}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let made = &planned["objects"][0];
        assert_eq!(made["target"]["name"], "pg-rw-public-5432");
        let object = &made["after"];
        assert_eq!(object["metadata"]["ownerReferences"][0]["uid"], "u-pg");
        assert_eq!(
            object["spec"]["loadBalancerSourceRanges"],
            json!(["198.51.100.7/32"])
        );
        assert_eq!(object["spec"]["allocateLoadBalancerNodePorts"], false);
        assert_eq!(
            planned["warnings"][0]["policies"],
            json!(["only-the-project"]),
            "{planned}"
        );
    }

    /// Given a cluster whose load balancer is unknown, when addresses are named, then the plan is
    /// refused, because others might still connect.
    #[tokio::test]
    async fn addresses_are_refused_where_the_cluster_may_ignore_them() {
        let change = port(
            PG,
            "pg",
            "pg-rw",
            5432,
            &json!({"sourceRanges": ["198.51.100.7"]}),
        );
        let (status, problem) = plan(&cluster("v1.37.4"), &change).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["code"], "source_ranges_ignored");
    }

    #[tokio::test]
    async fn nothing_without_a_password_is_opened_and_only_the_port_it_is_reached_at() {
        let cluster = cluster("v1.37.4+k3s1");
        for (change, code) in [
            (
                port(CACHE, "cache", "cache", 6379, &json!({})),
                "no_password",
            ),
            (
                port(FILES, "files", "files-filer", 8333, &json!({})),
                "no_password",
            ),
            (port(PG, "pg", "cache", 6379, &json!({})), "not_its_port"),
            // The operator's workload named in place of the database.
            (
                json!({"op": "publicPort", "service": "cache", "port": 6379,
                       "workload": {"kind": "StatefulSet", "name": "cache"}}),
                "no_password",
            ),
        ] {
            let (status, problem) = plan(&cluster, &change).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
            assert_eq!(problem["code"], code, "{problem}");
            assert_eq!(problem["at"]["change"], 0);
        }
        let (status, problem) = plan(&cluster, &port(PG, "gone", "pg-rw", 5432, &json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
        let secret = port(("", "v1", "secrets"), "pg-app", "pg-rw", 5432, &json!({}));
        let (status, problem) = plan(&cluster, &secret).await;
        assert!(status.is_client_error(), "{problem}");
    }

    /// Given an open port whose database lost its password, when it is closed, then the plan
    /// deletes the Service.
    #[tokio::test]
    async fn a_port_is_closed_whether_or_not_it_could_be_opened() {
        let (status, planned) = plan(
            &cluster("v1.37.4"),
            &port(CACHE, "cache", "cache", 6379, &json!({"remove": true})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let object = &planned["objects"][0];
        assert_eq!(object["target"]["name"], "cache-public-6379");
        assert_eq!(object["write"]["type"], "delete");
    }
}
