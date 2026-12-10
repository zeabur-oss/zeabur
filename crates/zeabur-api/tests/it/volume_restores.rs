//! Restoring a volume from its K8up backups: only the snapshots of the claim are offered, a
//! restore carries the backup's backend and Pod security, into a new claim like the claim or into
//! the claim itself, and is owned by the claim.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    const SECRET_KEY: &str = "restic-bucket-secret";

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn schedule(endpoint: &str) -> DynamicObject {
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

    fn snapshot(id: &str, date: &str, repository: &str, path: &str) -> DynamicObject {
        object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Snapshot",
            "metadata": {"name": id.get(..8).unwrap(), "namespace": "shop"},
            "spec": {"id": id, "date": date, "paths": [path], "repository": repository}
        }))
    }

    fn restore(name: &str, method: &Value, reason: &str) -> DynamicObject {
        object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Restore",
            "metadata": {"name": name, "namespace": "shop",
                         "labels": {"zeabur.com/backup-volume": "data"},
                         "creationTimestamp": "2026-10-25T04:00:00Z"},
            "spec": {"snapshot": "aaaaaaaa1111", "restoreMethod": method},
            "status": {"conditions": [{"type": "Completed", "status": "True", "reason": reason, "message": "done",
                                       "lastTransitionTime": "2026-10-25T04:01:00Z"}]}
        }))
    }

    fn k8up(dynamic: Vec<DynamicObject>) -> MemoryCluster {
        let served = [
            ("schedules", "Schedule"),
            ("backups", "Backup"),
            ("snapshots", "Snapshot"),
            ("restores", "Restore"),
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
        let ids: Vec<&str> = body["snapshots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["bbbbbbbb2222", "aaaaaaaa1111"]);
        assert_eq!(body["schedule"], "data-backup");
        assert_eq!(body["restores"][0]["into"], "data-restored");
        assert_eq!(body["restores"][0]["outcome"], "failed");
        assert!(!body.to_string().contains(SECRET_KEY));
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

    fn with_snapshot() -> MemoryCluster {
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

    /// The plan of restoring `snapshot` of `data` `into` a place.
    async fn plan(cluster: &MemoryCluster, snapshot: &str, into: &Value) -> (StatusCode, Value) {
        let change = json!({"op": "restoreVolume", "claim": "data", "snapshot": snapshot,
                            "into": into});
        send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({ "changes": [change] })),
        )
        .await
    }

    /// The body the plan creates of `kind`.
    fn created<'a>(plan: &'a Value, kind: &str) -> &'a Value {
        let object = plan["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["write"]["type"] == "create" && o["write"]["body"]["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind} in {plan}"));
        &object["write"]["body"]
    }

    #[tokio::test]
    async fn a_restore_into_a_new_claim_copies_the_claim_and_runs_like_its_backups() {
        let cluster = with_snapshot();
        let (status, body) = plan(
            &cluster,
            "aaaaaaaa1111",
            &json!({"type": "newClaim", "name": "data-copy"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let claim = created(&body, "PersistentVolumeClaim");
        assert_eq!(claim["metadata"]["name"], "data-copy");
        assert_eq!(
            claim["metadata"]["annotations"],
            json!({"zeabur.com/restored-from": "data", "zeabur.com/restored-snapshot": "aaaaaaaa1111"})
        );
        assert_eq!(
            claim["spec"],
            json!({"accessModes": ["ReadWriteOnce"], "storageClassName": "fast",
                   "resources": {"requests": {"storage": "5Gi"}}})
        );
        let restore = created(&body, "Restore");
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
    }

    #[tokio::test]
    async fn a_restore_into_the_claim_stops_the_workload_and_notes_its_replicas() {
        let cluster = with_snapshot();
        let (status, body) = plan(
            &cluster,
            "aaaaaaaa1111",
            &json!({"type": "claim", "workload": {"kind": "Deployment", "name": "web"}}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let scaled = &body["objects"][0];
        assert_eq!(scaled["target"]["kind"], "Deployment", "{body}");
        assert!(
            scaled["write"]["operations"]
                .as_array()
                .unwrap()
                .contains(&json!({"op": "replace", "path": "/spec/replicas", "value": 0})),
            "{scaled}"
        );
        let restore = created(&body, "Restore");
        assert_eq!(
            restore["metadata"]["annotations"]["zeabur.com/replicas"],
            "3"
        );
        assert_eq!(
            restore["spec"]["restoreMethod"],
            json!({"folder": {"claimName": "data"}})
        );
        assert_eq!(restore["spec"]["delete"], true);
        assert_eq!(
            restore["metadata"]["ownerReferences"],
            json!([{"apiVersion": "v1", "kind": "PersistentVolumeClaim", "name": "data",
                    "uid": "uid-data", "controller": true}])
        );
    }

    #[tokio::test]
    async fn a_snapshot_of_another_claim_is_not_restored() {
        let cluster = with_snapshot();
        let (status, body) = plan(
            &cluster,
            "cccccccc3333",
            &json!({"type": "newClaim", "name": "data-copy"}),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }
}
