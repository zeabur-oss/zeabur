//! Deleting a project through the API, against an in-memory cluster: the plan says what goes and
//! what stays; the apply deletes only the Namespace, as the person; Zeabur's own namespaces are
//! refused; a missing right is told; a project being deleted says what holds
//! it, and a force deletion removes those finalizers as the person, without writing the Namespace.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Service};
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};

    use crate::common::{app, apply_body, plan_and_apply, send};

    fn namespace(name: &str, extra: &Value) -> Namespace {
        let mut object = json!({"apiVersion": "v1", "kind": "Namespace",
            "metadata": {"name": name, "uid": format!("{name}-uid"), "resourceVersion": "5",
                "labels": {"zeabur.com/project": "true"}}});
        if let (Some(metadata), Some(extra)) = (
            object["metadata"].as_object_mut(),
            extra.get("metadata").and_then(Value::as_object),
        ) {
            metadata.extend(extra.clone());
        }
        if let Some(status) = extra.get("status") {
            object["status"] = status.clone();
        }
        serde_json::from_value(object).unwrap()
    }

    fn database(finalizers: &[&str]) -> DynamicObject {
        serde_json::from_value(
            json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db", "namespace": "shop", "uid": "db-uid",
                "resourceVersion": "9", "finalizers": finalizers},
            "spec": {"instances": 1}}),
        )
        .unwrap()
    }

    fn cluster(shop: Namespace) -> MemoryCluster {
        let web: Deployment = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop", "uid": "web-uid", "resourceVersion": "3"},
            "spec": {"selector": {}, "template": {"spec": {"containers": [{"name": "web", "image": "nginx"}]}}}}))
        .unwrap();
        MemoryCluster::new(State {
            namespaces: vec![
                shop,
                namespace("zeabur-identity", &json!({})),
                namespace(
                    "traefik",
                    &json!({"metadata": {"labels": {
                    "zeabur.com/project": "true", "zeabur.com/platform": "true"}}}),
                ),
            ],
            objects: [(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![web],
                    ..NamespaceObjects::default()
                },
            )]
            .into(),
            served: vec![ServedResource::readable(
                "postgresql.cnpg.io",
                "v1",
                "clusters",
                "Cluster",
                true,
            )],
            dynamic: vec![database(&["cnpg.io/cleanup"])],
            ..State::default()
        })
    }

    fn deletes_project(plan: &Value) -> &Value {
        plan["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["type"] == "deletesProject")
            .unwrap_or_else(|| panic!("no deletesProject in {plan}"))
    }

    #[tokio::test]
    async fn a_project_with_a_database_goes_away_with_its_namespace() {
        let cluster = cluster(namespace("shop", &json!({})));
        let app = app(&cluster);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "deleteProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let gone = deletes_project(&plan);
        assert_eq!(
            gone["services"],
            json!([{"kind": "Deployment", "name": "web"}])
        );
        assert_eq!(
            gone["databases"],
            json!([{"kind": "Cluster", "name": "db"}])
        );

        let (status, applied) =
            plan_and_apply(&app, "shop", json!([{"op": "deleteProject"}])).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let deleted: Vec<(String, String)> = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .filter(|w| matches!(w.body, zeabur_kube::WriteBody::Delete(_)))
                    .map(|w| (w.target.kind.clone(), w.target.name.clone()))
                    .collect()
            })
            .unwrap();
        assert_eq!(deleted, [("Namespace".to_owned(), "shop".to_owned())]);
        let (_, list) = send(&app, "GET", "/api/v1/projects", None).await;
        assert!(
            !list["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "shop"),
            "{list}"
        );
    }

    /// Given a deletion plan, when a database is made in the project before the apply, then the
    /// project is deleted all the same: the review says that everything in it goes.
    #[tokio::test]
    async fn a_database_made_after_the_plan_goes_with_the_project() {
        let cluster = cluster(namespace("shop", &json!({})));
        let app = app(&cluster);
        let changes = json!([{"op": "deleteProject"}]);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": changes})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        cluster.update(|s| {
            let mut late = database(&[]);
            late.metadata.name = Some("late".to_owned());
            late.metadata.uid = Some("late-uid".to_owned());
            s.dynamic.push(late);
        });
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&changes, &plan)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(applied["applied"][0]["target"]["name"], "shop", "{applied}");
    }

    /// Given a deletion plan, when the project is deleted and made again under its name before the
    /// apply, then the apply is refused: the review was of another project.
    #[tokio::test]
    async fn a_project_made_again_after_the_plan_is_not_deleted() {
        let cluster = cluster(namespace("shop", &json!({})));
        let app = app(&cluster);
        let changes = json!([{"op": "deleteProject"}]);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": changes})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        cluster.update(|s| {
            for namespace in &mut s.namespaces {
                if namespace.metadata.name.as_deref() == Some("shop") {
                    namespace.metadata.uid = Some("another-uid".to_owned());
                }
            }
        });
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&changes, &plan)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }

    #[tokio::test]
    async fn zeabur_and_component_namespaces_are_refused() {
        let cluster = cluster(namespace("shop", &json!({})));
        let app = app(&cluster);
        for project in ["zeabur-identity", "traefik"] {
            let (status, problem) = send(
                &app,
                "POST",
                &format!("/api/v1/projects/{project}/plan"),
                Some(&json!({"changes": [{"op": "deleteProject"}]})),
            )
            .await;
            assert_ne!(status, StatusCode::OK, "{project}: {problem}");
            assert!(
                problem["type"]
                    .as_str()
                    .unwrap()
                    .ends_with("system-namespace"),
                "{project}: {problem}"
            );
        }
        assert!(
            cluster.inspect(|s| s.writes.is_empty()).unwrap(),
            "a refused plan writes nothing"
        );
    }

    #[tokio::test]
    async fn without_the_right_to_delete_the_namespace_the_plan_says_so_and_the_apply_is_refused() {
        let cluster = cluster(namespace("shop", &json!({})));
        cluster.update(|s| s.forbidden_writes = BTreeSet::from(["Namespace/shop".to_owned()]));
        let app = app(&cluster);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "deleteProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let rights = plan["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["type"] == "rightsMissing")
            .unwrap_or_else(|| panic!("{plan}"));
        assert!(
            rights["rights"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["verb"] == "delete" && r["resource"] == "namespaces"),
            "{rights}"
        );
        let (status, problem) =
            plan_and_apply(&app, "shop", json!([{"op": "deleteProject"}])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }

    fn k8up_snapshots() -> ServedResource {
        ServedResource::readable("k8up.io", "v1", "snapshots", "Snapshot", true)
    }

    #[tokio::test]
    async fn a_refused_backup_read_leaves_the_backups_out_and_names_the_right() {
        let cluster = cluster(namespace("shop", &json!({})));
        cluster.update(|s| {
            s.served.push(k8up_snapshots());
            s.forbidden_in_namespaces = BTreeSet::from(["snapshots.k8up.io".to_owned()]);
        });
        let app = app(&cluster);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "deleteProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(deletes_project(&plan)["backups"], json!([]));
        let rights = plan["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["type"] == "rightsMissing")
            .unwrap_or_else(|| panic!("{plan}"));
        assert!(
            rights["rights"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["verb"] == "list"
                    && r["group"] == "k8up.io"
                    && r["resource"] == "snapshots"
                    && r["namespace"] == "shop"),
            "{rights}"
        );
    }

    #[tokio::test]
    async fn a_volume_backup_whose_schedule_was_stopped_is_told_from_its_snapshots() {
        let cluster = cluster(namespace("shop", &json!({})));
        let s3: Service = serde_json::from_value(json!({
            "metadata": {"name": "files-s3", "namespace": "shop"},
            "spec": {"ports": [{"port": 9000}]}}))
        .unwrap();
        let snapshot = |id: &str, repository: &str| -> DynamicObject {
            serde_json::from_value(json!({
                "apiVersion": "k8up.io/v1", "kind": "Snapshot",
                "metadata": {"name": id, "namespace": "shop"},
                "spec": {"id": id, "date": "2026-09-01T03:00:00Z", "repository": repository,
                         "paths": ["/data/uploads"]}}))
            .unwrap()
        };
        cluster.update(|s| {
            s.served.push(k8up_snapshots());
            s.dynamic
                .push(snapshot("aaaaaaaa", "s3:http://files-s3:9000/backups"));
            s.dynamic
                .push(snapshot("bbbbbbbb", "s3:https://s3.example.com/shop"));
            if let Some(shop) = s.objects.get_mut("shop") {
                shop.services.push(s3);
            }
        });
        let app = app(&cluster);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "deleteProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            deletes_project(&plan)["backups"],
            json!([
                {"kind": "volume", "name": "uploads", "fate": "goes", "keptIn": "files-s3"},
                {"kind": "volume", "name": "uploads", "fate": "stays"},
            ])
        );
    }

    #[tokio::test]
    async fn a_snapshot_that_does_not_read_leaves_its_backup_unknown_not_absent() {
        let cluster = cluster(namespace("shop", &json!({})));
        let snapshot = |name: &str, spec: Value| -> DynamicObject {
            serde_json::from_value(json!({
                "apiVersion": "k8up.io/v1", "kind": "Snapshot",
                "metadata": {"name": name, "namespace": "shop"},
                "spec": spec}))
            .unwrap()
        };
        cluster.update(|s| {
            s.served.push(k8up_snapshots());
            s.dynamic.push(snapshot(
                "aaaaaaaa",
                json!({"id": "aaaaaaaa", "date": "2026-09-01T03:00:00Z",
                       "repository": "s3:https://s3.example.com/shop", "paths": ["/data/uploads"]}),
            ));
            s.dynamic.push(snapshot(
                "bbbbbbbb",
                json!({"id": "bbbbbbbb", "repository": "s3:https://s3.example.com/shop",
                       "paths": ["/data/cache"]}),
            ));
        });
        let app = app(&cluster);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "deleteProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let backups = deletes_project(&plan)["backups"].as_array().unwrap();
        assert!(
            backups.contains(&json!({"kind": "volume", "name": "uploads", "fate": "stays"})),
            "{backups:?}"
        );
        assert!(
            backups.contains(&json!({"kind": "volume", "name": "bbbbbbbb", "fate": "unknown"})),
            "{backups:?}"
        );
    }

    #[tokio::test]
    async fn a_velero_backup_that_does_not_read_is_no_backup_of_the_project() {
        let velero_backup = |name: &str, spec: Value| -> DynamicObject {
            serde_json::from_value(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": name, "namespace": "velero"},
                "spec": spec, "status": {"phase": "Completed"}}))
            .unwrap()
        };
        let unread = velero_backup("unread", json!({"includedNamespaces": "shop"}));
        let whole = velero_backup("whole", json!({"includedNamespaces": ["shop"]}));
        let project = json!({"kind": "project", "name": "shop", "fate": "unknown"});
        for (backups, listed, unknown) in [
            (vec![unread.clone()], json!([]), json!(true)),
            (vec![unread, whole], json!([project]), Value::Null),
        ] {
            let cluster = cluster(namespace("shop", &json!({})));
            cluster.update(|s| {
                s.served.push(ServedResource::readable(
                    "velero.io",
                    "v1",
                    "backups",
                    "Backup",
                    true,
                ));
                s.dynamic.extend(backups);
            });
            let (status, plan) = send(
                &app(&cluster),
                "POST",
                "/api/v1/projects/shop/plan",
                Some(&json!({"changes": [{"op": "deleteProject"}]})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{plan}");
            let deletion = deletes_project(&plan);
            assert_eq!(deletion["backups"], listed);
            assert_eq!(deletion["projectBackupUnknown"], unknown);
        }
    }

    #[tokio::test]
    async fn a_project_being_deleted_says_what_holds_it_and_is_not_deleted_twice() {
        let terminating = namespace(
            "shop",
            &json!({
                "metadata": {"deletionTimestamp": "2026-10-26T00:00:00Z"},
                "status": {"phase": "Terminating", "conditions": [
                    {"type": "NamespaceContentRemaining", "status": "True",
                     "message": "Some resources are remaining: clusters.postgresql.cnpg.io has 1 resource instances"},
                    {"type": "NamespaceFinalizersRemaining", "status": "True",
                     "message": "Some content in the namespace has finalizers remaining: cnpg.io/cleanup in 1 resource instances"}
                ]}
            }),
        );
        let cluster = cluster(terminating);
        let app = app(&cluster);
        let (status, ns) = send(&app, "GET", "/api/v1/projects/shop/namespace", None).await;
        assert_eq!(status, StatusCode::OK, "{ns}");
        assert_eq!(
            ns["deleting"]["held"],
            json!([{"group": "postgresql.cnpg.io", "resource": "clusters", "kind": "Cluster",
                "name": "db", "finalizers": ["cnpg.io/cleanup"]}]),
            "{ns}"
        );
        assert_eq!(ns["deleting"]["stalled"], true, "{ns}");
        let (_, list) = send(&app, "GET", "/api/v1/projects", None).await;
        let shop = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "shop")
            .cloned()
            .unwrap();
        assert_eq!(shop["deleting"], true);
        let (status, problem) =
            plan_and_apply(&app, "shop", json!([{"op": "deleteProject"}])).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    }

    /// Given a deletion that began a moment ago, when its database still has a finalizer, then it
    /// is not stalled: the operator is cleaning up.
    #[tokio::test]
    async fn a_deletion_that_just_began_is_not_stalled_by_a_finalizer() {
        let cluster = held();
        cluster.update(|s| {
            for namespace in &mut s.namespaces {
                if let Some(since) = &mut namespace.metadata.deletion_timestamp {
                    since.0 = Timestamp::now();
                }
            }
        });
        let app = app(&cluster);
        let (status, ns) = send(&app, "GET", "/api/v1/projects/shop/namespace", None).await;
        assert_eq!(status, StatusCode::OK, "{ns}");
        assert_eq!(ns["deleting"]["held"][0]["name"], "db", "{ns}");
        assert_eq!(ns["deleting"]["stalled"], false, "{ns}");
    }

    /// A project whose Namespace the database's finalizers hold.
    fn held() -> MemoryCluster {
        let terminating = namespace(
            "shop",
            &json!({
                "metadata": {"deletionTimestamp": "2026-10-26T00:00:00Z"},
                "status": {"phase": "Terminating", "conditions": [
                    {"type": "NamespaceContentRemaining", "status": "True",
                     "message": "Some resources are remaining: clusters.postgresql.cnpg.io has 1 resource instances"},
                    {"type": "NamespaceFinalizersRemaining", "status": "True",
                     "message": "Some content in the namespace has finalizers remaining: cnpg.io/cleanup in 1 resource instances"}
                ]}
            }),
        );
        let cluster = cluster(terminating);
        cluster.update(|s| {
            for object in &mut s.dynamic {
                object.metadata.deletion_timestamp =
                    Some(serde_json::from_value(json!("2026-10-26T00:00:00Z")).unwrap());
            }
        });
        cluster
    }

    #[tokio::test]
    async fn a_force_deletion_patches_only_the_held_objects_and_not_the_namespace() {
        let cluster = held();
        let app = app(&cluster);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "forceDeleteProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert!(
            plan["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["type"] == "removesFinalizers"
                    && w["objects"]
                        == json!([{"kind": "Cluster", "name": "db",
                        "finalizers": ["cnpg.io/cleanup"], "kubernetes": false,
                        "thirdParty": true}])),
            "{plan}"
        );

        let (status, applied) =
            plan_and_apply(&app, "shop", json!([{"op": "forceDeleteProject"}])).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let written: Vec<(String, String, bool)> = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .map(|w| {
                        let empties = matches!(&w.body, zeabur_kube::WriteBody::JsonPatch(ops)
                            if ops.as_array().unwrap().contains(
                                &json!({"op": "replace", "path": "/metadata/finalizers", "value": []})));
                        (w.target.kind.clone(), w.target.name.clone(), empties)
                    })
                    .collect()
            })
            .unwrap();
        assert_eq!(written, [("Cluster".to_owned(), "db".to_owned(), true)]);
    }

    #[tokio::test]
    async fn a_force_deletion_without_the_right_to_patch_a_held_object_names_that_right() {
        let cluster = held();
        cluster.update(|s| {
            s.refused_rights.insert("patch clusters".to_owned());
        });
        let app = app(&cluster);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "forceDeleteProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let rights = plan["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["type"] == "rightsMissing")
            .unwrap_or_else(|| panic!("{plan}"));
        assert!(
            rights["rights"].as_array().unwrap().iter().any(|r| {
                r["verb"] == "patch"
                    && r["resource"] == "clusters"
                    && r["name"] == "db"
                    && r["namespace"] == "shop"
            }),
            "{rights}"
        );
    }

    #[tokio::test]
    async fn a_force_deletion_is_refused_when_a_finalizer_went_after_the_plan() {
        let cluster = held();
        cluster.update(|s| {
            for object in &mut s.dynamic {
                object.metadata.generation = Some(2);
                object.metadata.finalizers = Some(vec![
                    "cnpg.io/cleanup".to_owned(),
                    "cnpg.io/backup".to_owned(),
                ]);
            }
        });
        let app = app(&cluster);
        let (status, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "forceDeleteProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        cluster.update(|s| {
            for object in &mut s.dynamic {
                object.metadata.finalizers = Some(vec!["cnpg.io/cleanup".to_owned()]);
                object.metadata.resource_version = Some("10".to_owned());
            }
        });

        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(
                &json!([{"op": "forceDeleteProject"}]),
                &planned,
            )),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }

    #[tokio::test]
    async fn a_project_not_being_deleted_is_not_force_deleted() {
        let cluster = cluster(namespace("shop", &json!({})));
        let app = app(&cluster);
        let (status, problem) =
            plan_and_apply(&app, "shop", json!([{"op": "forceDeleteProject"}])).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }
}
