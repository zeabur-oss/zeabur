//! Restoring a database into a new one: the draft of each engine, planned into the writes shown
//! here, or refused.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::batch::v1::Job;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource, WriteBody};
    use zeabur_plan::FILLED_AT_APPLY;

    use crate::common::{app, apply_body, send};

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

    async fn draft(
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

    /// The bodies the plan of the draft creates, by kind, and the plan.
    async fn created(
        cluster: &MemoryCluster,
        database: &str,
        from: Value,
    ) -> (Vec<Value>, Value, Value) {
        let (status, draft) = draft(cluster, database, from, "copy").await;
        assert_eq!(status, StatusCode::OK, "{draft}");
        let request = json!({"changes": draft["changes"]});
        let (status, plan) = send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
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
        (bodies, request, plan)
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

    fn backup(name: &str) -> Value {
        json!({"type": "backup", "name": name})
    }

    /// `pg` archives as `pg-2025`; `enabled` says whether its backups are on.
    fn postgresql(enabled: bool) -> MemoryCluster {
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
                          "pluginConfiguration": {"name": plugin}},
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
        let (bodies, ..) = created(&postgresql(true), "postgresql/pg", backup("pg-1")).await;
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
        assert_eq!(bodies.len(), 1, "{bodies:?}");
    }

    #[tokio::test]
    async fn postgresql_recovers_to_a_second_inside_the_window_only() {
        let cluster = postgresql(true);
        let at = |time: &str| json!({"type": "time", "at": time});
        let (bodies, ..) = created(&cluster, "postgresql/pg", at("2026-10-21T07:30:05.123Z")).await;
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
            let (status, body) = draft(&cluster, "postgresql/pg", at(outside), "copy").await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{outside}: {body}"
            );
        }
    }

    /// The old primary may have lost what it had not archived, and nothing says whether it did: a
    /// time from before the next backup can still be tried.
    #[tokio::test]
    async fn postgresql_can_be_restored_to_a_time_behind_a_possible_gap_in_the_log() {
        let cluster = postgresql_promoted_at(true, "2026-10-21T10:00:00Z");
        let from = json!({"type": "time", "at": "2026-10-21T10:30:00Z"});
        created(&cluster, "postgresql/pg", from).await;
    }

    /// `postgresql`, whose backup `pg-1` records that it went to `destination`.
    fn recorded(destination: &str) -> MemoryCluster {
        let cluster = postgresql(true);
        cluster.update(|s| {
            for o in &mut s.dynamic {
                if o.metadata.name.as_deref() == Some("pg-1") {
                    o.data["spec"]["pluginConfiguration"]["parameters"] =
                        json!({"destinationPath": destination});
                }
            }
        });
        cluster
    }

    #[tokio::test]
    async fn a_postgresql_backup_in_another_place_is_not_restored() {
        let cluster = recorded("s3://earlier/pg");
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

    #[tokio::test]
    async fn a_postgresql_backup_that_records_no_place_is_restored_and_says_so() {
        for (cluster, unknown) in [
            (postgresql(true), json!(true)),
            (recorded("s3://backups/pg"), Value::Null),
        ] {
            let (_, list) = send(
                &app(&cluster),
                "GET",
                "/api/v1/projects/shop/databases",
                None,
            )
            .await;
            let backups = &list["items"][0]["backups"];
            let run = backups["runs"]
                .as_array()
                .unwrap()
                .iter()
                .find(|run| run["name"] == "pg-1")
                .unwrap();
            assert_eq!(run["locationUnknown"], unknown, "{run}");
            let standing = &backups["standing"];
            assert_eq!(standing["anyTimeLocationUnknown"], unknown, "{standing}");
            for from in [
                backup("pg-1"),
                json!({"type": "time", "at": "2026-10-21T07:30:05Z"}),
            ] {
                let (bodies, ..) = created(&cluster, "postgresql/pg", from).await;
                assert_eq!(
                    of_kind(&bodies, "Cluster")["spec"]["externalClusters"][0]["plugin"]["parameters"]
                        ["barmanObjectName"],
                    "pg-backups"
                );
            }
        }
    }

    #[tokio::test]
    async fn postgresql_with_backups_off_still_reads_the_archive_it_wrote() {
        let (bodies, ..) = created(&postgresql(false), "postgresql/pg", backup("pg-1")).await;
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
                            "start": "2026-10-22T03:01:00Z", "completed": "2026-10-22T03:02:00Z"}}
            ]),
            &[("mongo-users", USERS)],
        )
    }

    /// The copy runs the backup agent though the original has backups off, takes no scheduled
    /// backups, and has the original's users in a Secret of its own.
    #[tokio::test]
    async fn mongodb_restores_the_backup_into_a_copy_with_its_own_users() {
        let cluster = mongodb(&json!({}));
        let (bodies, request, plan) = created(&cluster, "mongodb/mongo", backup("mongo-1")).await;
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
        assert!(!format!("{request}{plan}").contains("p4ss"), "{plan}");

        let body = apply_body(&request["changes"], &plan);
        let (status, applied) = send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&body),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let written = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .find(|w| w.target.name == "copy-secrets")
                    .map(|w| w.body.clone())
            })
            .unwrap()
            .unwrap();
        let WriteBody::Create(secret) = written else {
            panic!("a creation is a POST");
        };
        assert_eq!(secret["stringData"]["MONGODB_BACKUP_PASSWORD"], "p4ss");
    }

    /// A failed restore is made again from the same backup, beside the failed ones; while another
    /// runs or once one succeeded, nothing is.
    #[tokio::test]
    async fn a_failed_mongodb_restore_is_tried_again_under_a_free_name() {
        let source = json!({"type": "logical", "destination": "s3://b/mongo/2026",
                            "s3": {"bucket": "b", "credentialsSecret": "mongo-backups-s3"}});
        let copied = |states: &[&str]| {
            let database = json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
                "metadata": {"name": "copy", "namespace": "shop",
                             "annotations": {"zeabur.com/restored-from": "mongo"}},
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
            let objects = std::iter::once(database).chain(restores).collect();
            cluster(
                &MONGO_KINDS,
                Value::Array(objects),
                &[("mongo-users", USERS)],
            )
        };
        let path = "/api/v1/projects/shop/databases/mongodb/copy/restore/again/plan";

        let failed = copied(&["error", "error"]);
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
        let request = json!({"changes": draft["changes"]});
        let (status, plan) = send(
            &app(&failed),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let write = &plan["objects"][0]["write"];
        assert_eq!(write["type"], "create", "{plan}");
        assert_eq!(write["body"]["metadata"]["name"], "copy-restore-3");
        assert_eq!(
            write["body"]["spec"],
            json!({"clusterName": "copy", "backupSource": source})
        );

        for states in [
            &["error", "running"][..],
            &["ready", "error"],
            &["ready"],
            &[],
        ] {
            let (status, body) = send(&app(&copied(states)), "POST", path, None).await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{states:?}: {body}"
            );
        }
    }

    /// A catalogue database owns its workload account, so the copy has its own.
    #[tokio::test]
    async fn mongodb_runs_the_copy_with_an_account_of_its_own() {
        let restored = async |account: &str| {
            let replsets = json!([{"name": "rs0", "size": 1, "serviceAccountName": account}]);
            let cluster = mongodb(&json!({"replsets": replsets}));
            created(&cluster, "mongodb/mongo", backup("mongo-1"))
                .await
                .0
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

    fn job(name: &str, owner: (&str, &str)) -> Value {
        json!({"apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": name, "namespace": "shop", "ownerReferences": [
                {"apiVersion": "v1", "kind": owner.0, "name": owner.1, "uid": "u", "controller": true}]},
            "status": {"succeeded": 1, "startTime": "2026-10-22T03:00:00Z",
                       "completionTime": "2026-10-22T03:01:00Z"}})
    }

    #[tokio::test]
    async fn mysql_restores_from_the_bucket_with_an_app_secret_of_its_own() {
        let cluster = cluster(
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
                job("moco-backup-mysql-1", ("CronJob", "moco-backup-mysql"))
            ]),
            &[("mysql-app", &[("password", "p4ss")])],
        );
        let (bodies, ..) = created(&cluster, "mysql/mysql", backup("moco-backup-mysql-1")).await;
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
                job("maria-scheduled-1", ("CronJob", "maria-scheduled"))
            ]),
            &[
                ("maria-root", &[("password", "p4ss")]),
                ("maria-app", &[("pw", "4pp")]),
            ],
        )
    }

    /// It names the bucket: the scheduled `Backup` counts as complete only when its last run
    /// worked, and the operator waits for that. The dump holds the passwords of `root` and of the
    /// app user, so the copy keeps both, each under the original's key. A catalogue database owns
    /// its workload account, so the copy has its own.
    #[tokio::test]
    async fn mariadb_starts_from_the_bucket_with_secrets_of_its_own() {
        let cluster = mariadb("maria-workload");
        let (bodies, ..) = created(&cluster, "mariadb/maria", backup("maria-scheduled-1")).await;
        let copy = &of_kind(&bodies, "MariaDB")["spec"];
        assert_eq!(
            copy["bootstrapFrom"],
            json!({"s3": {"bucket": "b", "prefix": "maria", "endpoint": "s3.test",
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
        assert_eq!(users["spec"]["sql"], "FLUSH PRIVILEGES;");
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
    async fn mariadb_keeps_an_account_of_the_persons_own() {
        let (bodies, ..) = created(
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

    async fn readers(cluster: &MemoryCluster) -> (StatusCode, Value) {
        send(
            &app(cluster),
            "GET",
            "/api/v1/projects/shop/databases/postgresql/pg/readers",
            None,
        )
        .await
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
        let (status, found) = readers(&cluster).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(
            found,
            json!({"items": [
                {"kind": "Deployment", "name": "chart"},
                {"kind": "Deployment", "name": "imports"},
                {"kind": "Deployment", "name": "url"}
            ], "errors": []})
        );

        cluster.update(|s| {
            s.forbidden_resources.insert("deployments.apps".to_owned());
            s.forbidden_in_namespaces
                .insert("deployments.apps".to_owned());
        });
        let (status, refused) = readers(&cluster).await;
        assert_eq!(status, StatusCode::OK, "{refused}");
        assert_eq!(refused["items"], json!([]));
        assert_eq!(refused["errors"][0]["reason"], "Forbidden", "{refused}");
    }
}
