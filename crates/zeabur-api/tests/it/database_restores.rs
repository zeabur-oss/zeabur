//! Restoring a database into a new one: the draft of each engine, planned into the writes shown
//! here, or refused.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::batch::v1::Job;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};
    use zeabur_plan::FILLED_AT_APPLY;

    use crate::common::{app, send};

    const PG_KINDS: [(&str, &str, &str, &str); 4] = [
        ("postgresql.cnpg.io", "v1", "clusters", "Cluster"),
        (
            "postgresql.cnpg.io",
            "v1",
            "scheduledbackups",
            "ScheduledBackup",
        ),
        ("postgresql.cnpg.io", "v1", "backups", "Backup"),
        ("barmancloud.cnpg.io", "v1", "objectstores", "ObjectStore"),
    ];
    const MONGO_KINDS: [(&str, &str, &str, &str); 3] = [
        (
            "psmdb.percona.com",
            "v1",
            "perconaservermongodbs",
            "PerconaServerMongoDB",
        ),
        (
            "psmdb.percona.com",
            "v1",
            "perconaservermongodbbackups",
            "PerconaServerMongoDBBackup",
        ),
        (
            "psmdb.percona.com",
            "v1",
            "perconaservermongodbrestores",
            "PerconaServerMongoDBRestore",
        ),
    ];
    const MYSQL_KINDS: [(&str, &str, &str, &str); 3] = [
        (
            "moco.cybozu.com",
            "v1beta2",
            "mysqlclusters",
            "MySQLCluster",
        ),
        (
            "moco.cybozu.com",
            "v1beta2",
            "backuppolicies",
            "BackupPolicy",
        ),
        ("batch", "v1", "jobs", "Job"),
    ];
    const MARIA_KINDS: [(&str, &str, &str, &str); 4] = [
        ("k8s.mariadb.com", "v1alpha1", "mariadbs", "MariaDB"),
        ("k8s.mariadb.com", "v1alpha1", "backups", "Backup"),
        ("k8s.mariadb.com", "v1alpha1", "sqljobs", "SqlJob"),
        ("batch", "v1", "jobs", "Job"),
    ];

    /// A cluster that serves `kinds` and holds `objects`, with the values of the Secrets `secrets`.
    fn cluster(
        kinds: &[(&str, &str, &str, &str)],
        objects: Value,
        secrets: &[(&str, &[(&str, &str)])],
    ) -> MemoryCluster {
        let dynamic: Vec<DynamicObject> = serde_json::from_value(objects).unwrap();
        let core = [
            ("", "v1", "secrets", "Secret"),
            ("", "v1", "serviceaccounts", "ServiceAccount"),
        ];
        MemoryCluster::new(State {
            served: kinds
                .iter()
                .chain(&core)
                .map(|(group, version, resource, kind)| {
                    ServedResource::readable(group, version, resource, kind, true)
                })
                .collect(),
            dynamic,
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    ..NamespaceObjects::default()
                },
            )]),
            secret_values: secrets
                .iter()
                .map(|(secret, values)| {
                    let values = values
                        .iter()
                        .map(|(key, value)| ((*key).to_owned(), value.as_bytes().to_vec()))
                        .collect();
                    (format!("shop/{secret}"), values)
                })
                .collect(),
            ..State::default()
        })
    }

    pub(crate) async fn draft(
        cluster: &MemoryCluster,
        database: &str,
        from: Value,
        name: &str,
    ) -> (StatusCode, Value) {
        send(
            &app(cluster),
            "POST",
            &format!("/api/v1/projects/shop/databases/{database}/restore/plan"),
            Some(&json!({"from": from, "name": name})),
        )
        .await
    }

    /// Apply the draft and check the copy. Return the reviewed bodies with secrets still masked.
    async fn created(cluster: &MemoryCluster, database: &str, from: Value) -> Vec<Value> {
        let (status, draft) = draft(cluster, database, from, "copy").await;
        assert_eq!(status, StatusCode::OK, "{draft}");
        let original = cluster.inspect(|s| s.dynamic.clone()).unwrap();
        let plan =
            crate::support::planned_and_applied(&app(cluster), "shop", draft["changes"].clone())
                .await;
        assert!(!format!("{draft}{plan}").contains("p4ss"));
        let bodies: Vec<Value> = plan["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                assert_eq!(o["write"]["type"], "create", "{o}");
                o["write"]["body"].clone()
            })
            .collect();
        for body in &bodies {
            assert_eq!(
                body["metadata"]["labels"]["zeabur.com/database"], "copy",
                "{body}"
            );
        }
        cluster
            .inspect(|s| {
                for source in &original {
                    assert!(s.dynamic.contains(source));
                }
                for body in &bodies {
                    let name = body["metadata"]["name"].as_str().unwrap();
                    if body["kind"] == "Secret" {
                        let data = &s.secret_values[&format!("shop/{name}")];
                        for key in body["stringData"].as_object().unwrap().keys() {
                            assert_ne!(data[key].as_slice(), b"");
                            assert_ne!(data[key], FILLED_AT_APPLY.as_bytes());
                        }
                    } else if let Some(spec) = body.get("spec") {
                        let saved = s
                            .dynamic
                            .iter()
                            .find(|o| {
                                o.metadata.name.as_deref() == Some(name)
                                    && o.types.as_ref().is_some_and(|t| t.kind == body["kind"])
                            })
                            .unwrap();
                        assert_eq!(&saved.data["spec"], spec);
                    }
                }
            })
            .unwrap();
        bodies
    }

    fn of_kind<'a>(bodies: &'a [Value], kind: &str) -> &'a Value {
        bodies
            .iter()
            .find(|b| b["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind} in {bodies:?}"))
    }

    fn secret_named<'a>(bodies: &'a [Value], name: &str) -> &'a Value {
        bodies
            .iter()
            .find(|b| b["kind"] == "Secret" && b["metadata"]["name"] == name)
            .unwrap_or_else(|| panic!("no Secret {name} in {bodies:?}"))
    }

    pub(crate) fn backup(name: &str) -> Value {
        json!({"type": "backup", "name": name})
    }

    /// `pg` archives as `pg-2025`; `enabled` says whether its backups are on.
    pub(crate) fn postgresql(enabled: bool) -> MemoryCluster {
        postgresql_promoted_at(enabled, "2026-10-18T23:00:00.000000Z")
    }

    /// [`postgresql`] whose primary became the primary at `promoted`.
    fn postgresql_promoted_at(enabled: bool, promoted: &str) -> MemoryCluster {
        let plugin = "barman-cloud.cloudnative-pg.io";
        cluster(
            &PG_KINDS,
            json!([
                {"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                 "metadata": {"name": "pg", "namespace": "shop"},
                 "spec": {"instances": 2, "storage": {"size": "10Gi"},
                          "bootstrap": {"initdb": {"database": "shop", "owner": "seller"}},
                          "plugins": [{"name": "other"},
                                      {"name": plugin, "enabled": enabled, "isWALArchiver": true,
                                       "parameters": {"barmanObjectName": "pg-backups",
                                                      "serverName": "pg-2025"}}]},
                 "status": {"currentPrimaryTimestamp": promoted,
                            "conditions": [{"type": "ContinuousArchiving", "status": "True",
                     "message": "", "reason": "Reason", "lastTransitionTime": "2026-10-19T00:00:00Z"}]}},
                {"apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
                 "metadata": {"name": "pg-backups", "namespace": "shop",
                              "labels": {"zeabur.com/database": "pg"}},
                 "spec": {"configuration": {"destinationPath": "s3://backups/pg"}},
                 "status": {"serverRecoveryWindow": {"pg-2025": {
                     "firstRecoverabilityPoint": "2026-10-20T03:05:00Z",
                     "lastSuccessfulBackupTime": "2026-10-22T03:05:00Z"}}}},
                {"apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                 "metadata": {"name": "pg-1", "namespace": "shop"},
                 "spec": {"cluster": {"name": "pg"}, "method": "plugin",
                          "pluginConfiguration": {"name": plugin,
                              "parameters": {"destinationPath": "s3://backups/pg"}}},
                 "status": {"phase": "completed", "backupId": "20261020T030000",
                            "startedAt": "2026-10-20T03:00:00Z", "stoppedAt": "2026-10-20T03:05:00Z"}},
                {"apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                 "metadata": {"name": "pg-2", "namespace": "shop"},
                 "spec": {"cluster": {"name": "pg"}, "method": "plugin",
                          "pluginConfiguration": {"name": plugin}},
                 "status": {"phase": "failed", "startedAt": "2026-10-21T03:00:00Z"}}
            ]),
            &[],
        )
    }

    #[tokio::test]
    async fn postgresql_recovers_from_the_archive_of_the_original_without_its_backups() {
        let bodies = created(&postgresql(true), "postgresql/pg", backup("pg-1")).await;
        let copy = of_kind(&bodies, "Cluster");
        assert_eq!(
            copy["metadata"]["annotations"],
            json!({"zeabur.com/restored-from": "pg", "zeabur.com/restored-backup": "pg-1",
                   "zeabur.com/restored-time": "2026-10-20T03:00:00Z"})
        );
        assert_eq!(copy["spec"]["instances"], 2);
        assert!(copy["spec"].get("plugins").is_none(), "{copy}");
        assert_eq!(
            copy["spec"]["bootstrap"],
            json!({"recovery": {"source": "pg", "database": "shop", "owner": "seller",
                "recoveryTarget": {"backupID": "20261020T030000", "targetImmediate": true}}})
        );
        assert_eq!(
            copy["spec"]["externalClusters"],
            json!([{"name": "pg", "plugin": {"name": "barman-cloud.cloudnative-pg.io",
                "parameters": {"barmanObjectName": "pg-backups", "serverName": "pg-2025"}}}])
        );
        assert!(bodies.iter().all(|b| b["kind"] == "Cluster"));
    }

    #[tokio::test]
    async fn postgresql_recovers_to_a_second_inside_the_window_only() {
        let cluster = postgresql(true);
        let at = |time: &str| json!({"type": "time", "at": time});
        let bodies = created(&cluster, "postgresql/pg", at("2026-10-21T07:30:05.123Z")).await;
        let copy = of_kind(&bodies, "Cluster");
        assert_eq!(
            copy["spec"]["bootstrap"]["recovery"]["recoveryTarget"],
            json!({"targetTime": "2026-10-21T07:30:05Z"})
        );
        assert_eq!(
            copy["metadata"]["annotations"]["zeabur.com/restored-time"],
            "2026-10-21T07:30:05Z"
        );
        for outside in ["2026-10-20T03:04:59Z", "2126-01-01T00:00:00Z"] {
            let (status, body) = draft(&cluster, "postgresql/pg", at(outside), "another").await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{outside}: {body}"
            );
        }
    }

    #[tokio::test]
    async fn postgresql_stops_one_archive_timeout_before_a_change_of_primary() {
        let cluster = postgresql_promoted_at(true, "2026-10-21T10:00:00Z");
        let at = |time: &str| json!({"type": "time", "at": time});
        created(&cluster, "postgresql/pg", at("2026-10-21T09:55:00Z")).await;
        for time in [
            "2026-10-21T09:55:01Z",
            "2026-10-21T10:00:00Z",
            "2026-10-21T10:30:00Z",
        ] {
            let (status, problem) = draft(&cluster, "postgresql/pg", at(time), "another").await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
            assert!(
                problem["detail"].as_str().unwrap().contains("new backup"),
                "{problem}"
            );
        }
    }

    #[tokio::test]
    async fn project_coverage_and_the_database_agree_when_a_schedule_stops() {
        let cluster = postgresql(true);
        cluster.update(|s| {
            for (name, cron, at) in [
                ("daily", "0 0 3 * * *", "2026-10-23T03:00:00Z"),
                ("weekly", "0 0 3 * * 0", "2026-10-25T03:00:00Z"),
            ] {
                for object in [
                    json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
                        "metadata": {"name": name, "namespace": "shop", "uid": name},
                        "spec": {"cluster": {"name": "pg"}, "schedule": cron}}),
                    json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                        "metadata": {"name": format!("{name}-run"), "namespace": "shop",
                            "ownerReferences": [{"apiVersion": "postgresql.cnpg.io/v1",
                                "kind": "ScheduledBackup", "name": name, "uid": name}]},
                        "spec": {"cluster": {"name": "pg"}},
                        "status": {"phase": "completed", "startedAt": at}}),
                ] {
                    s.dynamic.push(serde_json::from_value(object).unwrap());
                }
            }
        });
        let app = crate::support::TestApi::new(&cluster)
            .with_clock(|| "2026-10-26T09:00:00Z".parse().unwrap())
            .router();
        let (_, project) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
        let (_, databases) = send(&app, "GET", "/api/v1/projects/shop/databases", None).await;
        let row = project["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["target"]["name"] == "pg")
            .unwrap();
        let standing = &databases["items"][0]["backups"]["standing"];
        assert_eq!(
            (&row["state"], &standing["missedSchedule"]),
            (&json!("failing"), &json!("daily"))
        );
    }

    #[tokio::test]
    async fn a_later_settings_change_does_not_reopen_the_gap_after_promotion() {
        let cluster = postgresql_promoted_at(true, "2026-10-21T10:00:00Z");
        cluster.update(|s| {
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
                    "metadata": {"name": "daily", "namespace": "shop", "managedFields": [
                        {"manager": "zeabur", "operation": "Update", "time": "2026-10-21T12:00:00Z"}
                    ]},
                    "spec": {"cluster": {"name": "pg"}, "schedule": "0 0 3 * * *"}
                }))
                .unwrap(),
            );
        });
        let time = json!({"type": "time", "at": "2026-10-21T10:30:00Z"});
        let (status, problem) = draft(&cluster, "postgresql/pg", time, "copy").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(problem["summary"]["key"], "database.archiveGap");
        created(&cluster, "postgresql/pg", backup("pg-1")).await;
    }

    /// `postgresql`, whose backup `pg-1` records that it went to `destination`, or nothing.
    fn recorded(destination: Option<&str>) -> MemoryCluster {
        let cluster = postgresql(true);
        let parameters = destination.map_or_else(|| json!({}), |to| json!({"destinationPath": to}));
        cluster.update(|s| {
            for o in &mut s.dynamic {
                if o.metadata.name.as_deref() == Some("pg-1") {
                    o.data["spec"]["pluginConfiguration"]["parameters"] = parameters.clone();
                }
            }
        });
        cluster
    }

    /// The first database of `cluster` and its backup `name`, as the list says them.
    async fn listed(cluster: &MemoryCluster, name: &str) -> (Value, Value) {
        let path = "/api/v1/projects/shop/databases";
        let (_, list) = send(&app(cluster), "GET", path, None).await;
        let database = list["items"][0].clone();
        let run = database["backups"]["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|run| run["name"] == name)
            .unwrap_or_else(|| panic!("no backup {name} in {database}"))
            .clone();
        (database, run)
    }

    #[tokio::test]
    async fn a_postgresql_backup_in_another_place_is_not_restored() {
        let cluster = recorded(Some("s3://earlier/pg"));
        let (status, body) = draft(&cluster, "postgresql/pg", backup("pg-1"), "copy").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(
            body["detail"].as_str().unwrap().contains("s3://earlier/pg"),
            "{body}"
        );
        // The times are still those of the earlier place.
        let time = json!({"type": "time", "at": "2026-10-21T07:30:05Z"});
        let (status, body) = draft(&cluster, "postgresql/pg", time, "copy").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    /// A write that changed only how long backups are kept looks like one that changed the place.
    /// The next backup reports the oldest one in the place it went to.
    #[tokio::test]
    async fn an_earlier_postgresql_backup_is_restored_once_the_next_one_shows_that_it_is_there() {
        let (before, after) = ("2026-10-21T03:05:00Z", "2026-10-22T03:05:00Z");
        for (next, oldest, newest, known) in [
            ("failed", "2026-10-20T03:05:00Z", after, false),
            ("completed", "2026-10-20T03:05:00Z", after, true),
            ("completed", after, after, false),
            // The plugin reported the backup but could not write what is in its store.
            ("completed", "2026-10-20T03:05:00Z", before, false),
        ] {
            let cluster = recorded(None);
            cluster.update(|s| {
                for o in &mut s.dynamic {
                    match o.metadata.name.as_deref() {
                        Some("pg-backups") => {
                            o.metadata.managed_fields = serde_json::from_value(json!([
                                {"manager": "zeabur", "operation": "Update",
                                 "time": "2026-10-21T12:00:00Z"}
                            ]))
                            .unwrap();
                            o.data["status"]["serverRecoveryWindow"]["pg-2025"] = json!({
                                "firstRecoverabilityPoint": oldest,
                                "lastSuccessfulBackupTime": newest
                            });
                        }
                        Some("pg-2") => {
                            o.data["status"] = json!({
                                "phase": next, "backupId": "20261022T030000",
                                "startedAt": "2026-10-22T03:00:00Z",
                                "stoppedAt": "2026-10-22T03:05:00Z"
                            });
                        }
                        _ => {}
                    }
                }
            });
            let (database, run) = listed(&cluster, "pg-1").await;
            assert_eq!(
                run["restoreFrom"].is_string(),
                known,
                "{next} {newest}: {run}"
            );
            if known {
                let at = |time: &str| json!({"type": "time", "at": time});
                let (status, problem) = draft(
                    &cluster,
                    "postgresql/pg",
                    at("2026-10-22T03:04:59Z"),
                    "copy",
                )
                .await;
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
                assert!(
                    problem["detail"].as_str().unwrap().contains(after),
                    "{problem}"
                );
                created(&cluster, "postgresql/pg", at(after)).await;
                // What was archived in another place meanwhile would be missing.
                assert_eq!(
                    database["backups"]["standing"]["archiveBreak"],
                    json!({"reason": "scheduleChanged", "at": "2026-10-21T12:00:00Z",
                           "completeFrom": "2026-10-22T03:05:00Z"}),
                    "{database}"
                );
            }
            let (status, body) = draft(&cluster, "postgresql/pg", backup("pg-1"), "another").await;
            if known {
                assert_eq!(status, StatusCode::OK, "{body}");
            } else {
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
                let detail = body["detail"].as_str().unwrap();
                assert!(detail.contains("next backup"), "{detail}");
            }
        }
    }

    /// The operator's object says nothing. Only a store that nobody has written since the backup
    /// began shows that the backup is still where the store points.
    #[tokio::test]
    async fn a_postgresql_backup_that_records_no_place_is_restored_only_from_an_unchanged_store() {
        let from = || {
            [
                backup("pg-1"),
                json!({"type": "time", "at": "2026-10-21T07:30:05Z"}),
            ]
        };
        for (store_written, known) in [
            (None, false),
            (Some("2026-10-20T12:00:00Z"), false),
            (Some("2026-10-01T00:00:00Z"), true),
        ] {
            let cluster = recorded(None);
            cluster.update(|s| {
                for o in &mut s.dynamic {
                    if o.metadata.name.as_deref() == Some("pg-backups") {
                        o.metadata.managed_fields = serde_json::from_value(json!([
                            {"manager": "zeabur", "operation": "Apply", "time": store_written},
                            {"manager": "plugin", "operation": "Update", "subresource": "status",
                             "time": "2026-10-22T03:05:00Z"}
                        ]))
                        .unwrap();
                    }
                }
            });
            let (database, run) = listed(&cluster, "pg-1").await;
            let standing = &database["backups"]["standing"];
            assert_eq!(
                run["locationUnknown"],
                if known { Value::Null } else { json!(true) },
                "{store_written:?}: {run}"
            );
            assert_eq!(run["restoreFrom"].is_string(), known, "{run}");
            assert_eq!(standing["anyTimeFrom"].is_string(), known, "{standing}");
            for from in from() {
                let (status, body) = draft(&cluster, "postgresql/pg", from, "copy").await;
                let expected = if known {
                    StatusCode::OK
                } else {
                    StatusCode::UNPROCESSABLE_ENTITY
                };
                assert_eq!(status, expected, "{store_written:?}: {body}");
            }
        }
    }

    #[tokio::test]
    async fn postgresql_with_backups_off_still_reads_the_archive_it_wrote() {
        let bodies = created(&postgresql(false), "postgresql/pg", backup("pg-1")).await;
        let copy = of_kind(&bodies, "Cluster");
        assert!(copy["spec"].get("plugins").is_none(), "{copy}");
        assert_eq!(
            copy["spec"]["externalClusters"][0]["plugin"]["parameters"]["serverName"],
            "pg-2025"
        );
    }

    #[tokio::test]
    async fn a_backup_that_did_not_finish_or_is_not_there_is_refused() {
        for name in ["pg-2", "pg-3"] {
            let (status, body) =
                draft(&postgresql(true), "postgresql/pg", backup(name), "copy").await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{name}: {body}");
        }
    }

    const USERS: &[(&str, &str)] = &[
        ("MONGODB_BACKUP_USER", "b"),
        ("MONGODB_BACKUP_PASSWORD", "p4ss"),
    ];

    fn mongodb(spec: &Value) -> MemoryCluster {
        let mut database = json!({"apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo", "namespace": "shop",
                         "finalizers": ["percona.com/delete-psmdb-pvc"]},
            "spec": {"image": "percona/percona-server-mongodb:8.0.32-14",
                     "secrets": {"users": "mongo-users", "keyFile": "mine"},
                     "replsets": [{"name": "rs0", "size": 1}],
                     "backup": {"enabled": false, "image": "pbm:1",
                                "storages": {"backups": {"type": "s3", "s3": {
                                    "bucket": "b", "prefix": "mongo", "credentialsSecret": "mongo-backups-s3",
                                    "insecureSkipTLSVerify": true,
                                    "serverSideEncryption": {"sseCustomerAlgorithm": "AES256"}}}},
                                "tasks": [{"name": "scheduled", "enabled": true, "schedule": "0 3 * * *"}]}}});
        for (key, value) in spec.as_object().unwrap() {
            database["spec"][key] = value.clone();
        }
        cluster(
            &MONGO_KINDS,
            json!([
                database,
                {"apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBBackup",
                 "metadata": {"name": "mongo-1", "namespace": "shop"},
                 "spec": {"clusterName": "mongo", "storageName": "backups"},
                 "status": {"state": "ready", "destination": "s3://b/mongo/2026",
                            "storageName": "backups", "type": "logical",
                            "s3": {"bucket": "b", "prefix": "mongo", "credentialsSecret": "mongo-backups-s3",
                                   "insecureSkipTLSVerify": true,
                                   "serverSideEncryption": {"sseCustomerAlgorithm": "AES256"}},
                            "start": "2026-10-22T03:01:00Z", "completed": "2026-10-22T03:02:00Z"}}
            ]),
            &[("mongo-users", USERS)],
        )
    }

    /// The copy runs the backup agent though the original has backups off, takes no scheduled
    /// backups, and has the original's users in a Secret of its own.
    #[tokio::test(start_paused = true)]
    async fn mongodb_restores_the_backup_into_a_copy_with_its_own_users() {
        let cluster = mongodb(&json!({}));
        let at = json!({"type": "time", "at": "2026-10-22T03:00:00Z"});
        let (status, body) = draft(&cluster, "mongodb/mongo", at, "copy").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let bodies = created(&cluster, "mongodb/mongo", backup("mongo-1")).await;
        let copy = of_kind(&bodies, "PerconaServerMongoDB");
        assert_eq!(
            copy["metadata"]["finalizers"],
            json!(["percona.com/delete-psmdb-pvc"])
        );
        let spec = &copy["spec"];
        assert_eq!(spec["backup"]["enabled"], true);
        assert_eq!(spec["backup"]["image"], "pbm:1");
        assert_eq!(spec["backup"]["tasks"], json!([]));
        assert_eq!(
            spec["secrets"],
            json!({"users": "copy-secrets", "keyFile": "mine"})
        );
        assert_eq!(
            spec["replsets"][0]["env"],
            json!([{"name": "GLIBC_TUNABLES", "value": "glibc.pthread.rseq=1"}])
        );
        assert_eq!(
            of_kind(&bodies, "PerconaServerMongoDBRestore")["spec"],
            json!({"clusterName": "copy", "backupSource": {
                "type": "logical", "destination": "s3://b/mongo/2026",
                "s3": {"bucket": "b", "prefix": "mongo", "credentialsSecret": "mongo-backups-s3",
                       "insecureSkipTLSVerify": true,
                       "serverSideEncryption": {"sseCustomerAlgorithm": "AES256"}}}})
        );
        assert_eq!(
            secret_named(&bodies, "copy-secrets")["stringData"],
            json!({"MONGODB_BACKUP_USER": FILLED_AT_APPLY, "MONGODB_BACKUP_PASSWORD": FILLED_AT_APPLY})
        );
        let password = cluster
            .inspect(|s| s.secret_values["shop/copy-secrets"]["MONGODB_BACKUP_PASSWORD"].clone())
            .unwrap();
        assert_eq!(password, b"p4ss");
    }

    /// A failed restore is made again from the same backup, beside the failed ones; while another
    /// runs or once one succeeded, nothing is.
    #[tokio::test]
    async fn a_failed_mongodb_restore_is_tried_again_under_a_free_name() {
        let source = json!({"type": "logical", "destination": "s3://b/mongo/2026",
                            "s3": {"bucket": "b", "credentialsSecret": "mongo-backups-s3"}});
        let copied = |states: &[&str], backup: &str| {
            let database = json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
                "metadata": {"name": "copy", "namespace": "shop",
                             "annotations": {"zeabur.com/restored-from": "mongo", "zeabur.com/restored-backup": backup}},
                "spec": {"replsets": [{"name": "rs0", "size": 1}]},
                "status": {"state": "ready", "replsets": {"rs0": {"ready": 1, "size": 1}}}});
            let restores = states.iter().zip(1..).map(|(state, n)| {
                let name = if n == 1 {
                    "copy-restore".to_owned()
                } else {
                    format!("copy-restore-{n}")
                };
                json!({"apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBRestore",
                       "metadata": {"name": name, "namespace": "shop",
                                    "creationTimestamp": format!("2026-10-22T03:0{n}:00Z")},
                       "spec": {"clusterName": "copy", "backupSource": source},
                       "status": {"state": state, "error": "wait for resync to start"}})
            });
            let daily = json!({"apiVersion":"psmdb.percona.com/v1","kind":"PerconaServerMongoDBBackup",
                "metadata":{"name":"daily","namespace":"shop"}, "spec":{"clusterName":"mongo"},
                "status":{"state":"ready","destination":"s3://b/mongo/2026","s3":{"bucket":"b"}}});
            let objects = [database, daily].into_iter().chain(restores).collect();
            cluster(
                &MONGO_KINDS,
                Value::Array(objects),
                &[("mongo-users", USERS)],
            )
        };
        let path = "/api/v1/projects/shop/databases/mongodb/copy/restore/again/plan";

        let missing = copied(&["error"], "gone");
        let (status, _) = send(&app(&missing), "POST", path, None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        let failed = copied(&["error", "error"], "daily");
        let (_, databases) = send(
            &app(&failed),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        let restored = &databases["items"][0]["restored"];
        assert_eq!(restored["stage"], "failed");
        assert_eq!(
            restored["failure"],
            json!({"message": "wait for resync to start"})
        );
        let (status, draft) = send(&app(&failed), "POST", path, None).await;
        assert_eq!(status, StatusCode::OK, "{draft}");
        crate::support::planned_and_applied(&app(&failed), "shop", draft["changes"].clone()).await;
        let attempts = failed
            .inspect(|s| {
                s.dynamic
                    .iter()
                    .filter(|o| {
                        o.types
                            .as_ref()
                            .is_some_and(|t| t.kind == "PerconaServerMongoDBRestore")
                    })
                    .map(|o| (o.metadata.name.clone().unwrap(), o.data["spec"].clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap();
        let spec = json!({"clusterName": "copy", "backupSource": source});
        assert_eq!(
            attempts,
            [
                ("copy-restore".to_owned(), spec.clone()),
                ("copy-restore-2".to_owned(), spec.clone()),
                ("copy-restore-3".to_owned(), spec),
            ]
        );

        for states in [
            &["error", "running"][..],
            &["ready", "error"],
            &["ready"],
            &[],
        ] {
            let (status, body) = send(&app(&copied(states, "daily")), "POST", path, None).await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{states:?}: {body}"
            );
        }
    }

    /// A catalogue database owns its workload account, so the copy has its own.
    #[tokio::test(start_paused = true)]
    async fn mongodb_runs_the_copy_with_an_account_of_its_own() {
        let restored = async |account: &str| {
            let replsets = json!([{"name": "rs0", "size": 1, "serviceAccountName": account}]);
            let cluster = mongodb(&json!({"replsets": replsets}));
            created(&cluster, "mongodb/mongo", backup("mongo-1")).await
        };
        let runner = |bodies: &[Value]| {
            of_kind(bodies, "PerconaServerMongoDB")["spec"]["replsets"][0]["serviceAccountName"]
                .clone()
        };
        let own = restored("mongo-workload").await;
        assert_eq!(runner(&own), "copy-workload");
        let account = of_kind(&own, "ServiceAccount");
        assert_eq!(account["metadata"]["name"], "copy-workload");
        assert_eq!(account["automountServiceAccountToken"], false);

        let persons = restored("mine").await;
        assert_eq!(runner(&persons), "mine");
        assert!(persons.iter().all(|b| b["kind"] != "ServiceAccount"));
    }

    /// The settings of the backups start from what the cluster has: MongoDB counts backups, which
    /// the server turns into days.
    #[tokio::test]
    async fn the_backups_as_they_are_come_with_the_database() {
        let spec = json!({"backup": {"enabled": true,
            "storages": {"backups": {"type": "s3", "s3": {"bucket": "b", "prefix": "nightly",
                "region": "auto", "endpointUrl": "https://s3.test", "credentialsSecret": "mongo-backups-s3"}}},
            "tasks": [{"name": "scheduled", "enabled": true, "schedule": "30 4 * * 1",
                       "retention": {"type": "count", "count": 2}}]}});
        let (status, found) = send(
            &app(&mongodb(&spec)),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(
            found["items"][0]["backups"]["current"],
            json!({"endpoint": "https://s3.test", "bucket": "b", "path": "nightly", "region": "auto",
                   "time": {"weekly": true, "day": 1, "minute": 270}, "keepDays": 14})
        );
    }

    /// Without the passwords the backup holds the copy could not start.
    #[tokio::test]
    async fn a_restore_without_the_right_to_read_the_passwords_is_refused() {
        let cluster = mongodb(&json!({}));
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let (status, body) = draft(&cluster, "mongodb/mongo", backup("mongo-1"), "copy").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }

    /// A spec that does not read is a problem to show, and no change starts from what is left.
    #[tokio::test]
    async fn a_database_whose_spec_does_not_read_shows_the_problem_and_is_not_changed() {
        let cluster = mongodb(&json!({"backup": {"enabled": true,
            "tasks": [{"name": "scheduled", "enabled": true, "schedule": 3}]}}));
        let (status, found) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let database = &found["items"][0];
        assert_eq!(database["errors"][0]["reason"], "Invalid", "{database}");
        assert!(database["backups"].get("current").is_none(), "{database}");
        let backups = json!({"endpoint": "https://s3.test", "bucket": "backups",
            "keys": {"type": "typed", "accessKey": "id", "secretKey": "key"},
            "time": {"weekly": false, "day": 0, "minute": 180}, "keepDays": 7});
        for (path, body) in [
            ("backups/plan", backups),
            ("shape/plan", json!({"members": 1, "storage": "10Gi"})),
            (
                "restore/plan",
                json!({"from": backup("mongo-1"), "name": "copy"}),
            ),
        ] {
            let path = format!("/api/v1/projects/shop/databases/mongodb/mongo/{path}");
            let (status, answer) = send(&app(&cluster), "POST", &path, Some(&body)).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {answer}");
        }
    }

    /// A finished backup Job whose container has `args`, as the operator writes them.
    fn job(name: &str, owner: (&str, &str), args: &[&str]) -> Value {
        json!({"apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": name, "namespace": "shop", "ownerReferences": [
                {"apiVersion": "v1", "kind": owner.0, "name": owner.1, "uid": "u", "controller": true}]},
            "spec": {"template": {"spec": {"restartPolicy": "Never",
                "containers": [{"name": "backup", "image": "example/backup:1", "args": args}]}}},
            "status": {"succeeded": 1, "startTime": "2026-10-22T03:00:00Z",
                       "completionTime": "2026-10-22T03:01:00Z"}})
    }

    fn mysql() -> MemoryCluster {
        cluster(
            &MYSQL_KINDS,
            json!([
                {"apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
                 "metadata": {"name": "mysql", "namespace": "shop", "annotations": {
                     "zeabur.com/app-database": "app", "zeabur.com/app-secret": "mysql-app", "mine": "x"}},
                 "spec": {"replicas": 3, "backupPolicyName": "mysql-backups", "offline": true,
                          "podTemplate": {"spec": {"containers": [{"name": "mysqld", "image": "m:8.4.10"}]}},
                          "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"},
                              "spec": {"storageClassName": "fast", "resources": {"requests": {"storage": "5Gi"}}}}]}},
                {"apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
                 "metadata": {"name": "mysql-backups", "namespace": "shop"},
                 "spec": {"schedule": "0 3 * * *", "jobConfig": {"serviceAccountName": "mysql-backup",
                     "bucketConfig": {"bucketName": "b", "endpointURL": "https://s3.test"},
                     "envFrom": [{"secretRef": {"name": "mysql-backups-s3"}}]}}},
                job("moco-backup-mysql-1", ("CronJob", "moco-backup-mysql"),
                    &["backup", "--threads=2", "--endpoint=https://s3.test", "--use-path-style", "b",
                      "shop", "mysql"])
            ]),
            &[("mysql-app", &[("password", "p4ss")])],
        )
    }

    #[tokio::test]
    async fn mysql_restores_from_the_bucket_with_an_app_secret_of_its_own() {
        let cluster = mysql();
        let bodies = created(&cluster, "mysql/mysql", backup("moco-backup-mysql-1")).await;
        let account = of_kind(&bodies, "ServiceAccount");
        // MOCO's Job reads the cluster with its token.
        assert!(
            account.get("automountServiceAccountToken").is_none(),
            "{account}"
        );
        let copy = of_kind(&bodies, "MySQLCluster");
        assert!(copy["spec"].get("backupPolicyName").is_none(), "{copy}");
        assert!(copy["spec"].get("offline").is_none(), "{copy}");
        let annotations = &copy["metadata"]["annotations"];
        assert_eq!(annotations["zeabur.com/app-secret"], "copy-app");
        assert_eq!(annotations["zeabur.com/app-database"], "app");
        assert!(annotations.get("mine").is_none(), "{copy}");
        let restore = &copy["spec"]["restore"];
        assert_eq!(restore["sourceName"], "mysql");
        assert_eq!(restore["sourceNamespace"], "shop");
        assert_eq!(restore["restorePoint"], "2026-10-22T03:01:00Z");
        let job = &restore["jobConfig"];
        assert_eq!(job["serviceAccountName"], account["metadata"]["name"]);
        assert_eq!(
            job["bucketConfig"],
            json!({"bucketName": "b", "endpointURL": "https://s3.test", "usePathStyle": true})
        );
        assert_eq!(
            job["envFrom"],
            json!([{"secretRef": {"name": "mysql-backups-s3"}}])
        );
        let claim = &job["workVolume"]["ephemeral"]["volumeClaimTemplate"]["spec"];
        assert_eq!(claim["storageClassName"], "fast");
        assert_eq!(claim["resources"]["requests"]["storage"], "5Gi");
        assert_eq!(
            secret_named(&bodies, "copy-app")["stringData"],
            json!({"password": FILLED_AT_APPLY})
        );
    }

    /// `mysql`, whose newest backup started at 03:00:02 and is in the bucket `b`. The one of the
    /// day before is in `earlier`.
    fn mysql_backed_up(earlier: &str) -> MemoryCluster {
        let cluster = mysql();
        cluster.update(|s| {
            for o in &mut s.dynamic {
                if o.metadata.name.as_deref() == Some("mysql") {
                    o.data["status"] = json!({"currentPrimaryIndex": 0,
                                              "backup": {"time": "2026-10-22T03:00:02Z"}});
                }
            }
            let mut before = job(
                "moco-backup-mysql-0",
                ("CronJob", "moco-backup-mysql"),
                &[
                    "backup",
                    "--threads=2",
                    "--endpoint=https://s3.test",
                    earlier,
                    "shop",
                    "mysql",
                ],
            );
            before["status"]["startTime"] = json!("2026-10-21T03:00:00Z");
            before["status"]["completionTime"] = json!("2026-10-21T03:01:00Z");
            s.dynamic.push(serde_json::from_value(before).unwrap());
        });
        cluster
    }

    fn time(at: &str) -> Value {
        json!({"type": "time", "at": at})
    }

    /// MOCO finds the backup before the time in the bucket, so the list need not have it. It does
    /// not refuse a time after the newest backup, and restores that backup without a word.
    #[tokio::test]
    async fn mysql_restores_to_a_time_before_its_listed_backups_and_not_after_the_newest() {
        let cluster = mysql_backed_up("b");
        let (found, _) = listed(&cluster, "moco-backup-mysql-1").await;
        let standing = &found["backups"]["standing"];
        assert_eq!(standing["anyTime"], true, "{standing}");
        assert_eq!(standing["anyTimeFrom"], Value::Null, "{standing}");
        assert_eq!(standing["restorableTo"], "2026-10-22T03:00:02Z");

        let bodies = created(&cluster, "mysql/mysql", time("2026-09-01T12:30:15.5Z")).await;
        let copy = of_kind(&bodies, "MySQLCluster");
        let restore = &copy["spec"]["restore"];
        assert_eq!(restore["restorePoint"], "2026-09-01T12:30:15Z");
        assert_eq!(restore["jobConfig"]["bucketConfig"]["bucketName"], "b");
        assert_eq!(
            copy["metadata"]["annotations"]["zeabur.com/restored-time"],
            "2026-09-01T12:30:15Z"
        );

        let late = time("2026-10-22T03:00:03Z");
        let (status, body) = draft(&cluster, "mysql/mysql", late, "copy").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    #[tokio::test]
    async fn mysql_restores_to_a_time_from_the_place_its_backups_went_to_then() {
        let bucket = |bodies: &[Value]| {
            of_kind(bodies, "MySQLCluster")["spec"]["restore"]["jobConfig"]["bucketConfig"]
                ["bucketName"]
                .clone()
        };
        for (at, place) in [
            ("2026-09-01T12:00:00Z", "old"),
            ("2026-10-21T03:00:00Z", "old"),
            ("2026-10-22T03:00:02Z", "b"),
        ] {
            let cluster = mysql_backed_up("old");
            let bodies = created(&cluster, "mysql/mysql", time(at)).await;
            assert_eq!(bucket(&bodies), place, "{at}");
        }

        // The Job of the old place's last backup ran until 03:01:00, and its dump is from some time
        // before that.
        for at in ["2026-10-21T03:00:30Z", "2026-10-21T12:00:00Z"] {
            let cluster = mysql_backed_up("old");
            let (status, problem) = draft(&cluster, "mysql/mysql", time(at), "copy").await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
            assert_eq!(problem["summary"]["key"], "database.archiveGap", "{at}");
        }
    }

    /// The Job's condition only counts its attempts. The log is what `moco-backup restore` of
    /// MOCO 0.39.0 writes.
    #[tokio::test]
    async fn a_failed_mysql_restore_says_why_from_the_log_of_its_job() {
        let owned = |name: &str, uid: &str, owner: Value| {
            json!({"name": name, "namespace": "shop", "uid": uid,
                   "creationTimestamp": "2026-10-26T09:00:00Z", "ownerReferences": [owner],
                   "labels": {"batch.kubernetes.io/job-name": "moco-restore-copy"}})
        };
        let job = json!({"apiVersion": "batch/v1", "kind": "Job",
            "metadata": owned("moco-restore-copy", "u-job", json!({
                "apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster", "name": "copy",
                "uid": "u-copy", "controller": true})),
            "spec": {"template": {"spec": {"containers": []}}},
            "status": {"failed": 1, "conditions": [{"type": "Failed", "status": "True",
                "reason": "BackoffLimitExceeded",
                "message": "Job has reached the specified backoff limit"}]}});
        let pod = json!({
            "metadata": owned("moco-restore-copy-x", "u-pod", json!({
                "apiVersion": "batch/v1", "kind": "Job", "name": "moco-restore-copy",
                "uid": "u-job", "controller": true})),
            "status": {"phase": "Failed"}});
        let copy = json!({"apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
            "metadata": {"name": "copy", "namespace": "shop", "uid": "u-copy",
                "creationTimestamp": "2026-10-26T08:59:00Z",
                "annotations": {"zeabur.com/restored-from": "mysql",
                                "zeabur.com/restored-time": "2026-09-01T12:00:00Z"}},
            "spec": {"replicas": 1, "podTemplate": {"spec": {"containers": []}},
                     "volumeClaimTemplates": []}});
        let failed = |log: &str| {
            let cluster = cluster(&MYSQL_KINDS, json!([copy, job]), &[]);
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                objects.jobs = vec![serde_json::from_value(job.clone()).unwrap()];
                objects.pods = vec![serde_json::from_value(pod.clone()).unwrap()];
                s.logs
                    .insert("shop/moco-restore-copy-x".to_owned(), log.to_owned());
            });
            cluster
        };
        let read = async |cluster: &MemoryCluster| {
            let path = "/api/v1/projects/shop/databases";
            let (_, list) = send(&app(cluster), "GET", path, None).await;
            let copy = list["items"][0].clone();
            assert_eq!(copy["restored"]["stage"], "failed", "{copy}");
            (
                copy["restored"]["cause"].clone(),
                copy["message"].as_str().unwrap().to_owned(),
            )
        };

        let (cause, _) = read(&failed(
            "{\"level\":\"info\",\"logger\":\"restore\",\"msg\":\"waiting for the mysqld to become ready\"}\n\
             Error: no available backup\nno available backup\n",
        ))
        .await;
        assert_eq!(cause, "noEarlierBackup");

        let refused = "failed to list object keys: AccessDenied";
        let (cause, message) = read(&failed(&format!("Error: {refused}\n{refused}\n"))).await;
        assert_eq!(cause, Value::Null);
        assert!(message.ends_with(refused), "{message}");

        // Someone who may not read logs still sees that it failed.
        let hidden = failed("Error: no available backup\n");
        hidden.update(|s| {
            s.forbidden_in_namespaces.insert("pods/log".to_owned());
        });
        let (cause, message) = read(&hidden).await;
        assert_eq!(cause, Value::Null);
        assert!(message.ends_with("backoff limit"), "{message}");
    }

    fn mariadb(account: &str) -> MemoryCluster {
        cluster(
            &MARIA_KINDS,
            json!([
                {"apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                 "metadata": {"name": "maria", "namespace": "shop"},
                 "spec": {"image": "mariadb:11.8.3", "replicas": 1, "storage": {"size": "10Gi"},
                          "suspend": true, "serviceAccountName": account,
                          "rootPasswordSecretKeyRef": {"name": "maria-root", "key": "password", "generate": true},
                          "username": "app", "database": "app",
                          "passwordSecretKeyRef": {"name": "maria-app", "key": "pw", "generate": true}}},
                {"apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup",
                 "metadata": {"name": "maria-scheduled", "namespace": "shop"},
                 "spec": {"mariaDbRef": {"name": "maria"}, "schedule": {"cron": "0 3 * * *"},
                          "storage": {"s3": {"bucket": "b", "prefix": "maria", "endpoint": "s3.test",
                              "accessKeyIdSecretKeyRef": {"name": "own", "key": "id"},
                              "tls": {"enabled": true, "caSecretKeyRef": {"name": "own", "key": "ca.crt"}}}}}},
                job("maria-scheduled-1", ("CronJob", "maria-scheduled"),
                    &["backup", "--path", "/backup", "--max-retention", "168h0m0s", "--s3",
                      "--s3-bucket", "b", "--s3-endpoint", "s3.test", "--s3-region", "us-east-1", "--s3-tls",
                      "--s3-ca-cert-path", "/etc/pki/ca.crt", "--s3-prefix", "maria"])
            ]),
            &[
                ("maria-root", &[("password", "p4ss")]),
                ("maria-app", &[("pw", "4pp")]),
            ],
        )
    }

    fn maria_copy() -> MemoryCluster {
        let cluster = mariadb("mine");
        cluster.update(|s| {
            for name in ["copy", "other"] {
                s.dynamic.push(
                    serde_json::from_value(json!({
                        "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                        "metadata": {"name": name, "namespace": "shop",
                            "creationTimestamp": "2026-12-26T12:48:42Z",
                            "annotations": {"zeabur.com/restored-from": "maria"}},
                        "spec": {"storage": {"size": "5Gi"}},
                        "status": {"conditions": [{"type":"Ready","status":"True"},
                            {"type":"BackupRestored","status":"True"}]}
                    }))
                    .unwrap(),
                );
            }
        });
        cluster
    }

    async fn maria_stages(cluster: &MemoryCluster, lists: usize) -> Value {
        let recorded = zeabur_kube::recording::Recording::new(cluster.clone());
        let (status, body) = send(
            &app(&recorded),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["errors"], json!([]));
        let calls = recorded.calls();
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.starts_with("list events.events.k8s.io "))
                .count(),
            lists,
            "{calls:?}"
        );
        if lists > 0 {
            assert!(calls.iter().any(|c| c
                == "list events.events.k8s.io shop regarding.kind=Job,reason=BackoffLimitExceeded,type=Warning"));
        }
        let mut stages = json!({});
        for db in body["items"].as_array().unwrap() {
            if let Some(copy) = db.get("restored") {
                stages[db["name"].as_str().unwrap()] = copy["stage"].clone();
            }
        }
        stages
    }

    #[tokio::test]
    async fn mariadb_lists_events_once_only_for_unconfirmed_copies() {
        assert_eq!(maria_stages(&mariadb("mine"), 0).await, json!({}));
        let cluster = maria_copy();
        let unknown = json!({"copy":"unknown","other":"unknown"});
        assert_eq!(maria_stages(&cluster, 1).await, unknown);
        // K3s reports the Job through core/v1. The Job and Restore are already gone.
        let event = json!({
            "metadata":{"namespace":"shop","name":"copy-restore.warning"},
            "eventTime":null, "reportingController":"job-controller",
            "regarding":{"kind":"Job","namespace":"shop","name":"copy-restore"},
            "reason":"BackoffLimitExceeded","type":"Warning",
            "deprecatedLastTimestamp":"2026-12-26T12:48:43Z"
        });
        let set = |value| {
            cluster.update(|s| {
                s.events.insert(
                    "shop".to_owned(),
                    vec![serde_json::from_value(value).unwrap()],
                );
            });
        };
        set(event.clone());
        assert_eq!(
            maria_stages(&cluster, 1).await,
            json!({"copy":"failed","other":"unknown"})
        );
        for (key, value) in [
            ("/deprecatedLastTimestamp", json!("2026-12-26T12:48:41Z")),
            ("/deprecatedLastTimestamp", json!("2026-12-26T12:48:42Z")),
            ("/deprecatedLastTimestamp", Value::Null),
            ("/regarding/kind", json!("Pod")),
            ("/reason", json!("DeadlineExceeded")),
            ("/type", json!("Normal")),
        ] {
            let mut ignored = event.clone();
            *ignored.pointer_mut(key).unwrap() = value;
            set(ignored);
            assert_eq!(maria_stages(&cluster, 1).await, unknown, "{key}");
        }
        set(event);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("events.events.k8s.io".to_owned());
        });
        let (_, body) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        let copy = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|db| db["name"] == "copy")
            .unwrap();
        assert_eq!(copy["restored"]["stage"], "unknown");
        assert_eq!(copy["restored"]["unread"]["code"], 403);
    }

    /// It names the bucket: the scheduled `Backup` counts as complete only when its last run
    /// worked, and the operator waits for that. The dump holds the passwords of `root` and of the
    /// app user, so the copy keeps both, each under the original's key. A catalogue database owns
    /// its workload account, so the copy has its own.
    #[tokio::test]
    async fn mariadb_starts_from_the_bucket_with_secrets_of_its_own() {
        let cluster = mariadb("maria-workload");
        let bodies = created(&cluster, "mariadb/maria", backup("maria-scheduled-1")).await;
        let copy = &of_kind(&bodies, "MariaDB")["spec"];
        assert_eq!(
            copy["bootstrapFrom"],
            json!({"s3": {"bucket": "b", "prefix": "maria", "endpoint": "s3.test", "region": "us-east-1",
                          "accessKeyIdSecretKeyRef": {"name": "own", "key": "id"},
                          "tls": {"enabled": true, "caSecretKeyRef": {"name": "own", "key": "ca.crt"}}},
                   "targetRecoveryTime": "2026-10-22T03:01:00Z"})
        );
        assert!(copy.get("suspend").is_none(), "{copy}");
        assert_eq!(
            copy["rootPasswordSecretKeyRef"],
            json!({"name": "copy-root", "key": "password", "generate": false})
        );
        assert_eq!(
            copy["passwordSecretKeyRef"],
            json!({"name": "copy-app", "key": "pw", "generate": false})
        );
        let users = of_kind(&bodies, "SqlJob");
        assert_eq!(
            users["metadata"]["labels"],
            json!({"zeabur.com/database": "copy"})
        );
        assert_eq!(users["spec"]["mariaDbRef"], json!({"name": "copy"}));
        let sql = users["spec"]["sql"].as_str().unwrap();
        let (wait, load) = sql.split_once("END WHILE;").unwrap();
        assert!(!wait.contains("FLUSH PRIVILEGES"), "{sql}");
        assert!(load.contains("FLUSH PRIVILEGES;"), "{sql}");
        assert_eq!(
            users["spec"]["passwordSecretKeyRef"],
            json!({"name": "copy-root", "key": "password"})
        );
        assert_eq!(copy["serviceAccountName"], "copy-workload");
        let account = of_kind(&bodies, "ServiceAccount");
        assert_eq!(account["metadata"]["name"], "copy-workload");
        assert_eq!(account["automountServiceAccountToken"], false);
        for (secret, key) in [("copy-root", "password"), ("copy-app", "pw")] {
            assert_eq!(
                secret_named(&bodies, secret)["stringData"],
                json!({key: FILLED_AT_APPLY})
            );
        }
    }

    #[tokio::test]
    async fn a_paused_mariadb_schedules_job_restores_with_the_live_schedules_keys() {
        let cluster = mariadb("mine");
        cluster.update(|s| {
            let old = s.dynamic.iter_mut().find(|o| o.metadata.name.as_deref() == Some("maria-scheduled")).unwrap();
            let mut current = old.clone();
            old.data["spec"]["schedule"]["suspend"] = json!(true);
            current.metadata.name = Some("maria-abcdef01".to_owned());
            current.data["spec"]["schedule"]["cron"] = json!("0 6 * * *");
            current.data["spec"]["storage"]["s3"] = json!({
                "bucket":"second", "endpoint":"other.test", "prefix":"folder", "region":"eu-west-1",
                "accessKeyIdSecretKeyRef":{"name":"maria-backups-s3","key":"AWS_ACCESS_KEY_ID"},
                "secretAccessKeySecretKeyRef":{"name":"maria-backups-s3","key":"AWS_SECRET_ACCESS_KEY"}
            });
            s.dynamic.push(current);
        });
        let name = "maria-scheduled-1";
        let (db, run) = listed(&cluster, name).await;
        let backups = &db["backups"];
        assert_eq!(backups["current"]["bucket"], "second");
        assert_eq!(backups["current"]["time"]["minute"], 360);
        assert_ne!(backups["standing"]["state"], "off");
        assert_eq!(run["location"]["destination"], "s3://b/maria");
        let bodies = created(&cluster, "mariadb/maria", backup(name)).await;
        let s3 = &of_kind(&bodies, "MariaDB")["spec"]["bootstrapFrom"]["s3"];
        assert_eq!(s3["bucket"], "b");
        assert_eq!(s3["prefix"], "maria");
        assert_eq!(s3["endpoint"], "s3.test");
        assert_eq!(s3["region"], "us-east-1");
        assert_eq!(s3["accessKeyIdSecretKeyRef"]["name"], "maria-backups-s3");
    }

    #[tokio::test]
    async fn mariadb_keeps_an_account_of_the_persons_own() {
        let bodies = created(
            &mariadb("mine"),
            "mariadb/maria",
            backup("maria-scheduled-1"),
        )
        .await;
        assert_eq!(
            of_kind(&bodies, "MariaDB")["spec"]["serviceAccountName"],
            "mine"
        );
        assert!(bodies.iter().all(|b| b["kind"] != "ServiceAccount"));
    }

    fn without_recorded_s3(object: &mut DynamicObject) {
        if let Some(status) = object.data.get_mut("status").and_then(Value::as_object_mut) {
            status.remove("s3");
        }
    }

    fn without_args(object: &mut DynamicObject) {
        if let Some(container) = object.data.pointer_mut("/spec/template/spec/containers/0") {
            container["args"] = json!([]);
        }
    }

    /// The place comes from the object of the backup itself, so after a change of the bucket the
    /// copy still reads an earlier backup where it is, with the keys the database has now.
    #[tokio::test(start_paused = true)]
    async fn a_backup_is_restored_from_the_place_it_records() {
        type Change = fn(&mut DynamicObject);
        /// The cluster, the database, its backup and where that is; then the settings changed to
        /// another place, the place taken out of the backup's object, and what the copy reads: a
        /// kind, a field of it and its value.
        type Case = (
            fn() -> MemoryCluster,
            &'static str,
            &'static str,
            Value,
            Change,
            Change,
            (&'static str, &'static str, Value),
        );
        let cases: [Case; 3] = [
            (
                || mongodb(&json!({})),
                "mongodb/mongo",
                "mongo-1",
                json!({"destination": "s3://b/mongo"}),
                |o| {
                    if let Some(s3) = o.data.pointer_mut("/spec/backup/storages/backups/s3") {
                        *s3 = json!({"bucket": "new", "region": "eu-west-1",
                                     "endpointUrl": "https://new.test", "credentialsSecret": "keys-now"});
                    }
                },
                without_recorded_s3,
                (
                    "PerconaServerMongoDBRestore",
                    "/spec/backupSource",
                    json!({"type": "logical", "destination": "s3://b/mongo/2026",
                           "s3": {"bucket": "b", "prefix": "mongo", "credentialsSecret": "keys-now",
                                  "insecureSkipTLSVerify": true,
                                  "serverSideEncryption": {"sseCustomerAlgorithm": "AES256"}}}),
                ),
            ),
            (
                mysql,
                "mysql/mysql",
                "moco-backup-mysql-1",
                json!({"destination": "s3://b/moco/shop/mysql", "endpoint": "https://s3.test"}),
                |o| {
                    if let Some(bucket) = o.data.pointer_mut("/spec/jobConfig/bucketConfig") {
                        *bucket = json!({"bucketName": "new", "endpointURL": "https://new.test"});
                    }
                },
                without_args,
                (
                    "MySQLCluster",
                    "/spec/restore/jobConfig/bucketConfig",
                    json!({"bucketName": "b", "endpointURL": "https://s3.test", "usePathStyle": true}),
                ),
            ),
            (
                || mariadb("mine"),
                "mariadb/maria",
                "maria-scheduled-1",
                json!({"destination": "s3://b/maria", "endpoint": "https://s3.test"}),
                |o| {
                    if let Some(s3) = o.data.pointer_mut("/spec/storage/s3") {
                        s3["bucket"] = json!("new");
                        s3["prefix"] = json!("new");
                        s3["endpoint"] = json!("new.test");
                        s3["region"] = json!("eu-west-1");
                        s3["tls"]["enabled"] = json!(false);
                    }
                },
                without_args,
                (
                    "MariaDB",
                    "/spec/bootstrapFrom/s3",
                    json!({"bucket": "b", "prefix": "maria", "endpoint": "s3.test", "region": "us-east-1",
                           "accessKeyIdSecretKeyRef": {"name": "own", "key": "id"},
                           "tls": {"enabled": true, "caSecretKeyRef": {"name": "own", "key": "ca.crt"}}}),
                ),
            ),
        ];
        for (cluster, database, name, place, moved, unrecorded, reads) in cases {
            let here = cluster();
            let (_, run) = listed(&here, name).await;
            assert_eq!(run["location"], place, "{run}");
            assert!(run["restoreFrom"].is_string(), "{run}");

            let elsewhere = cluster();
            elsewhere.update(|s| s.dynamic.iter_mut().for_each(moved));
            let (found, run) = listed(&elsewhere, name).await;
            assert_eq!(run["location"], place, "{run}");
            assert!(run["restoreFrom"].is_string(), "{run}");
            let standing = &found["backups"]["standing"];
            assert!(standing["restorableTo"].is_string(), "{standing}");
            let bodies = created(&elsewhere, database, backup(name)).await;
            let (kind, field, value) = reads;
            assert_eq!(of_kind(&bodies, kind).pointer(field), Some(&value));

            let unknown = cluster();
            unknown.update(|s| s.dynamic.iter_mut().for_each(unrecorded));
            let (_, run) = listed(&unknown, name).await;
            assert_eq!(run["locationUnknown"], true, "{run}");
            assert_eq!(run["restoreFrom"], Value::Null, "{run}");
            let (status, body) = draft(&unknown, database, backup(name), "copy").await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        }
    }

    /// A workload whose one container has `fields`, with the metadata `meta`.
    fn workload<K: serde::de::DeserializeOwned>(name: &str, meta: &Value, fields: &Value) -> K {
        let mut metadata = json!({"name": name, "namespace": "shop"});
        let mut container = json!({"name": "app", "image": "example/app:1"});
        for (to, from) in [(&mut metadata, meta), (&mut container, fields)] {
            to.as_object_mut()
                .unwrap()
                .extend(from.as_object().unwrap().clone());
        }
        serde_json::from_value(json!({
            "metadata": metadata,
            "spec": {"selector": {"matchLabels": {"app": name}},
                     "template": {"metadata": {"labels": {"app": name}},
                                  "spec": {"containers": [container]}}}
        }))
        .unwrap()
    }

    /// The services that use the database `pg`, from the project's document, and its errors.
    async fn readers(cluster: &MemoryCluster) -> (Vec<Value>, Value) {
        let (status, found) = send(&app(cluster), "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let databases = found["databases"]["items"].as_array().unwrap();
        let pg = databases.iter().find(|d| d["name"] == "pg").unwrap();
        let readers = pg["readers"].as_array().unwrap().iter();
        (
            readers.map(|r| r["workload"]["name"].clone()).collect(),
            found["errors"].clone(),
        )
    }

    #[tokio::test]
    async fn the_readers_of_a_database_are_all_that_use_its_secret_or_its_host() {
        let cluster = postgresql(true);
        let import = json!({"envFrom": [{"secretRef": {"name": "pg-app"}}]});
        let none = json!({});
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.deployments = vec![
                workload("imports", &none, &import),
                workload(
                    "chart",
                    &json!({"labels": {"app.kubernetes.io/managed-by": "Helm"},
                        "annotations": {"meta.helm.sh/release-name": "chart",
                                        "meta.helm.sh/release-namespace": "shop"}}),
                    &json!({"env": [{"name": "DATABASE_URL", "valueFrom":
                        {"secretKeyRef": {"name": "pg-app", "key": "uri"}}}]}),
                ),
                workload(
                    "url",
                    &none,
                    &json!({"env": [{"name": "DATABASE_URL",
                        "value": "postgresql://seller:x@pg-rw.shop.svc:5432/shop"}]}),
                ),
                workload(
                    "other",
                    &none,
                    &json!({"envFrom": [{"secretRef": {"name": "other-app"}}]}),
                ),
            ];
            // The Job that made the app user, and the database's own workload, read it too.
            let mut setup: Job = workload("pg-setup", &none, &import);
            setup.status = serde_json::from_value(json!({"conditions": [
                {"type": "Complete", "status": "True"}]}))
            .unwrap();
            objects.jobs = vec![setup];
            objects.stateful_sets = vec![workload(
                "pg-members",
                &json!({"ownerReferences": [{"apiVersion": "postgresql.cnpg.io/v1",
                    "kind": "Cluster", "name": "pg", "uid": "u-pg", "controller": true}]}),
                &import,
            )];
        });
        let (found, _) = readers(&cluster).await;
        assert_eq!(found, ["chart", "imports", "url"]);

        cluster.update(|s| {
            s.forbidden_resources.insert("deployments.apps".to_owned());
            s.forbidden_in_namespaces
                .insert("deployments.apps".to_owned());
        });
        let (none, errors) = readers(&cluster).await;
        assert_eq!(none, Vec::<Value>::new());
        let errors = errors.as_array().unwrap();
        assert!(errors.iter().any(|e| e["details"]["kind"] == "deployments"));
    }
}
