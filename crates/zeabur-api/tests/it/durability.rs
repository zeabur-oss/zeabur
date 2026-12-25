//! A database whose data is on the pod alone is a gap of the project, and a change that
//! replaces or removes the pod loses it.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{from_value, json};
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects};

    use crate::common::{app, send};

    #[tokio::test]
    async fn a_database_without_a_volume_is_a_gap_and_a_new_disk_or_a_stop_loses_its_data() {
        let namespace: Namespace = from_value(json!({"metadata": {"name": "shop"}})).unwrap();
        let db = json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "db", "namespace": "shop"},
            "spec": {"selector": {"matchLabels": {"app": "db"}},
                "template": {"metadata": {"labels": {"app": "db"}},
                    "spec": {"containers": [{"name": "mysql", "image": "mysql:8.4"}]}}}
        });
        let cluster = MemoryCluster::new(State {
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
                    deployments: vec![from_value(db).unwrap()],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        });
        let (status, body) = send(&app(&cluster), "GET", "/api/v1/projects/shop/gaps", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let gap = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["rule"] == "ephemeral-data")
            .unwrap_or_else(|| panic!("no ephemeral-data gap in {body}"));
        assert_eq!(gap["severity"], "warning");
        assert_eq!(gap["message"]["key"], "gap.ephemeralData.none");
        assert_eq!(gap["fix"], json!({"type": "manual"}));

        // A new disk starts empty and replaces the pod that has the data; a stop removes the pod.
        let workload = json!({"kind": "Deployment", "name": "db"});
        for change in [
            json!({"op": "addVolume", "workload": workload, "container": "mysql",
                "volume": {"name": "data", "mountPath": "/var/lib/mysql", "size": "1Gi"}}),
            json!({"op": "scale", "workload": workload, "replicas": 0}),
        ] {
            let (status, plan) = send(
                &app(&cluster),
                "POST",
                "/api/v1/projects/shop/plan",
                Some(&json!({"changes": [change]})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{plan}");
            assert_eq!(
                plan["preview"]["dataLoss"],
                json!([{"kind": "container", "workload": workload,
                    "mountPaths": ["/var/lib/mysql"]}])
            );
        }
    }

    #[test]
    fn the_advised_operator_is_the_one_that_runs_the_engine() {
        for operator in &zeabur_gaps::OPERATORS {
            let provider = zeabur_modules::databases::PROVIDERS
                .iter()
                .find(|p| p.module.component == Some(operator.component))
                .unwrap_or_else(|| panic!("no provider for {}", operator.component));
            assert_eq!(
                serde_json::to_value(provider.engine).unwrap(),
                operator.engine
            );
        }
    }
}
