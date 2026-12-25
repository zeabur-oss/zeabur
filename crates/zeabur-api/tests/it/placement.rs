//! A project's placement: a K8up `Schedule` that selects a volume is not in Other resources, and
//! besides the project's own lists only the kinds the catalog declares and those of databases are
//! read. An object in Other resources has the columns `kubectl get` prints for its kind. What a
//! person may not read is unknown, not absent.

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::access::SingleCluster;
    use zeabur_api::cluster::catalog::Fixture;
    use zeabur_kube::memory::{MemoryCluster, PrinterColumn, State};
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};
    use zeabur_model::placement::{KindRef, ProjectPlacement, RootKind, UnplacedReason};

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

    #[tokio::test]
    async fn discovery_failure_is_visible_even_when_other_is_empty() {
        let cluster = MemoryCluster::new(State {
            discovery_error: Some(zeabur_kube::ClusterError::Transport("offline".to_owned())),
            ..State::default()
        });
        cluster.update(|s| {
            s.objects.insert(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    ..NamespaceObjects::default()
                },
            );
        });
        let app = zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster))),
            zeabur_api::Options {
                catalog: Some(Arc::new(Fixture(with_placement))),
                ..zeabur_api::Options::default()
            },
        );
        let (status, placement) = send(&app, "GET", "/api/v1/projects/shop/placement", None).await;
        assert_eq!(status, StatusCode::OK, "{placement}");
        assert_eq!(placement["errors"][0]["code"], 503, "{placement}");
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[tokio::test]
    async fn a_schedule_goes_with_its_volume_and_only_declared_kinds_are_read() {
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
        assert_eq!(placement["other"], json!([]), "{placement}");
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

    #[tokio::test]
    async fn other_resources_have_the_columns_kubectl_get_prints() {
        let schedule = |name: &str| {
            object(json!({"apiVersion": "k8up.io/v1", "kind": "Schedule",
                          "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                                       "creationTimestamp": "2026-12-07T00:00:00Z"},
                          "spec": {"backup": {"schedule": "@daily"}},
                          "status": {"phase": "Ready"}}))
        };
        let column = |name: &str, path: &str, priority: i32| PrinterColumn {
            name: name.to_owned(),
            type_: "string".to_owned(),
            json_path: path.to_owned(),
            priority,
        };
        let cluster = MemoryCluster::new(State {
            served: vec![ServedResource::readable(
                "k8up.io",
                "v1",
                "schedules",
                "Schedule",
                true,
            )],
            dynamic: vec![schedule("daily"), schedule("weekly")],
            printer_columns: [(
                "schedules.k8up.io".to_owned(),
                vec![
                    column("Phase", ".status.phase", 0),
                    column("Backup", ".spec.backup.schedule", 1),
                ],
            )]
            .into(),
            now: 1_796_619_600,
            ..State::default()
        });
        let app = zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster))),
            zeabur_api::Options {
                catalog: Some(Arc::new(Fixture(with_placement))),
                ..zeabur_api::Options::default()
            },
        );

        let (status, placement) = send(&app, "GET", "/api/v1/projects/shop/placement", None).await;

        assert_eq!(status, StatusCode::OK, "{placement}");
        assert_eq!(
            placement["columns"],
            json!([{"apiVersion": "k8up.io/v1", "kind": "Schedule", "columns": [
                {"name": "Name", "type": "string", "format": "name", "description": "", "priority": 0},
                {"name": "Phase", "type": "string", "format": "", "description": "", "priority": 0},
            ]}])
        );
        assert_eq!(
            placement["other"][0],
            json!({"object": {"group": "k8up.io", "kind": "Schedule", "name": "daily"},
                   "apiVersion": "k8up.io/v1",
                   "readiness": {"status": "current", "reason": "noReadyCondition"},
                   "health": "ok",
                   "cells": ["daily", "Ready"]})
        );
    }

    #[tokio::test]
    async fn a_kind_with_no_printer_columns_shows_its_age() {
        let cluster = MemoryCluster::new(State {
            served: vec![ServedResource::readable(
                "k8up.io",
                "v1",
                "schedules",
                "Schedule",
                true,
            )],
            dynamic: vec![object(
                json!({"apiVersion": "k8up.io/v1", "kind": "Schedule",
                       "metadata": {"name": "daily", "namespace": "shop", "uid": "u-daily",
                                    "creationTimestamp": "2026-12-07T00:00:00Z"},
                       "spec": {"backup": {}}}),
            )],
            now: 1_796_619_600,
            ..State::default()
        });
        let app = zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster))),
            zeabur_api::Options {
                catalog: Some(Arc::new(Fixture(with_placement))),
                ..zeabur_api::Options::default()
            },
        );

        let (status, placement) = send(&app, "GET", "/api/v1/projects/shop/placement", None).await;

        assert_eq!(status, StatusCode::OK, "{placement}");
        assert_eq!(placement["columns"][0]["columns"][1]["name"], "Age");
        assert_eq!(placement["other"][0]["cells"], json!(["daily", "5h"]));
    }

    /// A database without dependents is listed, and a Secret that a workload the person may not
    /// list could read has an unknown place.
    #[tokio::test]
    async fn objects_say_what_they_belong_to_and_what_could_not_be_read() {
        let cluster = MemoryCluster::new(State {
            served: vec![ServedResource::readable(
                "postgresql.cnpg.io",
                "v1",
                "clusters",
                "Cluster",
                true,
            )],
            dynamic: vec![object(
                json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                       "metadata": {"name": "pg", "namespace": "shop", "uid": "u-pg"}}),
            )],
            forbidden_in_namespaces: ["cronjobs.batch".to_owned()].into(),
            ..State::default()
        });
        cluster.update(|s| {
            s.objects.insert(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    config_maps: vec![
                        serde_json::from_value(json!({
                            "metadata": {"name": "settings", "namespace": "shop", "uid": "u-s"}
                        }))
                        .unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            );
        });
        let app = zeabur_api::router(Arc::new(SingleCluster(Arc::new(cluster))));

        let (status, body) = send(&app, "GET", "/api/v1/projects/shop/placement", None).await;

        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["errors"][0]["details"]["kind"], "cronjobs", "{body}");
        let placement: ProjectPlacement = serde_json::from_value(body).unwrap();
        let find = |name: &str| {
            placement
                .objects
                .iter()
                .find(|o| o.object.name == name)
                .unwrap()
        };
        let database = find("pg");
        assert_eq!(database.resource.as_deref(), Some("clusters"));
        assert_eq!(database.roots[0].kind, RootKind::Database);
        assert_eq!(
            find("settings").unplaced.as_ref().unwrap().reason,
            UnplacedReason::UnreadKinds {
                kinds: vec![KindRef::new("batch", "CronJob")]
            }
        );
    }
}
