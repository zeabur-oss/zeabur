//! What uses an installed component.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    fn cluster(objects: Vec<Value>) -> MemoryCluster {
        MemoryCluster::new(State {
            dynamic: objects
                .into_iter()
                .map(|o| serde_json::from_value(o).unwrap())
                .collect(),
            served: vec![ServedResource::readable(
                "postgresql.cnpg.io",
                "v1",
                "clusters",
                "Cluster",
                true,
            )],
            ..State::default()
        })
    }

    async fn users(cluster: &MemoryCluster, component: &str) -> (StatusCode, Value) {
        let path = format!("/api/v1/cluster/components/{component}/users");
        send(&app(cluster), "GET", &path, None).await
    }

    fn deployment(namespace: &str, name: &str, annotations: &Value) -> Value {
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": namespace, "annotations": annotations},
            "spec": {}
        })
    }

    #[tokio::test]
    async fn a_database_operator_names_the_databases_it_runs() {
        let database = json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db", "namespace": "shop"}, "spec": {}
        });
        let (status, answer) = users(&cluster(vec![database]), "cloudnative-pg").await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(
            answer,
            json!({"known": true, "items": [
                {"namespace": "shop", "name": "db", "kind": "Cluster",
                    "database": {"engine": "postgresql", "provider": "cloudnative-pg", "unmanaged": false}}]})
        );
    }

    #[tokio::test]
    async fn keda_names_what_it_scales_and_the_jobs_it_starts() {
        let user = |kind: &str, name: &str| {
            json!({"apiVersion": "keda.sh/v1alpha1", "kind": kind,
                "metadata": {"name": name, "namespace": "shop"}, "spec": {}})
        };
        let cluster = cluster(vec![
            user("ScaledObject", "web"),
            user("ScaledJob", "resize"),
        ]);
        let served =
            |resource, kind| ServedResource::readable("keda.sh", "v1alpha1", resource, kind, true);
        cluster.update(|s| {
            s.served = vec![
                served("scaledobjects", "ScaledObject"),
                served("scaledjobs", "ScaledJob"),
            ];
        });
        let (_, answer) = users(&cluster, "keda").await;
        let items = answer["items"].as_array().unwrap();
        for (kind, name) in [("ScaledObject", "web"), ("ScaledJob", "resize")] {
            let expected = json!({"namespace": "shop", "name": name, "kind": kind});
            assert!(items.contains(&expected), "{answer}");
        }
    }

    #[tokio::test]
    async fn reloader_names_the_workloads_that_ask_for_a_restart() {
        let cluster = cluster(vec![
            deployment(
                "shop",
                "web",
                &json!({"reloader.stakater.com/auto": "true"}),
            ),
            deployment("shop", "api", &json!({})),
        ]);
        let (_, answer) = users(&cluster, "reloader").await;
        assert_eq!(
            answer["items"],
            json!([{"namespace": "shop", "name": "web", "kind": "Deployment"}])
        );
    }

    #[tokio::test]
    async fn longhorn_names_the_claims_of_its_classes() {
        let class = |name: &str, provisioner: &str| {
            serde_json::from_value(json!({"metadata": {"name": name}, "provisioner": provisioner}))
                .unwrap()
        };
        let claim = |name: &str, class: &str| {
            serde_json::from_value(json!({"metadata": {"name": name, "namespace": "shop"},
                "spec": {"storageClassName": class}}))
            .unwrap()
        };
        let cluster = cluster(Vec::new());
        cluster.update(|s| {
            s.storage_classes = Some(vec![
                class("longhorn", "driver.longhorn.io"),
                class("local-path", "rancher.io/local-path"),
            ]);
            s.objects.insert(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    persistent_volume_claims: vec![
                        claim("data", "longhorn"),
                        claim("cache", "local-path"),
                    ],
                    ..NamespaceObjects::default()
                },
            );
        });
        let (_, answer) = users(&cluster, "longhorn").await;
        assert_eq!(
            answer["items"],
            json!([{"namespace": "shop", "name": "data", "kind": "PersistentVolumeClaim"}])
        );
    }

    #[tokio::test]
    async fn no_user_is_not_the_same_as_not_known() {
        let cluster = cluster(Vec::new());
        let (_, none) = users(&cluster, "keda").await;
        assert_eq!(none, json!({"known": true, "items": []}));
        let (_, unknown) = users(&cluster, "traefik").await;
        assert_eq!(unknown, json!({"known": false, "items": []}));
    }

    #[tokio::test]
    async fn a_refused_read_is_no_empty_list() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| {
            s.forbidden_resources.insert("deployments.apps".to_owned());
        });
        let (status, _) = users(&cluster, "reloader").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}
