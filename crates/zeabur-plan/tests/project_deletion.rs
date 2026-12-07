//! Deleting a project: the database objects go first, then the Namespace, each pinned to the
//! object as read; the plan says what goes and what happens to each volume's data; Zeabur's own
//! and the system's namespaces are refused. A force deletion removes the finalizers only of the
//! project's objects already being deleted, and never writes the Namespace.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{Value, json};
    use zeabur_graph::Snapshot;
    use zeabur_model::{Tool, WorkloadKind, WorkloadRef};
    use zeabur_plan::{
        BackupDeletion, BackupFate, BackupKind, BackupStore, Change, DeletionInput, HeldBy,
        ObjectName, Plan, PlanError, PlanRequest, ProjectBackup, ProjectDeletion, ProjectObject,
        ResourceRef, VolumeDeletion, Warning, Write, plan,
    };

    fn namespace(name: &str, labels: &Value) -> Value {
        json!({"apiVersion": "v1", "kind": "Namespace",
            "metadata": {"name": name, "resourceVersion": "7", "uid": "ns-uid", "labels": labels},
            "status": {"phase": "Active"}})
    }

    fn shop() -> Value {
        namespace("shop", &json!({"zeabur.com/project": "true"}))
    }

    fn cnpg() -> ResourceRef {
        ResourceRef {
            group: "postgresql.cnpg.io".to_owned(),
            version: "v1".to_owned(),
            resource: "clusters".to_owned(),
        }
    }

    fn database(name: &str) -> ProjectObject {
        ProjectObject {
            resource: cnpg(),
            object: json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": name, "uid": format!("{name}-uid"), "resourceVersion": "40",
                    "finalizers": ["cnpg.io/cleanup"]}}),
        }
    }

    fn snapshot() -> Snapshot {
        fn from<T: serde::de::DeserializeOwned>(v: Value) -> T {
            serde_json::from_value(v).unwrap()
        }
        Snapshot {
            namespace: "shop".to_owned(),
            deployments: vec![from(
                json!({"metadata": {"name": "web", "namespace": "shop"},
                "spec": {"selector": {}, "template": {"spec": {"containers": []}}}}),
            )],
            stateful_sets: vec![from(
                json!({"metadata": {"name": "db-1", "namespace": "shop",
                "ownerReferences": [{"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                    "name": "db", "uid": "db-uid", "controller": true}]},
                "spec": {"selector": {}, "serviceName": "db",
                    "template": {"spec": {"containers": []}}}}),
            )],
            persistent_volume_claims: vec![
                from(json!({"metadata": {"name": "uploads"},
                    "spec": {"volumeName": "pv-uploads", "storageClassName": "local-path"}})),
                from(json!({"metadata": {"name": "cache"},
                    "spec": {"volumeName": "pv-cache", "storageClassName": "local-path"}})),
                from(json!({"metadata": {"name": "pending"}, "spec": {}})),
            ],
            ..Snapshot::default()
        }
    }

    fn deletion() -> DeletionInput {
        DeletionInput {
            zeabur_namespaces: vec!["zeabur".to_owned(), "zeabur-terminals".to_owned()],
            databases: vec![database("db")],
            class_reclaim: BTreeMap::from([("local-path".to_owned(), "Delete".to_owned())]),
            default_class: Some("local-path".to_owned()),
            tools_namespace: "zeabur-terminals".to_owned(),
            tools_pods: vec!["zeabur-tools-alice-1".to_owned()],
            ..DeletionInput::default()
        }
    }

    fn planned(
        namespace: &Value,
        snapshot: &Snapshot,
        deletion: &DeletionInput,
    ) -> Result<Plan, PlanError> {
        let reclaim = BTreeMap::from([("pv-cache".to_owned(), "Retain".to_owned())]);
        plan(
            zeabur_plan::Input {
                reads: zeabur_plan::Reads {
                    namespace: Some(namespace),
                    deletion: Some(deletion),
                    reclaim_policies: &reclaim,
                    ..zeabur_plan::Reads::default()
                },
                ..zeabur_plan::Input::new(snapshot, "2026-10-26T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![Change::DeleteProject],
            },
        )
    }

    #[test]
    fn the_databases_go_in_the_foreground_before_the_namespace_each_pinned_to_the_object_read() {
        let plan = planned(&shop(), &snapshot(), &deletion()).unwrap();
        let writes: Vec<(&str, &str, &Write)> = plan
            .objects
            .iter()
            .map(|o| (o.target.kind.as_str(), o.target.name.as_str(), &o.write))
            .collect();
        assert_eq!(
            writes,
            [
                (
                    "Cluster",
                    "db",
                    &Write::Delete {
                        uid: Some("db-uid".to_owned()),
                        resource_version: Some("40".to_owned()),
                        foreground: true,
                    }
                ),
                (
                    "Namespace",
                    "shop",
                    &Write::Delete {
                        uid: Some("ns-uid".to_owned()),
                        resource_version: Some("7".to_owned()),
                        foreground: false,
                    }
                ),
            ]
        );
        assert!(plan.objects[0].target.namespaced());
        assert!(!plan.objects[1].target.namespaced());
    }

    #[test]
    fn the_plan_says_what_goes_and_what_each_volume_does_with_its_data() {
        let plan = planned(&shop(), &snapshot(), &deletion()).unwrap();
        let Some(Warning::DeletesProject(gone)) = plan
            .warnings
            .iter()
            .find(|w| matches!(w, Warning::DeletesProject(_)))
        else {
            panic!("no deletesProject in {:?}", plan.warnings);
        };
        // The database's StatefulSet is the database's, not a service of its own.
        assert_eq!(
            gone.services,
            [WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: "web".to_owned()
            }]
        );
        assert_eq!(gone.databases[0].name, "db");
        let volume = |claim: &str| gone.volumes.iter().find(|v| v.claim == claim).unwrap();
        // The volume's own policy wins over its class's; an unbound claim takes the default
        // class's.
        assert_eq!(volume("cache").reclaim_policy.as_deref(), Some("Retain"));
        assert_eq!(volume("uploads").reclaim_policy.as_deref(), Some("Delete"));
        assert_eq!(
            volume("pending"),
            &VolumeDeletion {
                claim: "pending".to_owned(),
                volume: None,
                storage_class: Some("local-path".to_owned()),
                reclaim_policy: Some("Delete".to_owned()),
            }
        );
        assert_eq!(gone.tools_pods, ["zeabur-tools-alice-1"]);
    }

    #[test]
    fn a_volume_whose_policy_cannot_be_read_says_so() {
        let unread = DeletionInput {
            class_reclaim: BTreeMap::new(),
            ..deletion()
        };
        let plan = planned(&shop(), &snapshot(), &unread).unwrap();
        let Some(Warning::DeletesProject(gone)) = plan.warnings.first() else {
            panic!("{:?}", plan.warnings);
        };
        let uploads = gone.volumes.iter().find(|v| v.claim == "uploads").unwrap();
        assert_eq!(uploads.reclaim_policy, None);
    }

    fn gone(plan: &Plan) -> &ProjectDeletion {
        plan.warnings
            .iter()
            .find_map(|w| {
                if let Warning::DeletesProject(gone) = w {
                    Some(gone)
                } else {
                    None
                }
            })
            .unwrap()
    }

    /// `snapshot()` with the object storage `files`: its S3 gateway is the Service `files-s3`,
    /// which the `Seaweed` controls.
    fn with_object_storage() -> Snapshot {
        Snapshot {
            services: vec![
                serde_json::from_value(json!({"metadata": {"name": "files-s3", "namespace": "shop",
                    "ownerReferences": [{"apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Seaweed",
                        "name": "files", "uid": "files-uid", "controller": true}]},
                    "spec": {"clusterIP": "10.43.0.12", "clusterIPs": ["10.43.0.12"]}}))
                .unwrap(),
            ],
            ..snapshot()
        }
    }

    fn backed_up(backups: &[(BackupKind, &str, BackupStore)]) -> DeletionInput {
        DeletionInput {
            backups: backups
                .iter()
                .map(|(kind, name, store)| ProjectBackup {
                    kind: *kind,
                    name: (*name).to_owned(),
                    store: store.clone(),
                })
                .collect(),
            ..deletion()
        }
    }

    fn at(endpoint: &str) -> BackupStore {
        BackupStore::Endpoint(endpoint.to_owned())
    }

    fn fates(plan: &Plan) -> Vec<(&str, BackupFate, Option<&str>)> {
        gone(plan)
            .backups
            .iter()
            .map(|b| (b.name.as_str(), b.fate, b.kept_in.as_deref()))
            .collect()
    }

    #[test]
    fn backups_kept_in_the_projects_object_storage_go_with_it() {
        let input = backed_up(&[
            (
                BackupKind::Database,
                "db",
                at("http://files-s3.shop.svc:8333"),
            ),
            (BackupKind::Database, "short", at("http://files-s3:8333")),
            (
                BackupKind::Database,
                "fqdn",
                at("http://files-s3.shop.svc.cluster.local:8333/"),
            ),
            (BackupKind::Volume, "by-ip", at("http://10.43.0.12:8333")),
            (BackupKind::Volume, "unread", at("http://other-s3.shop.svc")),
        ]);
        let plan = planned(&shop(), &with_object_storage(), &input).unwrap();
        let goes = BackupFate::Goes;
        assert_eq!(
            fates(&plan),
            [
                ("db", goes, Some("files")),
                ("short", goes, Some("files")),
                ("fqdn", goes, Some("files")),
                ("by-ip", goes, Some("files")),
                ("unread", goes, Some("other-s3")),
            ]
        );
        assert_eq!(
            gone(&plan).backups[0],
            BackupDeletion {
                kind: BackupKind::Database,
                name: "db".to_owned(),
                fate: goes,
                kept_in: Some("files".to_owned()),
            }
        );
    }

    #[test]
    fn backups_kept_outside_the_project_stay() {
        let input = backed_up(&[
            (BackupKind::Database, "aws", BackupStore::Aws),
            (BackupKind::Database, "hosted", at("https://s3.example.com")),
            (
                BackupKind::Volume,
                "other",
                at("http://files-s3.other.svc:8333"),
            ),
            (
                BackupKind::Volume,
                "short-other",
                at("http://files-s3.other:8333"),
            ),
            (BackupKind::Volume, "unknown-short", at("http://minio:9000")),
        ]);
        let plan = planned(&shop(), &with_object_storage(), &input).unwrap();
        assert!(
            fates(&plan)
                .iter()
                .all(|(_, fate, kept)| *fate == BackupFate::Stays && kept.is_none()),
            "{:?}",
            fates(&plan)
        );
    }

    #[test]
    fn backups_whose_store_was_not_read_are_told_as_unknown() {
        let input = backed_up(&[
            (BackupKind::Database, "pg", BackupStore::Unknown),
            (BackupKind::Project, "shop", BackupStore::Unknown),
        ]);
        let plan = planned(&shop(), &with_object_storage(), &input).unwrap();
        assert_eq!(
            fates(&plan),
            [
                ("pg", BackupFate::Unknown, None),
                ("shop", BackupFate::Unknown, None),
            ]
        );
    }

    #[test]
    fn a_short_endpoint_is_unknown_when_the_services_were_not_read() {
        let input = DeletionInput {
            services_unread: true,
            ..backed_up(&[
                (BackupKind::Database, "short", at("http://files-s3:8333")),
                (BackupKind::Volume, "by-ip", at("http://10.43.0.12:8333")),
                (
                    BackupKind::Volume,
                    "svc",
                    at("http://files-s3.shop.svc:8333"),
                ),
                (BackupKind::Database, "hosted", at("https://s3.example.com")),
            ])
        };
        let plan = planned(&shop(), &snapshot(), &input).unwrap();
        assert_eq!(
            fates(&plan),
            [
                ("short", BackupFate::Unknown, None),
                ("by-ip", BackupFate::Unknown, None),
                ("svc", BackupFate::Goes, Some("files-s3")),
                ("hosted", BackupFate::Stays, None),
            ]
        );
    }

    #[test]
    fn a_project_without_backups_tells_none() {
        let plan = planned(&shop(), &with_object_storage(), &deletion()).unwrap();
        assert_eq!(gone(&plan).backups, []);
    }

    #[test]
    fn objects_a_tool_manages_are_named_as_coming_back() {
        let mut snapshot = snapshot();
        snapshot.deployments = vec![
            serde_json::from_value(json!({"metadata": {"name": "web", "namespace": "shop",
                "labels": {"app.kubernetes.io/managed-by": "Helm"},
                "annotations": {"meta.helm.sh/release-name": "web"}},
                "spec": {"selector": {}, "template": {"spec": {"containers": []}}}}))
            .unwrap(),
        ];
        let plan = planned(&shop(), &snapshot, &deletion()).unwrap();
        assert!(
            plan.warnings.contains(&Warning::Recreated {
                tool: Tool::Helm,
                objects: vec![ObjectName {
                    kind: "Deployment".to_owned(),
                    name: "web".to_owned()
                }],
            }),
            "{:?}",
            plan.warnings
        );
        let unmanaged = planned(&shop(), &self::snapshot(), &deletion()).unwrap();
        assert!(
            !unmanaged
                .warnings
                .iter()
                .any(|w| matches!(w, Warning::Recreated { .. }))
        );
    }

    #[test]
    fn namespaces_that_are_not_the_persons_project_are_refused() {
        let terminating = {
            let mut ns = shop();
            ns["metadata"]["deletionTimestamp"] = json!("2026-10-26T00:00:00Z");
            ns
        };
        let cases = [
            (
                "kube-system",
                namespace("kube-system", &json!({"zeabur.com/project": "true"})),
                "system_namespace",
            ),
            (
                "Zeabur's own",
                namespace("zeabur", &json!({"zeabur.com/project": "true"})),
                "zeabur_namespace",
            ),
            (
                "the terminals'",
                namespace("zeabur-terminals", &json!({"zeabur.com/project": "true"})),
                "zeabur_namespace",
            ),
            (
                "node shells'",
                namespace("zeabur-node-shell", &json!({"zeabur.com/project": "true"})),
                "zeabur_namespace",
            ),
            (
                "a component's",
                namespace(
                    "traefik",
                    &json!({"zeabur.com/project": "true", "zeabur.com/platform": "true"}),
                ),
                "component_namespace",
            ),
            (
                "not a project",
                namespace("shop", &json!({})),
                "not_adopted",
            ),
            ("already going", terminating, "already_deleting"),
        ];
        for (case, ns, code) in cases {
            let error = planned(&ns, &snapshot(), &deletion()).unwrap_err();
            assert_eq!(error.code, code, "{case}");
        }
    }

    #[test]
    fn deleting_a_project_is_planned_on_its_own() {
        let snapshot = snapshot();
        let input = deletion();
        let ns = shop();
        let error = plan(
            zeabur_plan::Input {
                reads: zeabur_plan::Reads {
                    namespace: Some(&ns),
                    deletion: Some(&input),
                    ..zeabur_plan::Reads::default()
                },
                ..zeabur_plan::Input::new(&snapshot, "2026-10-26T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![
                    Change::DeleteProject,
                    Change::Restart {
                        workload: WorkloadRef {
                            kind: WorkloadKind::Deployment,
                            name: "web".to_owned(),
                        },
                    },
                ],
            },
        )
        .unwrap_err();
        assert_eq!(error.code, "delete_project_alone");
    }

    fn terminating() -> Value {
        let mut ns = shop();
        ns["metadata"]["deletionTimestamp"] = json!("2026-10-26T00:00:00Z");
        ns
    }

    fn held(name: &str, namespace: &str, deleted: bool, finalizers: &[&str]) -> ProjectObject {
        let mut object = json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": name, "namespace": namespace, "uid": format!("{name}-uid"),
                "resourceVersion": "40", "generation": 2, "finalizers": finalizers}});
        if deleted {
            object["metadata"]["deletionTimestamp"] = json!("2026-10-26T00:00:00Z");
        }
        ProjectObject {
            resource: cnpg(),
            object,
        }
    }

    fn forced(namespace: &Value, held: Vec<ProjectObject>) -> Result<Plan, PlanError> {
        let input = DeletionInput {
            zeabur_namespaces: vec!["zeabur".to_owned()],
            held,
            ..DeletionInput::default()
        };
        plan(
            zeabur_plan::Input {
                reads: zeabur_plan::Reads {
                    namespace: Some(namespace),
                    deletion: Some(&input),
                    ..zeabur_plan::Reads::default()
                },
                ..zeabur_plan::Input::new(&Snapshot::default(), "2026-10-26T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![Change::ForceDeleteProject],
            },
        )
    }

    #[test]
    fn a_force_deletion_empties_the_finalizers_only_of_objects_being_deleted_in_the_project() {
        let plan = forced(
            &terminating(),
            vec![
                held("db", "shop", true, &["cnpg.io/cleanup"]),
                held("not-deleted", "shop", false, &["cnpg.io/cleanup"]),
                held("elsewhere", "other", true, &["cnpg.io/cleanup"]),
                held("released", "shop", true, &[]),
            ],
        )
        .unwrap();
        let writes: Vec<(&str, &Write)> = plan
            .objects
            .iter()
            .map(|o| (o.target.name.as_str(), &o.write))
            .collect();
        assert_eq!(
            writes,
            [(
                "db",
                &Write::Patch {
                    operations: vec![
                        json!({"op": "test", "path": "/metadata/generation", "value": 2}),
                        json!({"op": "test", "path": "/metadata/finalizers",
                            "value": ["cnpg.io/cleanup"]}),
                        json!({"op": "replace", "path": "/metadata/finalizers", "value": []}),
                    ]
                }
            )]
        );
        assert_eq!(
            plan.warnings,
            [Warning::RemovesFinalizers {
                objects: vec![HeldBy {
                    kind: "Cluster".to_owned(),
                    name: "db".to_owned(),
                    finalizers: vec!["cnpg.io/cleanup".to_owned()],
                    kubernetes: false,
                    third_party: true,
                }]
            }]
        );
    }

    #[test]
    fn a_kubernetes_finalizer_is_flagged_apart_from_a_third_party_one() {
        let plan = forced(
            &terminating(),
            vec![
                held("data", "shop", true, &["kubernetes.io/pvc-protection"]),
                held("db", "shop", true, &["cnpg.io/cleanup"]),
                held(
                    "both",
                    "shop",
                    true,
                    &["kubernetes.io/pv-protection", "cnpg.io/cleanup"],
                ),
            ],
        )
        .unwrap();
        let [Warning::RemovesFinalizers { objects }] = plan.warnings.as_slice() else {
            panic!("one RemovesFinalizers warning");
        };
        let flags: Vec<(&str, bool, bool)> = objects
            .iter()
            .map(|o| (o.name.as_str(), o.kubernetes, o.third_party))
            .collect();
        assert_eq!(
            flags,
            [
                ("data", true, false),
                ("db", false, true),
                ("both", true, true)
            ]
        );
    }

    /// A `Backup` named `nightly` in each of two API groups, held by `finalizers[i]`.
    fn backups(finalizers: [&[&str]; 2]) -> Vec<ProjectObject> {
        let mut out = Vec::new();
        for (group, finalizers) in [
            ("postgresql.cnpg.io", finalizers[0]),
            ("velero.io", finalizers[1]),
        ] {
            out.push(ProjectObject {
                resource: ResourceRef {
                    group: group.to_owned(),
                    version: "v1".to_owned(),
                    resource: "backups".to_owned(),
                },
                object: json!({"apiVersion": format!("{group}/v1"), "kind": "Backup",
                    "metadata": {"name": "nightly", "namespace": "shop", "uid": format!("{group}-uid"),
                        "resourceVersion": "40", "generation": 2, "finalizers": finalizers,
                        "deletionTimestamp": "2026-10-26T00:00:00Z"}}),
            });
        }
        out
    }

    #[test]
    fn each_of_two_objects_of_one_kind_and_name_tests_its_own_finalizers() {
        let reviewed = forced(&terminating(), backups([&["a", "b"], &["a"]])).unwrap();
        let tested: Vec<Value> = reviewed
            .objects
            .iter()
            .filter_map(|o| match &o.write {
                Write::Patch { operations } => operations
                    .iter()
                    .find(|op| op["op"] == "test" && op["path"] == "/metadata/finalizers")
                    .map(|op| op["value"].clone()),
                Write::Create { .. }
                | Write::MergePatch { .. }
                | Write::Apply { .. }
                | Write::Delete { .. }
                | Write::EphemeralContainers { .. } => None,
            })
            .collect();
        assert_eq!(
            tested,
            vec![json!(["a", "b"]), json!(["a"])],
            "{reviewed:?}"
        );
    }

    #[test]
    fn a_force_deletion_is_refused_where_a_deletion_is_and_where_nothing_is_held() {
        let mut zeabur = namespace("zeabur", &json!({"zeabur.com/project": "true"}));
        zeabur["metadata"]["deletionTimestamp"] = json!("2026-10-26T00:00:00Z");
        let cases = [
            (
                "not being deleted",
                shop(),
                vec![held("db", "shop", true, &["cnpg.io/cleanup"])],
                "not_deleting",
            ),
            (
                "Zeabur's own",
                zeabur,
                vec![held("db", "zeabur", true, &["cnpg.io/cleanup"])],
                "zeabur_namespace",
            ),
            (
                "nothing held",
                terminating(),
                vec![held("db", "shop", false, &["cnpg.io/cleanup"])],
                "nothing_held",
            ),
        ];
        for (case, ns, objects, code) in cases {
            let error = forced(&ns, objects).unwrap_err();
            assert_eq!(error.code, code, "{case}");
        }
    }
}
