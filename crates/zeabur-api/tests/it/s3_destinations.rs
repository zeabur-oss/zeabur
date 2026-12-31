//! S3 destinations: an administrator registers one through a plan and no answer shows its keys, a
//! project plan copies the keys into a Secret of the project that names its source, or into one
//! that exists, keeping its other keys, a person who may not read the keys is refused, a Velero
//! location takes them too, and new keys reach every copy the person may change.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use axum::Router;
    use axum::http::StatusCode;
    use base64::Engine as _;
    use json_patch::PatchOperation;
    use serde_json::{Value, json};
    use zeabur_core::problem::Status;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource, WriteBody};

    use crate::common::{app, apply_body, send};

    const SECRET_KEY: &str = "very-secret-access-key";
    const BASE: &str = "/api/v1/cluster/s3-destinations";
    const NAMESPACE: &str = "zeabur-s3-destinations";

    pub(crate) fn cluster() -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        let velero: Namespace =
            serde_json::from_value(json!({"metadata": {"name": "velero"}})).unwrap();
        let cluster = MemoryCluster::new(State {
            namespaces: vec![namespace, velero],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    ..NamespaceObjects::default()
                },
            )]),
            served: [
                ("backupstoragelocations", "BackupStorageLocation"),
                ("schedules", "Schedule"),
                ("backups", "Backup"),
                ("podvolumebackups", "PodVolumeBackup"),
            ]
            .into_iter()
            .map(|(r, k)| ServedResource::readable("velero.io", "v1", r, k, true))
            .collect(),
            namespace_lifecycle: true,
            ..State::default()
        });
        cluster.update(|s| crate::velero::run_velero(s, "velero"));
        cluster
    }

    async fn applied(app: &Router, base: &str, request: &Value) -> (Value, Value) {
        let (status, planned) = send(app, "POST", &format!("{base}/plan"), Some(request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, done) = send(
            app,
            "POST",
            &format!("{base}/apply"),
            Some(&if base.starts_with("/api/v1/projects/") {
                apply_body(&request["changes"], &planned)
            } else {
                json!({"request": request, "writes": planned["writes"]})
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{done}");
        (planned, done)
    }

    /// The YAML a plan shows, which never holds a key.
    fn shown(planned: &Value) -> String {
        planned["writes"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|w| [&w["beforeYaml"], &w["afterYaml"]])
            .filter_map(Value::as_str)
            .collect()
    }

    pub(crate) fn destination() -> Value {
        json!({"op": "save", "name": "r2", "endpoint": "https://r2.example.com/",
            "bucket": "backups", "region": "auto", "prefix": "/prod/",
            "accessKeyId": "AKIA1", "secretAccessKey": SECRET_KEY})
    }

    pub(crate) async fn register(app: &Router) {
        let request = destination();
        let (planned, done) = applied(app, BASE, &request).await;
        assert!(!shown(&planned).contains(SECRET_KEY), "{planned}");
        assert_eq!(
            done["written"],
            json!([
                "Namespace/zeabur-s3-destinations",
                "ConfigMap/r2",
                "Secret/r2"
            ])
        );
    }

    pub(crate) fn copy(name: &str) -> Value {
        json!({"changes": [{"op": "copyS3Keys", "destination": "r2",
            "object": {"apiVersion": "v1", "kind": "Secret", "metadata": {"name": name},
                       "type": "Opaque", "stringData": {"RESTIC_PASSWORD": "pw"}},
            "accessKeyId": "ACCESS_KEY_ID", "secretAccessKey": "ACCESS_SECRET_KEY"}]})
    }

    #[tokio::test]
    async fn a_destination_is_registered_listed_without_keys_and_removed() {
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        let (status, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert!(!found.to_string().contains(SECRET_KEY), "{found}");
        let item = &found["destinations"]["items"][0];
        assert_eq!(
            (&item["name"], &item["endpoint"], &item["prefix"]),
            (
                &json!("r2"),
                &json!("https://r2.example.com"),
                &json!("prod")
            )
        );
        assert_eq!(found["canUseKeys"], json!({"allowed": true}));

        let request = json!({"op": "save", "name": "r2", "endpoint": "https://r2.example.com",
            "bucket": "backups-2"});
        let (planned, _) = applied(&app, BASE, &request).await;
        assert_eq!(planned["writes"].as_array().unwrap().len(), 1, "{planned}");
        let (_, done) = applied(&app, BASE, &json!({"op": "remove", "name": "r2"})).await;
        assert_eq!(done["written"], json!(["ConfigMap/r2", "Secret/r2"]));
    }

    /// The name of a destination can belong to a Secret that is not its own.
    #[tokio::test]
    async fn a_secret_of_the_same_name_is_neither_deleted_nor_changed() {
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        cluster.update(|s| {
            let secret = s
                .objects
                .get_mut(NAMESPACE)
                .and_then(|o| o.secrets.first_mut())
                .unwrap();
            secret.secret.metadata.labels = None;
        });
        let (status, problem) =
            send(&app, "POST", &format!("{BASE}/plan"), Some(&destination())).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        let (_, done) = applied(&app, BASE, &json!({"op": "remove", "name": "r2"})).await;
        assert_eq!(done["written"], json!(["ConfigMap/r2"]));
    }

    #[tokio::test]
    async fn the_first_destination_creates_its_namespace_before_the_objects_in_it() {
        let cluster = cluster();
        let has_namespace = |s: &State| {
            s.namespaces
                .iter()
                .any(|n| n.metadata.name.as_deref() == Some(NAMESPACE))
        };
        assert_eq!(cluster.inspect(has_namespace), Some(false));
        let app = app(&cluster);
        register(&app).await;
        let written: Vec<(String, String)> = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .map(|w| (w.target.resource.kind.clone(), w.target.namespace.clone()))
                    .collect()
            })
            .unwrap();
        assert_eq!(
            written,
            [
                ("Namespace".to_owned(), String::new()),
                ("ConfigMap".to_owned(), NAMESPACE.to_owned()),
                ("Secret".to_owned(), NAMESPACE.to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn a_refused_first_destination_names_every_object_already_written() {
        let namespace = format!("Namespace {NAMESPACE}");
        for (resource, written) in [
            ("configmaps", vec![namespace.as_str()]),
            ("secrets", vec![namespace.as_str(), "ConfigMap r2"]),
        ] {
            let cluster = cluster();
            let app = app(&cluster);
            let request = destination();
            let (status, planned) =
                send(&app, "POST", &format!("{BASE}/plan"), Some(&request)).await;
            assert_eq!(status, StatusCode::OK, "{planned}");
            cluster.update(|s| {
                let refusal = Status::new(403, "Forbidden", "exceeded quota: count");
                if resource == "configmaps" {
                    s.admission_refusals
                        .insert("ConfigMap/r2".to_owned(), refusal);
                } else {
                    s.write_refusals.insert("Secret/r2".to_owned(), refusal);
                }
            });
            let (status, problem) = send(
                &app,
                "POST",
                &format!("{BASE}/apply"),
                Some(&json!({"request": request, "writes": planned["writes"]})),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
            assert_eq!(problem["denied"]["resource"], resource, "{problem}");
            assert!(!problem.to_string().contains(SECRET_KEY));
            let done = cluster
                .inspect(|s| {
                    s.writes
                        .iter()
                        .map(|w| format!("{} {}", w.target.resource.kind, w.target.name))
                        .collect::<Vec<_>>()
                })
                .unwrap();
            assert_eq!(done, written);
            let detail = problem["detail"].as_str().unwrap();
            let expected = format!("{}.", written.join(", "))
                .replace("ConfigMap r2", &format!("ConfigMap r2 in {NAMESPACE}"));
            assert_eq!(
                detail
                    .split_once("Already written: ")
                    .map(|(_, names)| names),
                Some(expected.as_str()),
                "{problem}"
            );
        }
    }

    #[tokio::test]
    async fn a_project_plan_copies_the_keys_and_names_the_source() {
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        let (planned, _) = applied(&app, "/api/v1/projects/shop", &copy("db-backups-s3")).await;
        assert!(!planned.to_string().contains(SECRET_KEY), "{planned}");
        let values = cluster
            .inspect(|s| s.secret_values["shop/db-backups-s3"].clone())
            .unwrap();
        let text = |key: &str| String::from_utf8(values[key].clone()).unwrap();
        assert_eq!(
            (
                text("ACCESS_KEY_ID"),
                text("ACCESS_SECRET_KEY"),
                text("RESTIC_PASSWORD")
            ),
            ("AKIA1".to_owned(), SECRET_KEY.to_owned(), "pw".to_owned())
        );
        let (status, backups) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{backups}");
        assert_eq!(backups["keysFrom"], json!({"db-backups-s3": "r2"}));
    }

    /// Stopped backups leave their Secret, whose password opens the backups taken.
    #[tokio::test]
    async fn backups_set_up_again_keep_the_password_of_the_earlier_ones() {
        let destination = json!({"type": "destination", "name": "r2"});
        let typed = json!({"type": "typed", "accessKey": "id", "secretKey": "key"});
        for keys in [
            [&destination, &destination],
            [&destination, &typed],
            [&typed, &destination],
            [&typed, &typed],
        ] {
            let cluster = cluster();
            let app = app(&cluster);
            register(&app).await;
            let mut passwords = Vec::new();
            for keys in keys {
                let form = json!({"endpoint": "https://s3.test/", "bucket": "backups", "path": "",
                    "region": "eu", "keys": keys,
                    "time": {"weekly": false, "day": 0, "minute": 180},
                    "keepDays": 7, "keepLast": 3, "keepWeekly": 4, "as": {"type": "root"}});
                let url = "/api/v1/projects/shop/volumes/data/backups/plan";
                let (status, draft) = send(&app, "POST", url, Some(&form)).await;
                assert_eq!(status, StatusCode::OK, "{draft}");
                let secret = json!({"changes": [draft["changes"][0]]});
                applied(&app, "/api/v1/projects/shop", &secret).await;
                let stored = cluster
                    .inspect(|s| s.secret_values["shop/data-backup"].clone())
                    .unwrap();
                let id: &[u8] = if keys == &typed { b"id" } else { b"AKIA1" };
                assert_eq!(stored["AWS_ACCESS_KEY_ID"], id);
                passwords.push(stored["RESTIC_PASSWORD"].clone());
            }
            assert_eq!(passwords[0], passwords[1], "{keys:?}");
        }
    }

    #[tokio::test]
    async fn copying_into_a_secret_that_exists_replaces_its_keys_and_keeps_the_rest() {
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        let typed = json!({"changes": [{"op": "create", "object": {"apiVersion": "v1",
            "kind": "Secret", "metadata": {"name": "db-backups-s3"}, "type": "Opaque",
            "stringData": {"ACCESS_KEY_ID": "old", "ACCESS_SECRET_KEY": "old-secret",
                           "REGION": "eu-west-1"}}}]});
        applied(&app, "/api/v1/projects/shop", &typed).await;
        let (planned, _) = applied(&app, "/api/v1/projects/shop", &copy("db-backups-s3")).await;
        assert!(!planned.to_string().contains(SECRET_KEY), "{planned}");
        let patch = last_merge_patch(&cluster);
        let mut patch = patch;
        for pinned in ["uid", "resourceVersion"] {
            let value = patch["metadata"].as_object_mut().unwrap().remove(pinned);
            assert!(value.is_some_and(|value| value.is_string()), "{pinned}");
        }
        assert_eq!(
            patch,
            json!({"stringData": {"ACCESS_KEY_ID": "AKIA1", "ACCESS_SECRET_KEY": SECRET_KEY,
                                  "RESTIC_PASSWORD": "pw"},
                   "metadata": {"labels": {"zeabur.com/s3-destination": "r2"},
                                "annotations": {"zeabur.com/s3-destination-keys":
                                                "ACCESS_KEY_ID,ACCESS_SECRET_KEY"}}})
        );
        let region = cluster
            .inspect(|s| s.secret_values["shop/db-backups-s3"]["REGION"].clone())
            .unwrap();
        assert_eq!(region, b"eu-west-1");
    }

    #[tokio::test]
    async fn someone_who_may_not_read_the_keys_is_refused_with_the_read_named() {
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        cluster.update(|s| {
            s.forbidden_namespaces.insert(NAMESPACE.to_owned());
        });
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&copy("db-backups-s3")),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["denied"]["resource"], "secrets");
        assert_eq!(problem["denied"]["namespace"], NAMESPACE);
    }

    #[tokio::test]
    async fn a_velero_location_takes_the_keys_of_a_destination() {
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        let request = json!({"op": "location", "bucket": "backups", "prefix": "velero",
            "endpoint": "https://r2.example.com", "destination": "r2"});
        let (planned, _) = applied(&app, "/api/v1/cluster/backups", &request).await;
        assert!(!planned.to_string().contains(SECRET_KEY), "{planned}");
        let keys = cluster
            .inspect(|s| s.secret_values["velero/zeabur-backup-credentials"]["cloud"].clone())
            .unwrap();
        assert!(String::from_utf8(keys).unwrap().contains(SECRET_KEY));
        let (_, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(found["keysFrom"], "r2", "{found}");
    }

    #[tokio::test]
    async fn a_velero_location_writes_the_keys_the_destination_has_at_apply() {
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        let request = json!({"op": "location", "bucket": "backups", "prefix": "velero",
            "endpoint": "https://r2.example.com", "destination": "r2"});
        let base = "/api/v1/cluster/backups";
        let (status, planned) = send(&app, "POST", &format!("{base}/plan"), Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        applied(&app, BASE, &rotate()).await;
        let body = json!({"request": request, "writes": planned["writes"]});
        let (status, done) = send(&app, "POST", &format!("{base}/apply"), Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{done}");
        let keys = cluster
            .inspect(|s| s.secret_values["velero/zeabur-backup-credentials"]["cloud"].clone())
            .unwrap();
        assert!(String::from_utf8(keys).unwrap().contains("rotated-secret"));
    }

    #[tokio::test]
    async fn a_velero_location_trusts_the_ca_of_its_destination_until_it_has_none() {
        const CA: &str =
            "-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIUQ\n-----END CERTIFICATE-----";
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        let save = |ca: &str| {
            json!({"op": "save", "name": "r2", "endpoint": "https://minio.lan",
                "bucket": "backups", "caCert": ca})
        };
        let (status, problem) =
            send(&app, "POST", &format!("{BASE}/plan"), Some(&save("pem"))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        applied(&app, BASE, &save(CA)).await;
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(found["destinations"]["items"][0]["caCert"], CA);

        let location = json!({"op": "location", "bucket": "backups",
            "endpoint": "https://minio.lan", "destination": "r2"});
        let backups = "/api/v1/cluster/backups";
        let (_, done) = applied(&app, backups, &location).await;
        assert!(
            done["written"]
                .to_string()
                .contains("Secret/zeabur-backup-ca"),
            "{done}"
        );
        let ca = cluster
            .inspect(|s| s.secret_values["velero/zeabur-backup-ca"]["ca.crt"].clone())
            .unwrap();
        assert_eq!(String::from_utf8(ca).unwrap(), CA);
        let (_, found) = send(&app, "GET", backups, None).await;
        assert_eq!(
            found["locations"]["items"][0]["caCertRef"], "zeabur-backup-ca",
            "{found}"
        );

        applied(&app, BASE, &save("")).await;
        applied(&app, backups, &location).await;
        let (_, found) = send(&app, "GET", backups, None).await;
        assert!(
            found["locations"]["items"][0].get("caCertRef").is_none(),
            "{found}"
        );
    }

    #[tokio::test]
    async fn a_velero_location_writes_the_destination_ca_its_plan_showed() {
        const CA: &str =
            "-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIUQ\n-----END CERTIFICATE-----";
        const OTHER: &str =
            "-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIUR\n-----END CERTIFICATE-----";
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        let save = |ca: &str| {
            json!({"op": "save", "name": "r2", "endpoint": "https://minio.lan",
                "bucket": "backups", "caCert": ca})
        };
        applied(&app, BASE, &save(CA)).await;
        let location = json!({"op": "location", "bucket": "backups",
            "endpoint": "https://minio.lan", "destination": "r2"});
        let backups = "/api/v1/cluster/backups";
        let (status, planned) =
            send(&app, "POST", &format!("{backups}/plan"), Some(&location)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        applied(&app, BASE, &save(OTHER)).await;

        let (status, done) = send(
            &app,
            "POST",
            &format!("{backups}/apply"),
            Some(&json!({"request": location, "writes": planned["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{done}");
        let ca = cluster
            .inspect(|s| s.secret_values["velero/zeabur-backup-ca"]["ca.crt"].clone())
            .unwrap();
        assert_eq!(String::from_utf8(ca).unwrap(), CA);
    }

    #[tokio::test]
    async fn a_velero_location_from_keys_refuses_what_is_not_a_certificate() {
        let cluster = cluster();
        let app = app(&cluster);
        let request = json!({"op": "location", "bucket": "backups",
            "endpoint": "https://minio.lan", "accessKeyId": "AKIA1",
            "secretAccessKey": SECRET_KEY, "caCert": "-----BEGIN PRIVATE KEY-----"});
        let (status, problem) =
            send(&app, "POST", "/api/v1/cluster/backups/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    }

    async fn copied_twice(app: &Router) {
        register(app).await;
        applied(app, "/api/v1/projects/shop", &copy("db-backups-s3")).await;
        let request = json!({"op": "location", "bucket": "backups", "prefix": "velero",
            "endpoint": "https://r2.example.com", "destination": "r2"});
        applied(app, "/api/v1/cluster/backups", &request).await;
    }

    fn rotate() -> Value {
        json!({"op": "save", "name": "r2", "endpoint": "https://r2.example.com",
            "bucket": "backups", "accessKeyId": "AKIA2", "secretAccessKey": "rotated-secret"})
    }

    #[tokio::test]
    async fn new_keys_reach_every_copy() {
        let cluster = cluster();
        let app = app(&cluster);
        copied_twice(&app).await;
        let (planned, _) = applied(&app, BASE, &rotate()).await;
        assert!(!shown(&planned).contains("rotated-secret"), "{planned}");
        assert_eq!(planned["keptCopies"], json!([]), "{planned}");
        let copies: Vec<(&str, &str, bool)> = planned["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| {
                let namespace = w["target"]["namespace"].as_str().unwrap();
                (
                    w["target"]["kind"].as_str().unwrap(),
                    namespace,
                    namespace != NAMESPACE,
                )
            })
            .filter(|(kind, ..)| *kind == "Secret")
            .collect();
        assert!(copies.contains(&("Secret", NAMESPACE, false)), "{planned}");
        assert!(copies.contains(&("Secret", "shop", true)), "{planned}");
        assert!(copies.contains(&("Secret", "velero", true)), "{planned}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let written = |namespace: &str, name: &str| {
            writes
                .iter()
                .rev()
                .find(|w| {
                    (w.target.namespace.as_str(), w.target.name.as_str()) == (namespace, name)
                })
                .and_then(|w| {
                    let WriteBody::JsonPatch(ops) = &w.body else {
                        return None;
                    };
                    let set = ops.iter().find(|op| op.path() == "/stringData")?;
                    Some(json!(set)["value"].clone())
                })
                .unwrap()
        };
        assert_eq!(
            written("shop", "db-backups-s3"),
            json!({"ACCESS_KEY_ID": "AKIA2", "ACCESS_SECRET_KEY": "rotated-secret"})
        );
        let file = written("velero", "zeabur-backup-credentials");
        assert!(
            file["cloud"]
                .as_str()
                .unwrap()
                .contains("aws_access_key_id=AKIA2")
        );
    }

    #[tokio::test]
    async fn typing_other_keys_into_a_copy_keeps_a_rotation_from_replacing_them() {
        let cluster = cluster();
        let app = app(&cluster);
        copied_twice(&app).await;
        let typed = json!({"changes": [{"op": "data", "kind": "Secret",
            "name": "db-backups-s3", "changes": [
                {"op": "set", "key": "ACCESS_KEY_ID", "value": "mine"},
                {"op": "set", "key": "ACCESS_SECRET_KEY", "value": "my-secret"}]}]});
        applied(&app, "/api/v1/projects/shop", &typed).await;
        let operations = last_patch(&cluster);
        assert_eq!(
            operations.get(2..),
            Some(
                &[
                    zeabur_plan::json::add(
                        "/stringData",
                        json!({"ACCESS_KEY_ID": "mine", "ACCESS_SECRET_KEY": "my-secret"})
                    ),
                    zeabur_plan::json::remove(
                        "/metadata/annotations/zeabur.com~1s3-destination-keys"
                    ),
                    zeabur_plan::json::remove("/metadata/labels/zeabur.com~1s3-destination"),
                ][..]
            ),
            "{operations:?}"
        );
    }

    #[tokio::test]
    async fn typing_into_a_copy_plans_without_the_values_of_its_other_keys() {
        let cluster = cluster();
        let app = app(&cluster);
        copied_twice(&app).await;
        let typed = json!({"changes": [{"op": "data", "kind": "Secret",
            "name": "db-backups-s3", "changes": [
                {"op": "set", "key": "ACCESS_KEY_ID", "value": "mine"}]}]});
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&typed)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let text = planned.to_string();
        let encoded = |value: &str| base64::engine::general_purpose::STANDARD.encode(value);
        for value in [SECRET_KEY, "pw"] {
            assert!(!text.contains(&encoded(value)), "{value} leaked: {planned}");
        }
        assert!(!text.contains(SECRET_KEY), "{planned}");
        let after = &planned["objects"][0]["after"];
        assert_eq!(after["metadata"]["labels"], json!({}), "{planned}");
        assert_eq!(
            after["data"],
            json!({"ACCESS_KEY_ID": "(hidden)", "ACCESS_SECRET_KEY": "(hidden)",
                   "RESTIC_PASSWORD": "(hidden)"}),
            "{planned}"
        );
        assert!(after.get("stringData").is_none(), "{planned}");
        let data_changes: Vec<&str> = planned["objects"][0]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["path"].as_str())
            .filter(|p| p.starts_with("data."))
            .collect();
        assert_eq!(data_changes, ["data.ACCESS_KEY_ID"], "{planned}");
    }

    #[tokio::test]
    async fn typing_into_a_secret_that_cannot_be_read_is_refused_with_the_read_named() {
        let cluster = cluster();
        let app = app(&cluster);
        copied_twice(&app).await;
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let typed = json!({"changes": [{"op": "data", "kind": "Secret",
            "name": "db-backups-s3", "changes": [
                {"op": "set", "key": "ACCESS_KEY_ID", "value": "mine"}]}]});
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&typed)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["denied"]["verb"], "list", "{problem}");
        assert_eq!(problem["denied"]["resource"], "secrets", "{problem}");
        assert_eq!(problem["denied"]["namespace"], "shop", "{problem}");
    }

    fn last_merge_patch(cluster: &MemoryCluster) -> Value {
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let Some(WriteBody::MergePatch(patch)) = writes.last().map(|w| &w.body) else {
            panic!("no merge patch of the Secret: {writes:?}");
        };
        patch.clone()
    }

    fn last_patch(cluster: &MemoryCluster) -> Vec<PatchOperation> {
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let Some(WriteBody::JsonPatch(operations)) = writes.last().map(|w| &w.body) else {
            panic!("no patch of the Secret: {writes:?}");
        };
        operations.clone()
    }

    /// A copy is the only change of its Secret in a plan, in either order: a key typed beside
    /// it, the same key or another, and a second copy are refused.
    #[tokio::test]
    async fn a_copy_beside_another_change_of_its_secret_is_refused() {
        let cluster = cluster();
        let app = app(&cluster);
        register(&app).await;
        applied(&app, "/api/v1/projects/shop", &copy("db-backups-s3")).await;
        let typed = |key: &str| {
            json!({"op": "data", "kind": "Secret", "name": "db-backups-s3",
                "changes": [{"op": "set", "key": key, "value": "mine"}]})
        };
        let copied = copy("db-backups-s3")["changes"][0].clone();
        let mut other = copied.clone();
        other["accessKeyId"] = json!("OTHER_KEY_ID");
        other["secretAccessKey"] = json!("OTHER_SECRET_KEY");
        for changes in [
            json!([copied.clone(), typed("ACCESS_KEY_ID")]),
            json!([typed("ACCESS_KEY_ID"), copied.clone()]),
            json!([copied.clone(), typed("REGION")]),
            json!([typed("REGION"), copied.clone()]),
            json!([copied, other]),
        ] {
            let (status, problem) = send(
                &app,
                "POST",
                "/api/v1/projects/shop/plan",
                Some(&json!({"changes": changes})),
            )
            .await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
            assert!(
                problem["detail"]
                    .as_str()
                    .unwrap()
                    .contains("the only change of Secret db-backups-s3"),
                "{problem}"
            );
        }
    }

    #[tokio::test]
    async fn a_plan_names_the_copies_it_cannot_change() {
        let cluster = cluster();
        let app = app(&cluster);
        copied_twice(&app).await;
        cluster.update(|s| {
            s.forbidden_namespaces.insert("velero".to_owned());
        });
        let (status, planned) = send(&app, "POST", &format!("{BASE}/plan"), Some(&rotate())).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(
            planned["keptCopies"],
            json!([{"namespace": "velero", "name": "zeabur-backup-credentials",
                    "reason": "denied"}])
        );
        cluster.update(|s| {
            s.forbidden_resources.insert("secrets".to_owned());
        });
        let (_, planned) = send(&app, "POST", &format!("{BASE}/plan"), Some(&rotate())).await;
        assert_eq!(planned["copiesUnknown"], true, "{planned}");
    }
}
