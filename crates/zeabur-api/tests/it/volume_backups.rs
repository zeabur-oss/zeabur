//! Backing a volume up on a schedule: the draft plans as it is, and its `Schedule` backs up the
//! labelled claim alone.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    fn cluster() -> MemoryCluster {
        let served = [
            ("schedules", "Schedule"),
            ("backups", "Backup"),
            ("podconfigs", "PodConfig"),
        ]
        .into_iter()
        .map(|(resource, kind)| ServedResource::readable("k8up.io", "v1", resource, kind, true))
        .collect();
        MemoryCluster::new(State {
            served,
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    persistent_volume_claims: vec![
                        serde_json::from_value(json!({
                            "metadata": {"name": "data", "namespace": "shop"},
                            "spec": {"accessModes": ["ReadWriteOnce"],
                                     "resources": {"requests": {"storage": "5Gi"}}}
                        }))
                        .unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn form(run_as: &Value) -> Value {
        json!({"endpoint": "https://s3.test/", "bucket": "backups", "path": "", "region": "eu",
               "keys": {"type": "typed", "accessKey": "id", "secretKey": "key"},
               "time": {"weekly": false, "day": 0, "minute": 180},
               "keepDays": 7, "keepLast": 3, "keepWeekly": 4, "as": run_as})
    }

    async fn draft(cluster: &MemoryCluster, form: &Value) -> (StatusCode, Value) {
        send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/volumes/data/backups/plan",
            Some(form),
        )
        .await
    }

    fn created<'a>(draft: &'a Value, kind: &str) -> &'a Value {
        let change = draft["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["op"] == "create" && c["object"]["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind} in {draft}"));
        &change["object"]
    }

    #[tokio::test]
    async fn a_schedule_backs_up_the_labelled_claim_and_its_draft_plans() {
        let cluster = cluster();
        let (status, body) = draft(
            &cluster,
            &form(&json!({"type": "user", "user": 1000, "fsGroup": 1000})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let schedule = created(&body, "Schedule");
        assert_eq!(schedule["metadata"]["name"], "data-backup");
        assert_eq!(
            schedule["spec"]["backup"]["labelSelectors"],
            json!([{"matchLabels": {"zeabur.com/backup-volume": "data"}}])
        );
        assert_eq!(
            schedule["spec"]["backend"]["s3"]["bucket"],
            "backups/shop/data"
        );
        assert_eq!(
            schedule["spec"]["podConfigRef"],
            json!({"name": "data-backup"})
        );
        assert!(
            body["changes"].as_array().unwrap().contains(&json!({
                "op": "labelVolume", "claim": "data",
                "labels": {"zeabur.com/backup-volume": "data"},
                "annotations": {"k8up.io/backup": "true"}
            })),
            "{body}"
        );
        let secret = created(&body, "Secret");
        let password = secret["stringData"]["RESTIC_PASSWORD"].as_str().unwrap();
        assert!(password.len() >= 24, "{secret}");
        assert_eq!(
            created(&body, "PodConfig")["spec"]["template"]["spec"]["securityContext"]["runAsUser"],
            1000
        );

        let app = app(&cluster);
        let request = json!({"changes": body["changes"]});
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        for object in planned["objects"].as_array().unwrap() {
            assert!(
                !object["afterYaml"].to_string().contains(password),
                "{object}"
            );
        }
    }

    #[tokio::test]
    async fn each_schedule_gets_its_own_password() {
        let cluster = cluster();
        let root = json!({"type": "root"});
        let (_, one) = draft(&cluster, &form(&root)).await;
        let (_, two) = draft(&cluster, &form(&root)).await;
        let password = |d: &Value| created(d, "Secret")["stringData"]["RESTIC_PASSWORD"].clone();
        assert_ne!(password(&one), password(&two));
    }

    #[tokio::test]
    async fn keys_of_a_destination_are_copied_at_apply() {
        let cluster = cluster();
        let mut request = form(&json!({"type": "root"}));
        request["keys"] = json!({"type": "destination", "name": "r2"});
        let (status, body) = draft(&cluster, &request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let copy = &body["changes"][0];
        assert_eq!(copy["op"], "copyS3Keys", "{body}");
        assert_eq!(copy["destination"], "r2");
        assert_eq!(copy["accessKeyId"], "AWS_ACCESS_KEY_ID");
        assert_eq!(
            copy["object"]["stringData"]["AWS_DEFAULT_REGION"], "eu",
            "{body}"
        );
        assert_eq!(copy["object"]["stringData"].get("AWS_ACCESS_KEY_ID"), None);
    }

    #[tokio::test]
    async fn retention_out_of_bounds_is_refused() {
        let cluster = cluster();
        let mut request = form(&json!({"type": "root"}));
        request["keepLast"] = json!(101);
        let (status, body) = draft(&cluster, &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
}
