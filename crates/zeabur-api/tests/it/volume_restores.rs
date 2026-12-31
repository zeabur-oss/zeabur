//! Restoring a volume from its K8up backups: only the snapshots of the claim are listed, each with
//! where it is, and a restore carries the backup's backend and Pod security and is owned by the
//! claim. It goes into a new claim like the claim, or into the claim itself when a StatefulSet's
//! claim template made it and nothing uses it.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, SecretSummary, ServedResource};

    use crate::common::{app, send};

    #[tokio::test]
    async fn disks_share_lists_but_only_offer_their_own_snapshots() {
        let cluster = k8up(vec![
            schedule("http://seaweedfs:8333"),
            snapshot(
                "aaaaaaaa1111",
                "2026-10-24T03:00:00Z",
                "s3:http://seaweedfs:8333/backups/shop/data",
                "/data/data",
            ),
        ]);
        let rec = zeabur_kube::recording::Recording::new(cluster.clone());
        let api = crate::support::TestApi::new(&rec).router();
        let (status, found) = send(
            &api,
            "GET",
            "/api/v1/projects/shop/volume-restores?claims=data,other",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{found}");
        for call in [
            "list_objects schedules.k8up.io shop",
            "list_objects snapshots.k8up.io shop",
            "list_objects restores.k8up.io shop",
            "list statefulsets.apps shop",
        ] {
            assert_eq!(rec.tally().get(call), Some(&1), "{call}");
        }
        assert_eq!(
            found["items"][0]["read"]["snapshots"][0]["id"], "aaaaaaaa1111",
            "{found}"
        );
        assert_eq!(found["items"][1]["read"]["snapshots"], json!([]));
        for item in found["items"].as_array().unwrap() {
            let claim = item["claim"].as_str().unwrap();
            let (_, one) = send(
                &app(&cluster),
                "GET",
                &format!("/api/v1/projects/shop/volumes/{claim}/restores"),
                None,
            )
            .await;
            assert_eq!(item["read"], one);
        }
    }

    const SECRET_KEY: &str = "restic-bucket-secret";

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    pub(crate) fn schedule(endpoint: &str) -> DynamicObject {
        object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "data-backup", "namespace": "shop"},
            "spec": {
                "backend": {
                    "repoPasswordSecretRef": {"name": "data-backup", "key": "RESTIC_PASSWORD"},
                    "s3": {"endpoint": endpoint, "bucket": "backups/shop/data",
                           "accessKeyIDSecretRef": {"name": "data-backup", "key": "AWS_ACCESS_KEY_ID"},
                           "secretAccessKeySecretRef": {"name": "data-backup", "key": "AWS_SECRET_ACCESS_KEY"}}
                },
                "podSecurityContext": {"runAsUser": 1000, "fsGroup": 1000},
                "backup": {"schedule": "0 3 * * *",
                           "labelSelectors": [{"matchLabels": {"zeabur.com/backup-volume": "data"}}]}
            }
        }))
    }

    pub(crate) fn snapshot(id: &str, date: &str, repository: &str, path: &str) -> DynamicObject {
        object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Snapshot",
            "metadata": {"name": id.get(..8).unwrap(), "namespace": "shop"},
            "spec": {"id": id, "date": date, "paths": [path], "repository": repository}
        }))
    }

    fn restore(name: &str, method: &Value, reason: &str) -> DynamicObject {
        object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Restore",
            "metadata": {"name": name, "namespace": "shop", "uid":"restore-id",
                         "labels": {"zeabur.com/backup-volume": "data"},
                         "creationTimestamp": "2026-10-25T04:00:00Z"},
            "spec": {"snapshot": "aaaaaaaa1111", "restoreMethod": method},
            "status": {"conditions": [{"type": "Completed", "status": "True", "reason": reason, "message": "done",
                                       "lastTransitionTime": "2026-10-25T04:01:00Z"}]}
        }))
    }

    pub(crate) fn k8up(dynamic: Vec<DynamicObject>) -> MemoryCluster {
        let served = [
            ("schedules", "Schedule"),
            ("backups", "Backup"),
            ("snapshots", "Snapshot"),
            ("restores", "Restore"),
            ("podconfigs", "PodConfig"),
        ]
        .into_iter()
        .map(|(resource, kind)| ServedResource::readable("k8up.io", "v1", resource, kind, true))
        .collect();
        let cluster = MemoryCluster::new(State {
            served,
            dynamic,
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![serde_json::from_value(json!({
                        "metadata": {"name": "web", "namespace": "shop"},
                        "spec": {"replicas": 3, "selector": {"matchLabels": {"app": "web"}},
                                 "template": {"metadata": {"labels": {"app": "web"}},
                                              "spec": {"containers": [{"name": "app", "image": "web"}]}}}
                    }))
                    .unwrap()],
                    persistent_volume_claims: vec![serde_json::from_value(json!({
                        "metadata": {"name": "data", "namespace": "shop", "uid": "uid-data"},
                        "spec": {"accessModes": ["ReadWriteOnce"], "storageClassName": "fast",
                                 "resources": {"requests": {"storage": "5Gi"}}}
                    }))
                    .unwrap()],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        });
        cluster.update(|s| {
            s.secret_values.insert(
                "shop/data-backup".to_owned(),
                [
                    ("AWS_ACCESS_KEY_ID".to_owned(), b"restic-bucket".to_vec()),
                    (
                        "AWS_SECRET_ACCESS_KEY".to_owned(),
                        SECRET_KEY.as_bytes().to_vec(),
                    ),
                ]
                .into(),
            );
        });
        cluster
    }

    #[tokio::test]
    async fn completed_folder_restores_report_the_last_attempt_as_the_reader() {
        let cluster = k8up(vec![restore(
            "copy",
            &json!({"folder":{"claimName":"new"}}),
            "Succeeded",
        )]);
        let read = async || {
            let (status, body) = send(
                &app(&cluster),
                "GET",
                "/api/v1/projects/shop/volumes/data/restores",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body["restores"][0].clone()
        };
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.jobs.push(serde_json::from_value(json!({
                "metadata":{"name":"restore-copy","uid":"job-id","ownerReferences":[
                    {"apiVersion":"k8up.io/v1","kind":"Restore","name":"copy","uid":"restore-id","controller":true}]}
            })).unwrap());
            for (name, uid, time, phase) in [
                ("retry", "job-id", "04:00:30", "Succeeded"),
                ("first", "job-id", "04:00:00", "Failed"),
                ("other", "old-job", "04:00:50", "Succeeded"),
                ("active", "job-id", "04:00:55", "Running"),
            ] {
                objects.pods.push(serde_json::from_value(json!({
                    "metadata":{"name":name,"creationTimestamp":format!("2026-10-25T{time}Z"),
                        "labels":{"batch.kubernetes.io/job-name":"restore-copy"},
                        "ownerReferences":[{"apiVersion":"batch/v1","kind":"Job","name":"restore-copy","uid":uid,"controller":true}]},
                    "status":{"phase":phase}
                })).unwrap());
            }
            s.logs.insert("shop/retry".into(),"Summary: Restored 12 files/dirs (3.100 KiB) in 0:01\n".into());
        });
        assert_eq!(read().await["outcome"], "succeeded");
        cluster.update(|s| s.dynamic[0].metadata.uid = Some("replacement".into()));
        assert_eq!(read().await["outcome"], "unknown");
        cluster.update(|s| s.dynamic[0].metadata.uid = Some("restore-id".into()));
        cluster.update(|s| {
            s.logs.insert(
                "shop/retry".into(),
                "Fatal: wrong password or no key found\n".into(),
            );
        });
        let (_, batch) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/volume-restores?claims=data,other",
            None,
        )
        .await;
        let failed = &batch["items"][0]["read"]["restores"][0];
        assert_eq!(failed["outcome"], "failed");
        assert_eq!(failed["message"], "wrong password or no key found");
        let long_log = |end: &str| {
            cluster.update(|s| {
                s.logs.insert(
                    "shop/retry".into(),
                    format!("{}\n{end}", "x".repeat(64 * 1024)),
                );
            });
        };
        long_log("Fatal: no space left on device\n");
        assert_eq!(read().await["outcome"], "failed");
        long_log("Summary: Restored 1 files/dirs (3 B) in 0:01\n");
        assert_eq!(read().await["outcome"], "unknown");
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("pods/log".into());
        });
        let denied = read().await;
        assert_eq!(denied["outcome"], "unknown");
        assert_eq!(denied["logError"]["code"], 403);
        assert_eq!(denied["logError"]["denied"]["resource"], "pods/log");
        cluster.update(|s| s.objects.get_mut("shop").unwrap().pods.clear());
        let gone = read().await;
        assert_eq!(gone["outcome"], "unknown");
        assert_eq!(gone["logError"]["code"], 404);
    }

    #[tokio::test]
    async fn a_refused_snapshot_listing_keeps_the_schedule_and_restore() {
        let cluster = k8up(vec![
            schedule("https://s3.test"),
            restore("copy", &json!({"folder":{"claimName":"new"}}), "Succeeded"),
        ]);
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("snapshots.k8up.io".into());
        });
        let (_, body) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/volumes/data/restores",
            None,
        )
        .await;
        assert_eq!(body["schedule"], "data-backup", "{body}");
        assert_eq!(body["restores"][0]["outcome"], "unknown");
        assert_eq!(body["error"]["code"], 403);
    }

    #[tokio::test]
    async fn only_the_claims_own_snapshots_are_offered_and_a_restore_runs_like_its_backups() {
        let endpoint = "http://seaweedfs:8333";
        let repository = format!("s3:{endpoint}/backups/shop/data");
        let cluster = k8up(vec![
            schedule(endpoint),
            snapshot(
                "aaaaaaaa1111",
                "2026-10-24T03:00:00Z",
                &repository,
                "/data/data",
            ),
            snapshot(
                "bbbbbbbb2222",
                "2026-10-25T03:00:00Z",
                &repository,
                "/data/data",
            ),
            // Another claim, and another repository.
            snapshot(
                "cccccccc3333",
                "2026-10-25T03:00:00Z",
                &repository,
                "/data/cache",
            ),
            snapshot(
                "dddddddd4444",
                "2026-10-25T03:00:00Z",
                "s3:http://old/backups",
                "/data/data",
            ),
            restore(
                "data-into-copy",
                &json!({"folder": {"claimName": "data-restored"}}),
                "Failed",
            ),
        ]);
        let app = app(&cluster);
        let (status, body) = send(
            &app,
            "GET",
            "/api/v1/projects/shop/volumes/data/restores",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let mut listed: Vec<(&str, &str, &Value)> = body["snapshots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                let of = |key: &str| s[key].as_str().unwrap();
                (of("id"), of("repository"), &s["elsewhere"])
            })
            .collect();
        listed.sort_unstable_by_key(|(id, ..)| *id);
        assert_eq!(
            listed,
            [
                ("aaaaaaaa1111", repository.as_str(), &Value::Null),
                ("bbbbbbbb2222", repository.as_str(), &Value::Null),
                ("dddddddd4444", "s3:http://old/backups", &json!(true)),
            ]
        );
        assert_eq!(body["schedule"], "data-backup");
        assert_eq!(body.get("overClaim"), None);

        let form =
            json!({"snapshot": "dddddddd4444", "into": {"type": "newClaim", "name": "data-copy"}});
        let (status, refused) = draft(&cluster, &form).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        let detail = refused["detail"].as_str().unwrap();
        assert!(detail.contains("s3:http://old/backups"), "{detail}");
        assert_eq!(body["restores"][0]["into"], "data-restored");
        assert_eq!(body["restores"][0]["outcome"], "failed");
        assert!(!body.to_string().contains(SECRET_KEY));
    }

    #[tokio::test]
    async fn a_claim_without_a_schedule_names_where_its_backups_are_and_the_secret_of_their_keys() {
        let repository = "s3:http://seaweedfs:8333/backups/shop/data";
        let taken = "2026-10-24T03:00:00Z";
        let earlier = "s3:http://old/backups";
        let cluster = k8up(vec![
            snapshot("aaaaaaaa1111", taken, repository, "/data/data"),
            snapshot(
                "bbbbbbbb2222",
                "2026-10-01T03:00:00Z",
                earlier,
                "/data/data",
            ),
        ]);
        let read = async |cluster: &MemoryCluster| {
            let url = "/api/v1/projects/shop/volumes/data/restores";
            let (status, body) = send(&app(cluster), "GET", url, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert!(!body.to_string().contains(SECRET_KEY));
            body
        };
        let gone = read(&cluster).await;
        assert_eq!(gone["snapshots"][0]["repository"], repository);
        assert_eq!(gone["snapshots"][0].get("elsewhere"), None);
        assert_eq!(gone["snapshots"][1]["repository"], earlier);
        assert_eq!(gone["snapshots"][1]["elsewhere"], true);
        assert_eq!(
            gone["keys"],
            json!({"secret": "data-backup", "exists": false})
        );

        keep_secret(&cluster, "bm90aGluZw==");
        assert_eq!(read(&cluster).await["keys"]["exists"], true);

        cluster.update(|s| {
            for refused in [&mut s.forbidden_resources, &mut s.forbidden_in_namespaces] {
                refused.insert("secrets".to_owned());
            }
        });
        let refused = read(&cluster).await;
        assert_eq!(refused["keys"], json!({"secret": "data-backup"}));
        assert_eq!(refused["errors"], json!([]));
    }

    /// The Secret that stopping the backups left, with `region` in base64.
    fn keep_secret(cluster: &MemoryCluster, region: &str) {
        cluster.update(|s| {
            let secret = json!({"metadata": {"name": "data-backup", "namespace": "shop"}});
            let secrets = &mut s.objects.get_mut("shop").unwrap().secrets;
            secrets.push(SecretSummary {
                secret: serde_json::from_value(secret).unwrap(),
                key_count: 1,
            });
            let region = [("AWS_DEFAULT_REGION".to_owned(), region.into())];
            s.secret_values
                .insert("shop/data-backup".to_owned(), region.into());
        });
    }

    /// The backups moved and stopped before the first one in the new repository. The keys that are
    /// left are those of the new one.
    #[tokio::test]
    async fn without_a_schedule_only_the_backups_where_they_last_went_can_be_restored() {
        let form = |id: &str| json!({"snapshot": id, "into": {"type": "newClaim", "name": "copy"}});
        let at =
            |id: &str, date: &str, repository: &str| snapshot(id, date, repository, "/data/data");
        let cluster = k8up(vec![
            at(
                "aaaaaaaa1111",
                "2026-10-24T03:00:00Z",
                "s3:https://first.test/backups",
            ),
            at(
                "bbbbbbbb2222",
                "2026-10-01T03:00:00Z",
                "s3:https://second.test/backups",
            ),
        ]);
        keep_secret(&cluster, "eu");
        cluster.update(|s| {
            let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
            claims[0].metadata.annotations = Some(BTreeMap::from([(
                "zeabur.com/backup-repository".to_owned(),
                "s3:https://second.test/backups".to_owned(),
            )]));
        });
        let url = "/api/v1/projects/shop/volumes/data/restores";
        let (_, body) = send(&app(&cluster), "GET", url, None).await;
        assert_eq!(body["snapshots"][0]["elsewhere"], true, "{body}");
        assert_eq!(body["snapshots"][1].get("elsewhere"), None, "{body}");

        let (status, refused) = draft(&cluster, &form("aaaaaaaa1111")).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        let (status, body) = draft(&cluster, &form("bbbbbbbb2222")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn a_restore_without_a_schedule_runs_with_what_stopping_the_backups_left() {
        let of = |repository: &str| {
            snapshot(
                "aaaaaaaa1111",
                "2026-10-24T03:00:00Z",
                repository,
                "/data/data",
            )
        };
        let taken = of("s3:https://s3.test/backups/shop/data");
        let form =
            json!({"snapshot": "aaaaaaaa1111", "into": {"type": "newClaim", "name": "copy"}});

        let gone = k8up(vec![taken.clone()]);
        let (status, refused) = draft(&gone, &form).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        let detail = refused["detail"].as_str().unwrap();
        assert!(detail.contains("Secret data-backup"), "{detail}");

        let pods = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "PodConfig",
            "metadata": {"name": "data-backup", "namespace": "shop"},
            "spec": {"template": {"spec": {"containers": []}}}
        }));
        let as_before = json!({"podConfigRef": {"name": "data-backup"}});
        let as_root = json!({"podSecurityContext": {"runAsUser": 0}});
        for (objects, user) in [
            (vec![taken.clone(), pods], as_before),
            (vec![taken], as_root),
        ] {
            let cluster = k8up(objects);
            keep_secret(&cluster, "ZXU=");
            let (status, body) = draft(&cluster, &form).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let spec = &body["changes"][1]["object"]["spec"];
            let key = |key: &str| json!({"name": "data-backup", "key": key});
            assert_eq!(
                spec["backend"],
                json!({
                    "repoPasswordSecretRef": key("RESTIC_PASSWORD"),
                    "envFrom": [{"secretRef": {"name": "data-backup"}}],
                    "s3": {"endpoint": "https://s3.test", "bucket": "backups/shop/data",
                           "accessKeyIDSecretRef": key("AWS_ACCESS_KEY_ID"),
                           "secretAccessKeySecretRef": key("AWS_SECRET_ACCESS_KEY")}
                })
            );
            for field in ["podConfigRef", "podSecurityContext"] {
                assert_eq!(spec.get(field), user.get(field), "{spec}");
            }
        }

        let other = k8up(vec![of("rest:https://backups.test/shop")]);
        let (status, refused) = draft(&other, &form).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    }

    #[tokio::test]
    async fn a_restored_claim_names_the_one_it_came_from_while_that_is_there() {
        let cluster = k8up(Vec::new());
        cluster.update(|s| {
            let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
            let data = "uid-data";
            for (name, from, uid) in [
                ("copy", "data", data),
                ("orphan", "deleted", "gone"),
                ("copy-of-an-earlier-data", "data", "gone"),
            ] {
                claims.push(
                    serde_json::from_value(json!({
                        "metadata": {"name": name, "namespace": "shop",
                                     "annotations": {"zeabur.com/restored-from": from,
                                                     "zeabur.com/restored-from-uid": uid}},
                        "spec": {}
                    }))
                    .unwrap(),
                );
            }
        });
        let app = app(&cluster);
        for (claim, from) in [
            ("copy", json!("data")),
            ("orphan", Value::Null),
            ("copy-of-an-earlier-data", Value::Null),
            ("data", Value::Null),
        ] {
            let url = format!("/api/v1/projects/shop/volumes/{claim}/restores");
            let (status, body) = send(&app, "GET", &url, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["restoredFrom"], from, "{claim}");
        }
    }

    #[tokio::test]
    async fn an_object_that_does_not_read_is_named_and_the_others_are_still_offered() {
        let endpoint = "http://seaweedfs:8333";
        let repository = format!("s3:{endpoint}/backups/shop/data");
        let mut odd = snapshot(
            "bbbbbbbb2222",
            "2026-10-25T03:00:00Z",
            &repository,
            "/data/data",
        );
        odd.data["spec"]["date"] = json!("yesterday");
        let cluster = k8up(vec![
            schedule(endpoint),
            snapshot(
                "aaaaaaaa1111",
                "2026-10-24T03:00:00Z",
                &repository,
                "/data/data",
            ),
            odd,
        ]);
        let app = app(&cluster);
        let (status, body) = send(
            &app,
            "GET",
            "/api/v1/projects/shop/volumes/data/restores",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["snapshots"][0]["id"], "aaaaaaaa1111");
        assert_eq!(body["snapshots"].as_array().unwrap().len(), 1);
        let odd = &body["errors"][0];
        assert_eq!(odd["reason"], "Invalid");
        assert_eq!(odd["details"]["kind"], "Snapshot");
        assert_eq!(odd["details"]["name"], "bbbbbbbb");
        assert_eq!(odd["details"]["causes"][0]["reason"], "FieldValueInvalid");
        assert_eq!(body["schedule"], "data-backup");
    }

    /// The claim's row in the project's backups.
    async fn coverage(cluster: &MemoryCluster) -> Value {
        let (status, body) =
            send(&app(cluster), "GET", "/api/v1/projects/shop/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["target"] == json!({"kind": "volume", "name": "data"}))
            .unwrap_or_else(|| panic!("no row of data in {body}"))
            .clone()
    }

    #[tokio::test]
    async fn a_claim_is_restorable_only_to_a_snapshot_that_is_there() {
        let endpoint = "http://seaweedfs:8333";
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "data-backup-1", "namespace": "shop"},
            "spec": {"backend": {"s3": {"endpoint": endpoint, "bucket": "backups/shop/data"}}},
            "status": {"conditions": [{"type": "Completed", "status": "True", "reason": "Succeeded",
                "message": "", "lastTransitionTime": "2026-10-26T03:01:00Z"}]}
        }));
        let snapshot = snapshot(
            "aaaaaaaa1111",
            "2026-10-25T03:00:00Z",
            &format!("s3:{endpoint}/backups/shop/data"),
            "/data/data",
        );
        let cluster = |dynamic: Vec<DynamicObject>| {
            let cluster = k8up(dynamic);
            cluster.update(|s| {
                let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
                claims[0].metadata.annotations =
                    Some([("k8up.io/backup".to_owned(), "true".to_owned())].into());
                claims[0].metadata.labels =
                    Some([("zeabur.com/backup-volume".to_owned(), "data".to_owned())].into());
            });
            cluster
        };
        let without = coverage(&cluster(vec![schedule(endpoint), backup.clone()])).await;
        assert_eq!(without["backedUp"], true, "{without}");
        assert_eq!(without["restorableTo"], Value::Null, "{without}");

        let all = cluster(vec![schedule(endpoint), backup, snapshot]);
        let found = coverage(&all).await;
        assert_eq!(found["restorableTo"], "2026-10-25T03:00:00Z", "{found}");
        assert_eq!(found["state"], "ok", "{found}");

        all.update(|s| {
            s.forbidden_resources.insert("snapshots.k8up.io".to_owned());
            s.forbidden_in_namespaces
                .insert("snapshots.k8up.io".to_owned());
        });
        let refused = coverage(&all).await;
        assert_eq!(refused["restorableTo"], Value::Null, "{refused}");
        assert_eq!(refused["state"], "unknown", "{refused}");
        assert_eq!(refused["errors"][0]["reason"], "Forbidden", "{refused}");
    }

    pub(crate) fn with_snapshot() -> MemoryCluster {
        let endpoint = "http://seaweedfs:8333";
        k8up(vec![
            schedule(endpoint),
            snapshot(
                "aaaaaaaa1111",
                "2026-10-24T03:00:00Z",
                &format!("s3:{endpoint}/backups/shop/data"),
                "/data/data",
            ),
        ])
    }

    pub(crate) async fn draft(cluster: &MemoryCluster, form: &Value) -> (StatusCode, Value) {
        send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/volumes/data/restores/plan",
            Some(form),
        )
        .await
    }

    #[tokio::test]
    async fn a_restore_into_a_new_claim_copies_the_claim_and_runs_like_its_backups() {
        let cluster = with_snapshot();
        let (status, body) = draft(
            &cluster,
            &json!({"snapshot": "aaaaaaaa1111", "into": {"type": "newClaim", "name": "data-copy"}}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let claim = &body["changes"][0]["object"];
        assert_eq!(body["changes"][0]["op"], "create");
        assert_eq!(claim["kind"], "PersistentVolumeClaim");
        assert_eq!(claim["metadata"]["name"], "data-copy");
        assert_eq!(
            claim["metadata"]["annotations"],
            json!({"zeabur.com/restored-from": "data",
                   "zeabur.com/restored-from-uid": "uid-data",
                   "zeabur.com/restored-snapshot": "aaaaaaaa1111"})
        );
        assert_eq!(
            claim["spec"],
            json!({"accessModes": ["ReadWriteOnce"], "storageClassName": "fast",
                   "resources": {"requests": {"storage": "5Gi"}}})
        );
        let restore = &body["changes"][1]["object"];
        assert_eq!(restore["kind"], "Restore");
        assert!(
            restore["metadata"]["name"]
                .as_str()
                .unwrap()
                .starts_with("data-restore-")
        );
        assert_eq!(
            restore["metadata"]["labels"]["zeabur.com/backup-volume"],
            "data"
        );
        assert_eq!(restore["spec"]["snapshot"], "aaaaaaaa1111");
        assert_eq!(
            restore["spec"]["restoreMethod"],
            json!({"folder": {"claimName": "data-copy"}})
        );
        assert_eq!(
            restore["spec"]["backend"]["s3"]["bucket"],
            "backups/shop/data"
        );
        assert_eq!(restore["spec"]["podSecurityContext"]["runAsUser"], 1000);
        assert_eq!(restore["spec"].get("delete"), None);
        apply_restore(&cluster, &body, restore, &["data", "data-copy"]).await;
    }

    async fn apply_restore(
        cluster: &MemoryCluster,
        draft: &Value,
        restore: &Value,
        claims: &[&str],
    ) {
        crate::support::planned_and_applied(&app(cluster), "shop", draft["changes"].clone()).await;
        cluster
            .inspect(|s| {
                let names: Vec<_> = s.objects["shop"]
                    .persistent_volume_claims
                    .iter()
                    .map(|c| c.metadata.name.as_deref().unwrap())
                    .collect();
                assert_eq!(names, claims);
                let made = s
                    .dynamic
                    .iter()
                    .find(|o| o.metadata.name.as_deref() == restore["metadata"]["name"].as_str())
                    .unwrap();
                assert_eq!(made.data["spec"], restore["spec"]);
            })
            .unwrap();
    }

    /// The claim that the StatefulSet `db` made for its first pod from its template `files`.
    const OWN: &str = "files-db-0";

    /// `db` with `replicas`, and its claim with a backup.
    fn stateful(replicas: i32) -> MemoryCluster {
        let endpoint = "http://seaweedfs:8333";
        let mut own = schedule(endpoint);
        own.metadata.name = Some(format!("{OWN}-backup"));
        let repository = format!("s3:{endpoint}/backups/shop/data");
        let cluster = k8up(vec![
            own,
            snapshot(
                "aaaaaaaa1111",
                "2026-10-24T03:00:00Z",
                &repository,
                &format!("/data/{OWN}"),
            ),
        ]);
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let claim = &mut objects.persistent_volume_claims[0];
            claim.metadata.name = Some(OWN.to_owned());
            claim.metadata.resource_version = Some("7".to_owned());
            objects.stateful_sets = vec![
                serde_json::from_value(json!({
                    "metadata": {"name": "db", "namespace": "shop", "uid": "u-db", "resourceVersion": "8",
                                 "annotations": {"zeabur.com/replicas": "3"}},
                    "spec": {"replicas": replicas, "serviceName": "db",
                             "selector": {"matchLabels": {"app": "db"}},
                             "template": {"spec": {"containers": [{"name": "db", "image": "db"}]}},
                             "volumeClaimTemplates": [{"metadata": {"name": "files"}, "spec": {}}]}
                }))
                .unwrap(),
            ];
        });
        cluster
    }

    fn volumes(claim: &str) -> Value {
        json!([{"name": "data", "persistentVolumeClaim": {"claimName": claim}}])
    }

    fn add_pod(cluster: &MemoryCluster, metadata: &Value, phase: &str) {
        let pod = json!({
            "metadata": metadata,
            "spec": {"containers": [{"name": "app", "image": "web"}], "volumes": volumes(OWN)},
            "status": {"phase": phase}
        });
        cluster.update(|s| {
            let pods = &mut s.objects.get_mut("shop").unwrap().pods;
            pods.push(serde_json::from_value(pod).unwrap());
        });
    }

    /// The plan of a restore into the claim itself, and what the claim's users are said to be.
    async fn in_place(cluster: &MemoryCluster) -> (StatusCode, Value, Value) {
        let form = json!({"snapshot": "aaaaaaaa1111", "into": {"type": "claim"}});
        let url = format!("/api/v1/projects/shop/volumes/{OWN}");
        let app = app(cluster);
        let (status, body) = send(&app, "POST", &format!("{url}/restores/plan"), Some(&form)).await;
        let (read, users) = send(&app, "GET", &format!("{url}/users"), None).await;
        assert_eq!(read, StatusCode::OK, "{users}");
        (status, body, users)
    }

    async fn reviewed(cluster: &MemoryCluster, draft: &Value) -> Value {
        let changes = &draft["changes"];
        let (status, plan) = send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": changes})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        crate::common::apply_body(changes, &plan)
    }

    #[tokio::test]
    async fn a_reviewed_restore_checks_the_disk_and_its_users_at_apply() {
        for change in [
            "mounted",
            "replaced",
            "edited",
            "started",
            "set replaced",
            "set edited",
            "set gone",
            "disk gone",
            "pods",
            "statefulsets.apps",
            "persistentvolumeclaims",
            "idle",
        ] {
            let cluster = stateful(0);
            let (status, draft, _) = in_place(&cluster).await;
            assert_eq!(status, StatusCode::OK, "{draft}");
            let request = reviewed(&cluster, &draft).await;
            if change == "mounted" {
                add_pod(
                    &cluster,
                    &json!({"name":"writer","namespace":"shop"}),
                    "Running",
                );
            }
            cluster.update(|state| {
                let objects = state.objects.get_mut("shop").unwrap();
                let disk = &mut objects.persistent_volume_claims[0].metadata;
                match change {
                    "replaced" => disk.uid = Some("replacement".to_owned()),
                    "edited" => disk.resource_version = Some("9".to_owned()),
                    "set replaced" => {
                        objects.stateful_sets[0].metadata.uid = Some("other".to_owned());
                    }
                    "set edited" => {
                        objects.stateful_sets[0].metadata.resource_version = Some("9".to_owned());
                    }
                    "set gone" => objects.stateful_sets.clear(),
                    "disk gone" => objects.persistent_volume_claims.clear(),
                    "started" => objects.stateful_sets[0].spec.as_mut().unwrap().replicas = Some(1),
                    "pods" | "statefulsets.apps" | "persistentvolumeclaims" => {
                        state.forbidden_resources.insert(change.to_owned());
                        state.forbidden_in_namespaces.insert(change.to_owned());
                    }
                    _ => {}
                }
            });
            let (status, body) = send(
                &app(&cluster),
                "POST",
                "/api/v1/projects/shop/apply",
                Some(&request),
            )
            .await;
            let saved = cluster
                .inspect(|state| {
                    state
                        .dynamic
                        .iter()
                        .find(|o| {
                            o.metadata.name.as_deref()
                                == draft["changes"][0]["object"]["metadata"]["name"].as_str()
                        })
                        .cloned()
                })
                .unwrap();
            if change == "idle" {
                assert_eq!(status, StatusCode::OK, "{body}");
                assert_eq!(
                    saved.unwrap().data["spec"]["restoreMethod"]["folder"]["claimName"],
                    OWN
                );
            } else {
                assert!(saved.is_none(), "{change}: {body}");
                assert_eq!(status, StatusCode::CONFLICT, "{change}: {body}");
                assert_eq!(body["summary"]["key"], "files.reviewRestore");
                assert_eq!(body["summary"]["params"]["claim"], OWN);
                assert_eq!(body["fixKey"]["key"], "files.reviewRestore.fix");
            }
        }
    }

    #[tokio::test]
    async fn a_stale_restore_stops_the_whole_plan() {
        let cluster = stateful(0);
        let (_, draft, _) = in_place(&cluster).await;
        let other = json!({"op": "create", "object": {
            "apiVersion": "k8up.io/v1", "kind": "Backup", "metadata": {"name": "before-restore"}, "spec": {}
        }});
        let request = reviewed(&cluster, &json!({"changes": [other, draft["changes"][0]]})).await;
        add_pod(
            &cluster,
            &json!({"name": "writer", "namespace": "shop"}),
            "Running",
        );
        let (status, body) = send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&request),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "files.reviewRestore");
        assert!(
            !cluster
                .inspect(|state| state
                    .dynamic
                    .iter()
                    .any(|o| o.metadata.name.as_deref() == Some("before-restore")))
                .unwrap()
        );
    }

    #[tokio::test]
    async fn a_restore_into_an_unused_claim_is_the_restore_alone_and_notes_the_replicas() {
        let cluster = stateful(0);
        add_pod(
            &cluster,
            &json!({"name": "ended", "namespace": "shop"}),
            "Succeeded",
        );
        let (status, body, users) = in_place(&cluster).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(users, json!({"items": [], "errors": []}));
        assert_eq!(body["changes"].as_array().unwrap().len(), 1, "{body}");
        let restore = &body["changes"][0]["object"];
        assert_eq!(restore["kind"], "Restore");
        assert_eq!(
            restore["metadata"]["annotations"]["zeabur.com/replicas"],
            "3"
        );
        assert_eq!(
            restore["spec"]["restoreMethod"],
            json!({"folder": {"claimName": OWN}})
        );
        assert_eq!(restore["spec"]["delete"], true);
        assert_eq!(
            restore["metadata"]["ownerReferences"],
            json!([{"apiVersion": "v1", "kind": "PersistentVolumeClaim", "name": OWN,
                    "uid": "uid-data", "controller": true}])
        );
        assert_eq!(restore["spec"]["snapshot"], "aaaaaaaa1111");
        apply_restore(&cluster, &body, restore, &[OWN]).await;
    }

    #[tokio::test]
    async fn a_stop_notes_the_replicas_and_a_start_removes_the_note() {
        let scale = |cluster: MemoryCluster, replicas: i32| async move {
            let changes = json!([{"op": "scale", "replicas": replicas,
                                  "workload": {"kind": "StatefulSet", "name": "db"}}]);
            let apply = reviewed(&cluster, &json!({"changes": changes})).await;
            let url = "/api/v1/projects/shop/apply";
            let (status, body) = send(&app(&cluster), "POST", url, Some(&apply)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let set = cluster
                .inspect(|s| s.objects["shop"].stateful_sets[0].clone())
                .unwrap();
            assert_eq!(set.spec.unwrap().replicas, Some(replicas));
            set.metadata.annotations.unwrap_or_default()
        };
        // The count of the last stop replaces the one of an earlier stop.
        let stopped = scale(stateful(2), 0).await;
        assert_eq!(stopped["zeabur.com/replicas"], "2");
        assert!(scale(stateful(0), 3).await.is_empty());
    }

    #[tokio::test]
    async fn only_a_claim_a_stateful_sets_template_made_can_be_restored_over() {
        let over = |claim: &'static str, cluster: MemoryCluster| async move {
            let app = app(&cluster);
            let url = format!("/api/v1/projects/shop/volumes/{claim}/restores");
            let (status, read) = send(&app, "GET", &url, None).await;
            assert_eq!(status, StatusCode::OK, "{read}");
            let form = json!({"snapshot": "aaaaaaaa1111", "into": {"type": "claim"}});
            let (status, plan) = send(&app, "POST", &format!("{url}/plan"), Some(&form)).await;
            (read["overClaim"].clone(), status, plan)
        };
        let (said, status, plan) = over(OWN, stateful(0)).await;
        assert_eq!((said, status), (json!(true), StatusCode::OK), "{plan}");
        let (said, status, plan) = over(OWN, stateful(1)).await;
        assert_eq!(
            (said, status),
            (json!(false), StatusCode::CONFLICT),
            "{plan}"
        );
        let url = format!("/api/v1/projects/shop/volumes/{OWN}/restores/plan");
        let form =
            json!({"snapshot": "aaaaaaaa1111", "into": {"type": "newClaim", "name": "copy"}});
        let (status, plan) = send(&app(&stateful(1)), "POST", &url, Some(&form)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");

        // The Deployment that mounts the claim is stopped, so nothing uses it.
        let stopped = with_snapshot();
        stopped.update(|s| {
            let web = &mut s.objects.get_mut("shop").unwrap().deployments[0];
            let spec = web.spec.as_mut().unwrap();
            spec.replicas = Some(0);
            spec.template.spec.as_mut().unwrap().volumes =
                serde_json::from_value(volumes("data")).unwrap();
        });
        for cluster in [stopped, with_snapshot()] {
            let (said, status, plan) = over("data", cluster).await;
            let refused = (Value::Null, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!((said, status), refused, "{plan}");
            let detail = plan["detail"].as_str().unwrap();
            assert!(detail.contains("new disk, then switch"), "{detail}");
        }
    }

    #[tokio::test]
    async fn a_claim_whose_service_runs_or_still_ends_is_not_restored_in_place() {
        let (status, body, users) = in_place(&stateful(2)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(body["detail"].as_str().unwrap().contains("db"), "{body}");
        assert_eq!(
            users["items"],
            json!([{"kind": "StatefulSet", "name": "db", "replicas": 2}])
        );

        // Scaled to zero, and its last pod still has the claim mounted.
        let stopped = stateful(0);
        add_pod(
            &stopped,
            &json!({"name": "db-0", "namespace": "shop",
                    "deletionTimestamp": "2026-10-24T03:00:00Z",
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "StatefulSet",
                        "name": "db", "uid": "u-db", "controller": true}]}),
            "Running",
        );
        let (status, body, users) = in_place(&stopped).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(
            users["items"],
            json!([{"kind": "StatefulSet", "name": "db", "replicas": 0}])
        );
    }

    #[tokio::test]
    async fn a_claim_that_a_pod_of_no_service_mounts_is_not_restored_in_place() {
        let cluster = stateful(0);
        add_pod(
            &cluster,
            &json!({"name": "shell", "namespace": "shop"}),
            "Running",
        );
        let (status, body, users) = in_place(&cluster).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(users["items"], json!([{"kind": "Pod", "name": "shell"}]));
    }

    #[tokio::test]
    async fn a_claim_whose_users_cannot_all_be_read_is_not_restored_in_place() {
        for refused in ["pods", "statefulsets.apps"] {
            let cluster = stateful(0);
            cluster.update(|s| {
                s.forbidden_resources.insert(refused.to_owned());
                s.forbidden_in_namespaces.insert(refused.to_owned());
            });
            let (status, body, users) = in_place(&cluster).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{refused}: {body}");
            assert_eq!(users["errors"][0]["reason"], "Forbidden", "{users}");
        }
    }

    #[tokio::test]
    async fn a_snapshot_of_another_claim_is_not_restored() {
        let cluster = with_snapshot();
        let (status, body) = draft(
            &cluster,
            &json!({"snapshot": "cccccccc3333", "into": {"type": "newClaim", "name": "data-copy"}}),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    #[tokio::test]
    async fn an_object_that_does_not_read_stops_only_a_restore_that_may_need_it() {
        let endpoint = "http://seaweedfs:8333";
        let repository = format!("s3:{endpoint}/backups/shop/data");
        let of = |id, date| snapshot(id, date, &repository, "/data/data");
        let good = of("aaaaaaaa1111", "2026-10-24T03:00:00Z");
        let odd = of("bbbbbbbb2222", "yesterday");
        let mut odd_schedule = schedule(endpoint);
        odd_schedule.data["spec"]["backup"] = json!(7);
        let form = |id: &str| json!({"snapshot": id, "into": {"type": "newClaim", "name": "copy"}});

        let cluster = k8up(vec![schedule(endpoint), good.clone(), odd]);
        let (status, body) = draft(&cluster, &form("aaaaaaaa1111")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = draft(&cluster, &form("bbbbbbbb2222")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(body.to_string().contains("bbbbbbbb"), "{body}");

        let (status, body) = draft(&k8up(vec![odd_schedule, good]), &form("aaaaaaaa1111")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(body.to_string().contains("data-backup"), "{body}");
    }
}
