//! A project's placement: a K8up `Schedule` is on the Backups tab of the volume it selects, and
//! besides the project's own lists only the kinds the catalog declares are read.

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::access::SingleCluster;
    use zeabur_api::cluster::catalog::Fixture;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};

    use crate::common::send;

    /// The catalog fixture, with the K8up `Schedule` declaration of the catalog's k8up component.
    fn with_placement(name: &str, bytes: Vec<u8>) -> Vec<u8> {
        if name != "components/k8up.json" {
            return bytes;
        }
        let mut file: Value = serde_json::from_slice(&bytes).unwrap();
        file["declaration"]["placement"] = json!([{
            "apiVersion": "k8up.io/v1", "kind": "Schedule", "capability": "backups",
            "parent": {"selects": {"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                                   "selectorsPath": "spec.backup.labelSelectors",
                                   "matchAnnotations": {"k8up.io/backup": "true"}}}
        }]);
        serde_json::to_vec(&file).unwrap()
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[tokio::test]
    async fn a_schedule_is_on_its_volume_and_only_declared_kinds_are_read() {
        let cluster = MemoryCluster::new(State {
            served: vec![
                ServedResource::readable("k8up.io", "v1", "schedules", "Schedule", true),
                ServedResource::readable("example.com", "v1", "widgets", "Widget", true),
            ],
            dynamic: vec![
                object(json!({"apiVersion": "k8up.io/v1", "kind": "Schedule",
                              "metadata": {"name": "daily", "namespace": "shop", "uid": "u-daily"},
                              "spec": {"backup": {}}})),
                object(json!({"apiVersion": "example.com/v1", "kind": "Widget",
                              "metadata": {"name": "w", "namespace": "shop", "uid": "u-w"}})),
            ],
            ..State::default()
        });
        cluster.update(|s| {
            s.objects.insert(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    persistent_volume_claims: vec![
                        serde_json::from_value(json!({
                            "metadata": {"name": "data", "namespace": "shop", "uid": "u-data",
                                         "annotations": {"k8up.io/backup": "true"}}
                        }))
                        .unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            );
        });
        let recording = Arc::new(Recording::new(cluster));
        let app = zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::<Recording<MemoryCluster>>::clone(
                &recording,
            ))),
            zeabur_api::Options {
                catalog: Some(Arc::new(Fixture(with_placement))),
                ..zeabur_api::Options::default()
            },
        );

        let (status, placement) = send(&app, "GET", "/api/v1/projects/shop/placement", None).await;

        assert_eq!(status, StatusCode::OK, "{placement}");
        let data = placement["roots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|root| root["object"]["name"] == "data")
            .unwrap();
        assert_eq!(data["role"], "volume");
        assert_eq!(data["tabs"][0]["capability"], "backups");
        assert_eq!(data["tabs"][0]["items"][0]["object"]["name"], "daily");
        let calls = recording.calls();
        assert!(
            calls.contains(&"list_objects schedules.k8up.io shop".to_owned()),
            "{calls:?}"
        );
        assert!(
            !calls.iter().any(|call| call.contains("widgets")),
            "{calls:?}"
        );
    }
}
