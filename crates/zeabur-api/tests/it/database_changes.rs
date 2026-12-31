//! The changes to running databases and object storage: each draft plans into the writes shown
//! here, or is refused.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, SecretSummary, ServedResource};

    use crate::common::{app, send};

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn served() -> Vec<ServedResource> {
        [
            ("postgresql.cnpg.io", "v1", "clusters", "Cluster"),
            (
                "postgresql.cnpg.io",
                "v1",
                "scheduledbackups",
                "ScheduledBackup",
            ),
            ("postgresql.cnpg.io", "v1", "backups", "Backup"),
            ("barmancloud.cnpg.io", "v1", "objectstores", "ObjectStore"),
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
            ("k8s.mariadb.com", "v1alpha1", "mariadbs", "MariaDB"),
            ("k8s.mariadb.com", "v1alpha1", "backups", "Backup"),
            ("dragonflydb.io", "v1alpha1", "dragonflies", "Dragonfly"),
            (
                "mongodbcommunity.mongodb.com",
                "v1",
                "mongodbcommunity",
                "MongoDBCommunity",
            ),
            ("seaweed.seaweedfs.com", "v1", "seaweeds", "Seaweed"),
            ("seaweed.seaweedfs.com", "v1", "buckets", "Bucket"),
            ("batch", "v1", "jobs", "Job"),
        ]
        .into_iter()
        .map(|(group, version, resource, kind)| {
            ServedResource::readable(group, version, resource, kind, true)
        })
        .collect()
    }

    fn databases() -> Vec<DynamicObject> {
        vec![
            object(json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop", "uid": "u-pg"},
                "spec": {"instances": 1, "storage": {"size": "10Gi"}}
            })),
            object(json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
                "metadata": {"name": "mongo", "namespace": "shop", "uid": "u-mongo"},
                "spec": {"image": "percona/percona-server-mongodb:8.0.4",
                         "replsets": [{"name": "rs0", "size": 1,
                             "volumeSpec": {"persistentVolumeClaim": {"resources": {"requests": {"storage": "4Gi"}}}}}],
                         "unsafeFlags": {"replsetSize": true}}
            })),
            object(json!({
                "apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
                "metadata": {"name": "mysql", "namespace": "shop", "uid": "u-mysql"},
                "spec": {"replicas": 1,
                         "podTemplate": {"spec": {"containers": [{"name": "mysqld", "image": "m:8.4.10"}]}},
                         "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"},
                             "spec": {"resources": {"requests": {"storage": "5Gi"}}}}]}
            })),
            object(json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "maria", "namespace": "shop", "uid": "u-maria"},
                "spec": {"image": "mariadb:11.8.3", "replicas": 1, "storage": {"size": "10Gi"},
                         "podMetadata": {"labels": {"templates.zeabur.com/template": "shop"}}}
            })),
            object(json!({
                "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
                "metadata": {"name": "cache", "namespace": "shop", "uid": "u-cache"},
                "spec": {"replicas": 1, "args": ["--dbfilename=dump", "--proactor_threads=1"]}
            })),
            object(json!({
                "apiVersion": "mongodbcommunity.mongodb.com/v1", "kind": "MongoDBCommunity",
                "metadata": {"name": "community", "namespace": "shop", "uid": "u-community"},
                "spec": {"members": 1, "type": "ReplicaSet", "version": "8.0.4"}
            })),
            object(json!({
                "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Seaweed",
                "metadata": {"name": "files", "namespace": "shop", "uid": "u-files"},
                "spec": {"master": {"replicas": 1},
                         "volume": {"replicas": 1, "requests": {"cpu": "100m", "storage": "10Gi"}}}
            })),
        ]
    }

    /// The backups the form last wrote for `pg`: its `ObjectStore`, its `ScheduledBackup`, and the
    /// cluster archiving through the plugin.
    fn pg_backed_up() -> Vec<DynamicObject> {
        vec![
            object(json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "shop", "uid": "u-pg"},
                "spec": {"instances": 1, "storage": {"size": "10Gi"},
                         "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "enabled": true,
                                      "isWALArchiver": true,
                                      "parameters": {"barmanObjectName": "pg-backups", "serverName": "pg"}}]}
            })),
            object(json!({
                "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
                "metadata": {"name": "pg-backups", "namespace": "shop"},
                "spec": {"retentionPolicy": "7d",
                         "configuration": {"destinationPath": "s3://backups/pg",
                                           "endpointURL": "https://s3.test",
                                           "s3Credentials": {
                                               "accessKeyId": {"name": "pg-backups-s3", "key": "ACCESS_KEY_ID"},
                                               "secretAccessKey": {"name": "pg-backups-s3", "key": "ACCESS_SECRET_KEY"}}}}
            })),
            object(json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
                "metadata": {"name": "pg-scheduled", "namespace": "shop"},
                "spec": {"schedule": "0 0 3 * * *", "cluster": {"name": "pg"}, "method": "plugin",
                         "pluginConfiguration": {"name": "barman-cloud.cloudnative-pg.io"}}
            })),
        ]
    }

    fn cluster_with(dynamic: Vec<DynamicObject>) -> MemoryCluster {
        MemoryCluster::new(State {
            namespaces: vec![
                serde_json::from_value(json!({"metadata": {"name": "shop",
                    "labels": {"zeabur.com/project": "true"}}}))
                .unwrap(),
            ],
            served: served(),
            dynamic,
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn cluster() -> MemoryCluster {
        cluster_with(databases())
    }

    /// `pg` backed up as the form last wrote it, with its keys Secret, without the region.
    fn pg_with_keys() -> MemoryCluster {
        let mut objects = databases();
        objects.retain(|o| o.metadata.name.as_deref() != Some("pg"));
        objects.extend(pg_backed_up());
        let cluster = cluster_with(objects);
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().secrets.push(SecretSummary {
                secret: serde_json::from_value(json!({
                    "metadata": {"name": "pg-backups-s3", "namespace": "shop", "resourceVersion": "5"},
                    "data": {"ACCESS_KEY_ID": "aWQ=", "ACCESS_SECRET_KEY": "a2V5"}
                }))
                .unwrap(),
                key_count: 2,
            });
        });
        cluster
    }

    /// The answer of the draft endpoint `path` of project `shop`, with `body`.
    async fn draft(cluster: &MemoryCluster, path: &str, body: &Value) -> (StatusCode, Value) {
        send(
            &app(cluster),
            "POST",
            &format!("/api/v1/projects/shop/{path}"),
            Some(body),
        )
        .await
    }

    /// The plan of the changes of the draft `path`.
    async fn planned(cluster: &MemoryCluster, path: &str, body: &Value) -> Value {
        let (status, draft) = draft(cluster, path, body).await;
        assert_eq!(status, StatusCode::OK, "{path}: {draft}");
        let (status, plan) = send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({ "changes": draft["changes"] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        plan
    }

    async fn refused(cluster: &MemoryCluster, path: &str, body: &Value, status: StatusCode) {
        let (answer, body) = draft(cluster, path, body).await;
        assert_eq!(answer, status, "{path}: {body}");
    }

    fn writes(plan: &Value) -> &Vec<Value> {
        plan["objects"].as_array().unwrap()
    }

    /// The write of the plan to the object `kind` `name`.
    fn write_to<'a>(plan: &'a Value, kind: &str, name: &str) -> &'a Value {
        writes(plan)
            .iter()
            .find(|o| o["target"]["kind"] == kind && o["target"]["name"] == name)
            .map_or_else(
                || panic!("no write to {kind} {name} in {plan}"),
                |o| &o["write"],
            )
    }

    /// The JSON Patch operations of the plan's patch of `kind` `name`, as path and value.
    fn patched(plan: &Value, kind: &str, name: &str) -> BTreeMap<String, Value> {
        let write = write_to(plan, kind, name);
        assert_eq!(write["type"], "patch", "{write}");
        write["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (o["path"].as_str().unwrap().to_owned(), o["value"].clone()))
            .collect()
    }

    const NONE: &Value = &Value::Null;

    fn backups() -> Value {
        json!({"endpoint": "https://s3.test", "bucket": "backups", "path": "", "region": "",
               "keys": {"type": "typed", "accessKey": "id", "secretKey": "key"},
               "time": {"weekly": false, "day": 0, "minute": 180}, "keepDays": 7})
    }

    #[tokio::test]
    async fn postgresql_backups_are_the_keys_the_store_the_plugin_and_the_schedule() {
        let plan = planned(
            &cluster(),
            "databases/postgresql/pg/backups/plan",
            &backups(),
        )
        .await;
        let secret = &write_to(&plan, "Secret", "pg-backups-s3")["body"];
        assert_eq!(secret["metadata"]["labels"]["zeabur.com/database"], "pg");
        let store = &write_to(&plan, "ObjectStore", "pg-backups")["body"];
        assert_eq!(store["metadata"]["labels"]["zeabur.com/database"], "pg");
        assert_eq!(
            store["spec"]["configuration"]["destinationPath"],
            "s3://backups/pg"
        );
        let schedule = &write_to(&plan, "ScheduledBackup", "pg-scheduled")["body"];
        assert_eq!(schedule["spec"]["schedule"], "0 0 3 * * *");
        assert_eq!(schedule["spec"]["method"], "plugin");
        let cluster = write_to(&plan, "Cluster", "pg");
        assert_eq!(cluster["type"], "patch", "{cluster}");
        assert!(cluster.to_string().contains("pg-backups"), "{cluster}");
    }

    /// A schedule of an earlier version records no place.
    #[tokio::test]
    async fn a_save_without_changes_makes_later_postgresql_backups_record_their_place() {
        let mut form = backups();
        form.as_object_mut().unwrap().remove("keys");
        let plan = planned(
            &pg_with_keys(),
            "databases/postgresql/pg/backups/plan",
            &form,
        )
        .await;
        assert_eq!(
            patched(&plan, "ScheduledBackup", "pg-scheduled"),
            BTreeMap::from([(
                "/spec/pluginConfiguration/parameters".to_owned(),
                json!({"destinationPath": "s3://backups/pg", "endpointURL": "https://s3.test"})
            )])
        );
    }

    /// Kept keys and an unchanged region leave the Secret; a new bucket moves only the store.
    #[tokio::test]
    async fn an_edit_of_postgresql_backups_changes_only_what_the_form_changes() {
        let mut form = backups();
        form.as_object_mut().unwrap().remove("keys");
        form["bucket"] = json!("other");
        let plan = planned(
            &pg_with_keys(),
            "databases/postgresql/pg/backups/plan",
            &form,
        )
        .await;
        assert_eq!(
            patched(&plan, "ObjectStore", "pg-backups"),
            BTreeMap::from([(
                "/spec/configuration/destinationPath".to_owned(),
                json!("s3://other/pg")
            )])
        );
        assert!(
            writes(&plan)
                .iter()
                .all(|o| o["target"]["kind"] != "Secret"),
            "{plan}"
        );
        assert_eq!(
            patched(&plan, "ScheduledBackup", "pg-scheduled"),
            BTreeMap::from([(
                "/spec/pluginConfiguration/parameters".to_owned(),
                json!({"destinationPath": "s3://other/pg", "endpointURL": "https://s3.test"})
            )])
        );
    }

    #[tokio::test]
    async fn typed_keys_for_an_existing_secret_set_its_values() {
        let plan = planned(
            &pg_with_keys(),
            "databases/postgresql/pg/backups/plan",
            &backups(),
        )
        .await;
        assert_eq!(write_to(&plan, "Secret", "pg-backups-s3")["type"], "patch");
    }

    /// A Secret the person may not read is taken to exist with the region, as Zeabur writes it.
    #[tokio::test]
    async fn a_refused_keys_secret_is_kept() {
        let cluster = pg_with_keys();
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let mut form = backups();
        form.as_object_mut().unwrap().remove("keys");
        form["bucket"] = json!("other");
        let plan = planned(&cluster, "databases/postgresql/pg/backups/plan", &form).await;
        assert!(
            writes(&plan)
                .iter()
                .all(|o| o["target"]["kind"] != "Secret"),
            "{plan}"
        );
    }

    /// Backups whose objects did not read are not changed.
    #[tokio::test]
    async fn backups_that_did_not_read_are_refused() {
        let cluster = pg_with_keys();
        cluster.update(|s| {
            for o in &mut s.dynamic {
                if o.types.as_ref().is_some_and(|t| t.kind == "ObjectStore") {
                    o.data["spec"]["configuration"] = json!("unreadable");
                }
            }
        });
        for (path, body) in [
            ("databases/postgresql/pg/backups/plan", &backups()),
            ("databases/postgresql/pg/backups/stop/plan", NONE),
            ("databases/postgresql/pg/backups/now/plan", NONE),
        ] {
            refused(&cluster, path, body, StatusCode::UNPROCESSABLE_ENTITY).await;
        }
    }

    #[tokio::test]
    async fn a_refused_store_listing_cannot_be_used_to_rewrite_a_schedule() {
        let cluster = pg_with_keys();
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("objectstores.barmancloud.cnpg.io".into());
        });
        refused(
            &cluster,
            "databases/postgresql/pg/backups/plan",
            &backups(),
            StatusCode::FORBIDDEN,
        )
        .await;
    }

    #[tokio::test]
    async fn backups_without_keys_need_a_keys_secret() {
        let mut form = backups();
        form.as_object_mut().unwrap().remove("keys");
        refused(
            &cluster(),
            "databases/postgresql/pg/backups/plan",
            &form,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    }

    #[tokio::test]
    async fn a_bad_target_is_refused() {
        let cluster = cluster();
        for (field, value) in [
            ("endpoint", json!("s3.test")),
            ("bucket", json!("No_Bucket")),
            ("keepDays", json!(400)),
        ] {
            let mut form = backups();
            form[field] = value;
            refused(
                &cluster,
                "databases/postgresql/pg/backups/plan",
                &form,
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await;
        }
    }

    #[tokio::test]
    async fn saving_existing_database_schedules_sets_utc() {
        for (engine, kind, name) in [
            ("mysql/mysql", "BackupPolicy", "mysql-backups"),
            ("mariadb/maria", "Backup", "maria-scheduled"),
        ] {
            let path = format!("databases/{engine}/backups/plan");
            let plan = planned(&cluster(), &path, &backups()).await;
            let mut previous = write_to(&plan, kind, name)["body"].clone();
            previous["spec"].as_object_mut().unwrap().remove("timeZone");
            previous["metadata"]["namespace"] = json!("shop");
            previous["metadata"]["resourceVersion"] = json!("7");
            let mut objects = databases();
            if kind == "BackupPolicy" {
                let mysql = objects
                    .iter_mut()
                    .find(|o| o.metadata.name.as_deref() == Some("mysql"))
                    .unwrap();
                mysql.data["spec"]["backupPolicyName"] = json!(name);
            }
            objects.push(object(previous));
            let saved = planned(&cluster_with(objects), &path, &backups()).await;
            assert_eq!(patched(&saved, kind, name)["/spec/timeZone"], "Etc/UTC");
        }
    }

    #[tokio::test]
    async fn mysql_backups_make_the_job_account_and_name_the_policy() {
        let plan = planned(&cluster(), "databases/mysql/mysql/backups/plan", &backups()).await;
        let account = &write_to(&plan, "ServiceAccount", "mysql-backup")["body"];
        assert_eq!(
            account["metadata"]["labels"]["zeabur.com/database"],
            "mysql"
        );
        let policy = &write_to(&plan, "BackupPolicy", "mysql-backups")["body"];
        assert_eq!(policy["spec"]["timeZone"], "Etc/UTC");
        assert_eq!(
            policy["spec"]["jobConfig"]["envFrom"],
            json!([{"secretRef": {"name": "mysql-backups-s3"}}])
        );
        assert!(
            write_to(&plan, "MySQLCluster", "mysql")
                .to_string()
                .contains("mysql-backups")
        );
    }

    #[tokio::test]
    async fn mariadb_backups_are_a_scheduled_backup_with_the_template_label() {
        let plan = planned(
            &cluster(),
            "databases/mariadb/maria/backups/plan",
            &backups(),
        )
        .await;
        let backup = &write_to(&plan, "Backup", "maria-scheduled")["body"];
        assert_eq!(backup["spec"]["timeZone"], "Etc/UTC");
        assert_eq!(backup["spec"]["maxRetention"], "168h");
        assert_eq!(
            backup["spec"]["podMetadata"]["labels"]["templates.zeabur.com/template"],
            "shop"
        );
    }

    #[tokio::test]
    async fn moving_mariadb_pauses_before_creating_and_reuses_the_old_schedule() {
        let path = "databases/mariadb/maria/backups/plan";
        let first = "maria-scheduled";
        let setup = planned(&cluster(), path, &backups()).await;
        let mut old = write_to(&setup, "Backup", first)["body"].clone();
        old["metadata"]["namespace"] = json!("shop");

        let with = |objects: &[Value]| {
            let mut all = databases();
            all.extend(objects.iter().cloned().map(object));
            cluster_with(all)
        };
        let mut target = backups();
        target["bucket"] = json!("second");
        let moved = planned(&with(std::slice::from_ref(&old)), path, &target).await;
        assert_eq!(
            patched(&moved, "Backup", first),
            BTreeMap::from([("/spec/schedule/suspend".to_owned(), json!(true))])
        );
        let schedules = |plan: &Value| -> Vec<String> {
            writes(plan)
                .iter()
                .filter(|o| o["target"]["kind"] == "Backup")
                .map(|o| o["target"]["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let names = schedules(&moved);
        assert_eq!(names[0], first);
        let second = &names[1];
        assert!(second.starts_with("maria-") && second.len() == "maria-12345678".len());
        let mut new = write_to(&moved, "Backup", second)["body"].clone();
        assert_eq!(new["metadata"]["labels"]["zeabur.com/database"], "maria");
        assert_eq!(new["spec"]["storage"]["s3"]["bucket"], "second");
        assert_eq!(
            new["spec"]["storage"]["s3"]["secretAccessKeySecretKeyRef"]["name"],
            "maria-backups-s3"
        );
        old["spec"]["schedule"]["suspend"] = json!(true);
        target["keepDays"] = json!(10);
        target["time"]["minute"] = json!(60);
        let stopped = planned(&with(std::slice::from_ref(&old)), path, &target).await;
        assert_eq!(schedules(&stopped), std::slice::from_ref(second));
        new["metadata"]["namespace"] = json!("shop");
        new["spec"]["schedule"]["suspend"] = json!(false);

        let db = with(&[old, new]);
        let changed = planned(&db, path, &target).await;
        assert_eq!(schedules(&changed), std::slice::from_ref(second));
        assert_eq!(
            patched(&changed, "Backup", second),
            BTreeMap::from([
                ("/spec/maxRetention".to_owned(), json!("240h")),
                ("/spec/schedule/cron".to_owned(), json!("0 1 * * *")),
                ("/spec/successfulJobsHistoryLimit".to_owned(), json!(10))
            ])
        );
        let now = planned(&db, "databases/mariadb/maria/backups/now/plan", NONE).await;
        assert_eq!(
            writes(&now)[0]["write"]["body"]["spec"]["storage"]["s3"]["bucket"],
            "second"
        );
        let stop = planned(&db, "databases/mariadb/maria/backups/stop/plan", NONE).await;
        assert_eq!(
            patched(&stop, "Backup", second)["/spec/schedule/suspend"],
            true
        );
        let back = planned(&db, path, &backups()).await;
        assert_eq!(schedules(&back), [second.as_str(), first]);
        assert_eq!(
            patched(&back, "Backup", second)["/spec/schedule/suspend"],
            true
        );
        assert_eq!(
            patched(&back, "Backup", first),
            BTreeMap::from([("/spec/schedule/suspend".to_owned(), json!(false))])
        );
    }

    #[tokio::test]
    async fn mongodb_waits_for_the_current_spec_and_backup_agent_before_backing_up() {
        let path = "databases/mongodb/mongo/backups/now/plan";
        let with = |observed: i64, pbm: &str, ready: i64| {
            let mut objects = databases();
            let mongo = objects
                .iter_mut()
                .find(|o| o.metadata.name.as_deref() == Some("mongo"))
                .unwrap();
            mongo.metadata.generation = Some(2);
            mongo.data["spec"]["backup"] = json!({"enabled":true, "storages":{"backups":{
                "type":"s3", "s3":{"bucket":"b","credentialsSecret":"mongo-backups-s3"}
            }}});
            mongo.data["status"] = json!({"state":"ready","observedGeneration":observed,
                "conditions":[{"type":"PBMReady","status":pbm}],
                "replsets":{"rs0":{"ready":ready,"size":1}}});
            cluster_with(objects)
        };
        planned(&with(2, "True", 1), path, NONE).await;
        for db in [with(1, "True", 1), with(2, "False", 1), with(2, "True", 0)] {
            refused(&db, path, NONE, StatusCode::UNPROCESSABLE_ENTITY).await;
        }
    }

    #[tokio::test]
    async fn mongodb_backups_are_in_the_clusters_spec() {
        let plan = planned(
            &cluster(),
            "databases/mongodb/mongo/backups/plan",
            &backups(),
        )
        .await;
        let edit = write_to(&plan, "PerconaServerMongoDB", "mongo").to_string();
        assert!(edit.contains("percona-backup-mongodb"), "{edit}");
        assert!(edit.contains("\"scheduled\""), "{edit}");
        write_to(&plan, "Secret", "mongo-backups-s3");
    }

    #[tokio::test]
    async fn turning_postgresql_backups_off_disables_the_plugin_and_pauses_the_schedule() {
        let mut objects = databases();
        objects.retain(|o| o.metadata.name.as_deref() != Some("pg"));
        objects.extend(pg_backed_up());
        let plan = planned(
            &cluster_with(objects),
            "databases/postgresql/pg/backups/stop/plan",
            NONE,
        )
        .await;
        assert_eq!(
            patched(&plan, "Cluster", "pg"),
            BTreeMap::from([("/spec/plugins/0/enabled".to_owned(), json!(false))])
        );
        assert_eq!(
            patched(&plan, "ScheduledBackup", "pg-scheduled")["/spec/suspend"],
            true
        );
    }

    #[tokio::test]
    async fn a_backup_now_is_the_operators_backup_and_mysql_has_none() {
        let cluster = cluster();
        let plan = planned(&cluster, "databases/postgresql/pg/backups/now/plan", NONE).await;
        let backup = writes(&plan)
            .iter()
            .find(|o| o["target"]["kind"] == "Backup")
            .unwrap();
        assert!(
            backup["target"]["name"]
                .as_str()
                .unwrap()
                .starts_with("pg-"),
            "{backup}"
        );
        assert_eq!(
            backup["write"]["body"]["spec"]["cluster"],
            json!({"name": "pg"})
        );
        assert_eq!(
            backup["write"]["body"]["metadata"]["labels"]["zeabur.com/database"],
            "pg"
        );
        refused(
            &cluster,
            "databases/mysql/mysql/backups/now/plan",
            NONE,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    }

    #[tokio::test]
    async fn removing_a_backup_record_is_postgresql_only() {
        let mut objects = databases();
        objects.push(object(json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "pg-20261023-010203", "namespace": "shop", "resourceVersion": "4"},
            "spec": {"cluster": {"name": "pg"}, "method": "plugin"}
        })));
        let cluster = cluster_with(objects);
        let remove = |engine: &str, name: &str, backup: &str| {
            format!("databases/{engine}/{name}/backups/{backup}/remove/plan")
        };
        let plan = planned(
            &cluster,
            &remove("postgresql", "pg", "pg-20261023-010203"),
            NONE,
        )
        .await;
        let delete = writes(&plan)
            .iter()
            .find(|o| o["write"]["type"] == "delete")
            .unwrap_or_else(|| panic!("{plan}"));
        assert_eq!(delete["target"]["plural"], "backups");
        assert_eq!(delete["target"]["name"], "pg-20261023-010203");
        refused(
            &cluster,
            &remove("postgresql", "pg", "other"),
            NONE,
            StatusCode::NOT_FOUND,
        )
        .await;
        refused(
            &cluster,
            &remove("mariadb", "maria", "pg-20261023-010203"),
            NONE,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    }

    #[tokio::test]
    async fn catalog_updates_plan_only_the_server_image_and_keep_the_moco_sidecar() {
        let mut objects = databases();
        let sidecar = json!({"name":"metrics","image":"metrics:v1"});
        let mysql = objects
            .iter_mut()
            .find(|o| o.metadata.name.as_deref() == Some("mysql"))
            .unwrap();
        mysql.data["spec"]["podTemplate"]["spec"]["containers"] = json!([
            sidecar, {"name":"mysqld","image":"ghcr.io/cybozu-go/moco/mysql:8.4.9","args":["--foo"]}]);
        let maria = objects
            .iter_mut()
            .find(|o| o.metadata.name.as_deref() == Some("maria"))
            .unwrap();
        maria.data["spec"]["image"] = json!("mariadb:12.3.1");
        let mongo = objects
            .iter_mut()
            .find(|o| o.metadata.name.as_deref() == Some("mongo"))
            .unwrap();
        mongo.data["spec"]["upgradeOptions"] =
            json!({"apply": "disabled", "schedule": "0 2 * * *"});
        let cluster = cluster_with(objects);
        let (status, answer) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let templates = crate::support::fixture_templates();
        for (engine, kind, name) in [
            ("mysql", "MySQLCluster", "mysql"),
            ("mariadb", "MariaDB", "maria"),
            ("mongodb", "PerconaServerMongoDB", "mongo"),
        ] {
            let version = templates.template(engine).unwrap().version;
            let row = answer["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["name"] == name)
                .unwrap();
            assert_eq!(row["patchVersion"], version, "{row}");
            let path = format!("databases/{engine}/{name}/update/plan");
            refused(
                &cluster,
                &path,
                &json!({"version":"0.0.0"}),
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await;
            let plan = planned(&cluster, &path, &json!({"version": version})).await;
            assert_eq!(writes(&plan).len(), 1);
            let edit = patched(&plan, kind, name);
            let path = if engine == "mysql" {
                "/spec/podTemplate/spec/containers/1/image"
            } else {
                "/spec/image"
            };
            assert_eq!(
                edit.keys()
                    .filter(|k| k.starts_with("/spec/"))
                    .collect::<Vec<_>>(),
                [path],
                "{edit:?}"
            );
            let field = &edit[path];
            assert!(
                field
                    .as_str()
                    .unwrap()
                    .contains(&format!(":{version}@sha256:"))
            );
        }
    }

    #[tokio::test]
    async fn automatic_updates_turn_on_and_off_and_leave_no_update_to_ask_for() {
        let mut objects = databases();
        let mongo = objects
            .iter_mut()
            .find(|o| o.metadata.name.as_deref() == Some("mongo"))
            .unwrap();
        mongo.data["spec"]["upgradeOptions"] =
            json!({"apply": "8.0-recommended", "schedule": "0 5 * * 0"});
        let on = cluster_with(objects);
        let (_, answer) = send(&app(&on), "GET", "/api/v1/projects/shop/databases", None).await;
        let rows = answer["items"].as_array().unwrap();
        let row = |name: &str| rows.iter().find(|d| d["name"] == name).unwrap();
        assert_eq!(row("mongo")["automaticUpdates"], true);
        assert_eq!(row("mongo").get("patchVersion"), None);
        assert_eq!(row("pg").get("automaticUpdates"), None);
        let version = crate::support::fixture_templates()
            .template("mongodb")
            .unwrap()
            .version;
        refused(
            &on,
            "databases/mongodb/mongo/update/plan",
            &json!({"version": version}),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;

        let path = "databases/mongodb/mongo/automatic-updates/plan";
        let plan = planned(&on, path, &json!({"enabled": false})).await;
        let edit = patched(&plan, "PerconaServerMongoDB", "mongo");
        assert_eq!(edit["/spec/upgradeOptions/apply"], "disabled");
        assert_eq!(edit.keys().filter(|k| k.starts_with("/spec/")).count(), 1);

        // Off in the default data, and on again on the release line of its image.
        let plan = planned(&cluster(), path, &json!({"enabled": true})).await;
        let edit = patched(&plan, "PerconaServerMongoDB", "mongo");
        assert_eq!(
            edit["/spec/upgradeOptions"],
            json!({"apply": "8.0-recommended", "schedule": "0 2 * * *"})
        );
        refused(
            &on,
            "databases/postgresql/pg/automatic-updates/plan",
            &json!({"enabled": true}),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    }

    #[tokio::test]
    async fn reshaping_edits_the_database_and_refuses_a_shrink() {
        let cluster = cluster();
        let shape = |storage: &str| json!({"members": 3, "resources": {"limits": {"memory": "1Gi"}}, "storage": storage});
        let path = "databases/mariadb/maria/shape/plan";
        let plan = planned(&cluster, path, &shape("20Gi")).await;
        let edit = patched(&plan, "MariaDB", "maria");
        assert_eq!(edit["/spec/storage/size"], "20Gi");
        assert_eq!(edit["/spec/replicas"], 3);
        assert_eq!(edit["/spec/replication"], json!({"enabled": true}));
        assert_eq!(
            edit["/spec/resources"],
            json!({"limits": {"memory": "1Gi"}})
        );
        refused(
            &cluster,
            path,
            &shape("5Gi"),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
        refused(
            &cluster,
            path,
            &shape("lots"),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    }

    #[tokio::test]
    async fn reshaping_dragonfly_sets_the_threads_from_the_limits() {
        let shape = json!({"members": 2, "resources": {"limits": {"cpu": "2", "memory": "2Gi"}},
                           "storage": "2Gi"});
        let plan = planned(&cluster(), "databases/dragonfly/cache/shape/plan", &shape).await;
        let edit = patched(&plan, "Dragonfly", "cache");
        assert_eq!(edit["/spec/args/1"], "--proactor_threads=2");
        assert_eq!(edit["/spec/args/2"], "--maxmemory=512mb");
        assert!(!edit.contains_key("/spec/args/0"), "{edit:?}");
    }

    #[tokio::test]
    async fn mongodb_8_gets_per_thread_caches_and_another_engine_is_refused() {
        let cluster = cluster();
        let plan = planned(
            &cluster,
            "databases/mongodb/mongo/per-thread-caches/plan",
            NONE,
        )
        .await;
        let edit = write_to(&plan, "PerconaServerMongoDB", "mongo").to_string();
        assert!(edit.contains("glibc.pthread.rseq=1"), "{edit}");
        refused(
            &cluster,
            "databases/mariadb/maria/per-thread-caches/plan",
            NONE,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    }

    /// A database of another name is not found, and so is one the operator Zeabur manages does
    /// not run: the community operator's MongoDB.
    #[tokio::test]
    async fn a_missing_or_unmanaged_database_is_not_found() {
        let cluster = cluster();
        refused(
            &cluster,
            "databases/postgresql/other/backups/stop/plan",
            NONE,
            StatusCode::NOT_FOUND,
        )
        .await;
        refused(
            &cluster,
            "databases/mongodb/community/shape/plan",
            &json!({"members": 3, "storage": "10Gi"}),
            StatusCode::NOT_FOUND,
        )
        .await;
    }

    #[tokio::test]
    async fn a_bucket_is_created_for_the_stores_user_and_deleted_by_name() {
        let cluster = cluster();
        let create = "object-storage/files/buckets/plan";
        let plan = planned(&cluster, create, &json!({"bucket": "photos"})).await;
        let bucket = &write_to(&plan, "Bucket", "files-photos")["body"];
        assert_eq!(
            bucket["spec"]["access"],
            json!([{"user": "files-app", "actions": ["Read", "Write", "List", "Tagging"]}])
        );
        refused(
            &cluster,
            create,
            &json!({"bucket": "No"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
        let mut objects = databases();
        objects.push(object(json!({
            "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Bucket",
            "metadata": {"name": "files-photos", "namespace": "shop", "resourceVersion": "3"},
            "spec": {"seaweedRef": {"name": "files"}, "name": "photos"}
        })));
        let cluster = cluster_with(objects);
        refused(
            &cluster,
            create,
            &json!({"bucket": "photos"}),
            StatusCode::CONFLICT,
        )
        .await;
        let plan = planned(
            &cluster,
            "object-storage/files/buckets/photos/delete/plan",
            NONE,
        )
        .await;
        assert_eq!(write_to(&plan, "Bucket", "files-photos")["type"], "delete");
        refused(
            &cluster,
            "object-storage/files/buckets/other/delete/plan",
            NONE,
            StatusCode::NOT_FOUND,
        )
        .await;
    }

    #[tokio::test]
    async fn growing_object_storage_sets_the_volumes_and_keeps_other_requests() {
        let cluster = cluster();
        let grow = |storage: &str| json!({"storage": storage});
        let plan = planned(&cluster, "object-storage/files/storage/plan", &grow("20Gi")).await;
        assert_eq!(
            patched(&plan, "Seaweed", "files"),
            BTreeMap::from([
                ("/spec/master/volumeSizeLimitMB".to_owned(), json!(204)),
                ("/spec/volume/maxVolumeCounts".to_owned(), json!(100)),
                ("/spec/volume/requests/storage".to_owned(), json!("20Gi")),
            ])
        );
        refused(
            &cluster,
            "object-storage/files/storage/plan",
            &grow("5Gi"),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
        refused(
            &cluster,
            "object-storage/other/storage/plan",
            &grow("20Gi"),
            StatusCode::NOT_FOUND,
        )
        .await;
    }

    #[tokio::test]
    async fn a_store_updates_only_its_image_to_the_release_of_the_catalog() {
        let on = |image: &str| {
            let mut objects = databases();
            let store = objects
                .iter_mut()
                .find(|o| o.metadata.name.as_deref() == Some("files"))
                .unwrap();
            store.data["spec"]["image"] = json!(image);
            cluster_with(objects)
        };
        let version = crate::support::fixture_templates()
            .template("seaweedfs")
            .unwrap()
            .version;
        let document = "/api/v1/projects/shop";
        let path = "object-storage/files/update/plan";
        let cluster = on("chrislusf/seaweedfs:4.1");
        let (status, answer) = send(&app(&cluster), "GET", document, None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(
            answer["objectStorage"]["items"][0]["patchVersion"], version,
            "{answer}"
        );
        let plan = planned(&cluster, path, &json!({"version": version})).await;
        let edit = patched(&plan, "Seaweed", "files");
        assert_eq!(edit.keys().collect::<Vec<_>>(), ["/spec/image"], "{edit:?}");
        let pinned = format!(":{version}@sha256:");
        assert!(edit["/spec/image"].as_str().unwrap().contains(&pinned));
        let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
        refused(&cluster, path, &json!({"version": "0.0"}), unprocessable).await;

        let own = on("registry.example.com/seaweedfs:4.1");
        let (_, answer) = send(&app(&own), "GET", document, None).await;
        assert!(
            answer["objectStorage"]["items"][0]
                .get("patchVersion")
                .is_none(),
            "{answer}"
        );
        refused(&own, path, &json!({"version": version}), unprocessable).await;
    }
}
