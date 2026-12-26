//! Backing a volume up on a schedule: the draft plans as it is, and its `Schedule` backs up the
//! labelled claim alone. Stopping deletes the schedule alone; a backup now runs the
//! schedule once.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource, WriteBody};

    use crate::common::{app, send};
    use crate::support::planned_and_applied;

    fn cluster() -> MemoryCluster {
        with(Vec::new(), false)
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    /// The claim's own schedule, as a planned schedule writes it, with its `PodConfig` when
    /// `pod_config`.
    fn scheduled(pod_config: bool) -> Vec<DynamicObject> {
        let (pods, pods_value) = if pod_config {
            ("podConfigRef", json!({"name": "data-backup"}))
        } else {
            ("podSecurityContext", json!({"runAsUser": 0}))
        };
        let mut spec = json!({
            "backend": {
                "repoPasswordSecretRef": {"name": "data-backup", "key": "RESTIC_PASSWORD"},
                "s3": {"endpoint": "https://s3.test", "bucket": "backups/shop/data",
                       "accessKeyIDSecretRef": {"name": "data-backup", "key": "AWS_ACCESS_KEY_ID"},
                       "secretAccessKeySecretRef": {"name": "data-backup", "key": "AWS_SECRET_ACCESS_KEY"}}
            },
            "backup": {"schedule": "0 3 * * *",
                       "labelSelectors": [{"matchLabels": {"zeabur.com/backup-volume": "data"}}]},
            "prune": {"schedule": "0 4 * * *", "retention": {"keepDaily": 7}}
        });
        spec[pods] = pods_value;
        let mut objects = Vec::new();
        if pod_config {
            objects.push(object(json!({
                "apiVersion": "k8up.io/v1", "kind": "PodConfig",
                "metadata": {"name": "data-backup", "namespace": "shop", "resourceVersion": "1",
                             "labels": {"zeabur.com/backup-volume": "data"}},
                "spec": {"template": {"spec": {"containers": [{"name": "backup"}]}}}
            })));
        }
        objects.push(object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "data-backup", "namespace": "shop", "resourceVersion": "1"},
            "spec": spec
        })));
        objects
    }

    /// A cluster with the claim `data`, labelled and annotated for K8up when `labelled`.
    fn with(dynamic: Vec<DynamicObject>, labelled: bool) -> MemoryCluster {
        let metadata = if labelled {
            json!({"name": "data", "namespace": "shop",
                   "labels": {"zeabur.com/backup-volume": "data"},
                   "annotations": {"k8up.io/backup": "true",
                                   "zeabur.com/backup-repository": "s3:https://s3.test/backups/shop/data"}})
        } else {
            json!({"name": "data", "namespace": "shop"})
        };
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
            dynamic,
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    persistent_volume_claims: vec![
                        serde_json::from_value(json!({
                            "metadata": metadata,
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
        for kind in ["Schedule", "PodConfig"] {
            assert_eq!(
                created(&body, kind)["metadata"]["labels"],
                json!({"zeabur.com/backup-volume": "data"}),
                "{kind}"
            );
        }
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
                "annotations": {"k8up.io/backup": "true",
                                "zeabur.com/backup-repository": "s3:https://s3.test/backups/shop/data"}
            })),
            "{body}"
        );
        assert_eq!(
            created(&body, "Secret")["stringData"].get("RESTIC_PASSWORD"),
            None,
            "{body}"
        );
        assert_eq!(
            created(&body, "PodConfig")["spec"]["template"]["spec"]["securityContext"]["runAsUser"],
            1000
        );

        let app = app(&cluster);
        let request = json!({"changes": body["changes"]});
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
    }

    /// The draft and the plan hold no restic password: the apply makes it.
    #[tokio::test]
    async fn the_password_is_made_at_apply() {
        let cluster = cluster();
        let (_, body) = draft(&cluster, &form(&json!({"type": "root"}))).await;
        let secret = &body["changes"][0];
        assert_eq!(
            secret["generate"],
            json!({"RESTIC_PASSWORD": {"bytes": 16, "encoding": "base64url"}}),
            "{body}"
        );
        let planned = planned_and_applied(&app(&cluster), "shop", json!([secret])).await;
        assert_eq!(
            planned["objects"][0]["write"]["body"]["stringData"]["RESTIC_PASSWORD"],
            zeabur_plan::FILLED_AT_APPLY
        );
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let WriteBody::Create(written) = &writes[0].body else {
            panic!("a creation is a POST");
        };
        let password = written["stringData"]["RESTIC_PASSWORD"].as_str().unwrap();
        assert_eq!(password.len(), 22, "{password}");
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
        assert_eq!(copy["object"]["stringData"].get("RESTIC_PASSWORD"), None);
        assert_eq!(
            copy["generate"]["RESTIC_PASSWORD"]["encoding"], "base64url",
            "{body}"
        );
    }

    #[tokio::test]
    async fn retention_out_of_bounds_is_refused() {
        let cluster = cluster();
        let mut request = form(&json!({"type": "root"}));
        request["keepLast"] = json!(101);
        let (status, body) = draft(&cluster, &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    async fn planned(cluster: &MemoryCluster, action: &str) -> Value {
        let app = app(cluster);
        let (status, body) = send(
            &app,
            "POST",
            &format!("/api/v1/projects/shop/volumes/data/backups/{action}/plan"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let request = json!({"changes": body["changes"]});
        let (status, plan) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        body
    }

    fn delete(resource: &str) -> Value {
        json!({"op": "delete", "resource": {"group": "k8up.io", "version": "v1", "resource": resource},
               "name": "data-backup"})
    }

    #[tokio::test]
    async fn stopping_deletes_the_schedule_alone_and_keeps_what_a_restore_needs() {
        for pod_config in [true, false] {
            let body = planned(&with(scheduled(pod_config), true), "stop").await;
            assert_eq!(body["changes"], json!([delete("schedules")]));
        }

        // Nothing owns the Secret, so Kubernetes doesn't delete it with the Schedule.
        let (status, made) = draft(&cluster(), &form(&json!({"type": "root"}))).await;
        assert_eq!(status, StatusCode::OK, "{made}");
        assert_eq!(
            created(&made, "Secret").get("metadata"),
            Some(&json!({"name": "data-backup"}))
        );
    }

    /// Stopping leaves the `PodConfig` and the claim's label.
    #[tokio::test]
    async fn backups_can_be_set_up_again_over_what_stopping_the_last_ones_left() {
        let as_user = |user: i64| json!({"type": "user", "user": user});
        let (_, first) = draft(&cluster(), &form(&as_user(1000))).await;
        let mut left = created(&first, "PodConfig").clone();
        left["metadata"]["namespace"] = json!("shop");
        left["metadata"]["resourceVersion"] = json!("1");
        for (run_as, expected) in [
            (as_user(1000), None),
            (as_user(2000), Some(2000)),
            (json!({"type": "root"}), Some(0)),
        ] {
            let cluster = with(vec![object(left.clone())], true);
            let (status, body) = draft(&cluster, &form(&run_as)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let edited = body["changes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["op"] == "edit")
                .map(|c| serde_json::from_str::<Value>(c["yaml"].as_str().unwrap()).unwrap());
            let user = edited.map(|copy| {
                copy["spec"]["template"]["spec"]["securityContext"]["runAsUser"]
                    .as_i64()
                    .unwrap()
            });
            assert_eq!(user, expected, "{run_as}: {body}");
            let request = json!({"changes": body["changes"]});
            let plan = "/api/v1/projects/shop/plan";
            let (status, planned) = send(&app(&cluster), "POST", plan, Some(&request)).await;
            assert_eq!(status, StatusCode::OK, "{planned}");
        }
    }

    /// The selector says what a schedule backs up; its name does not.
    #[tokio::test]
    async fn stopping_one_claim_keeps_a_schedule_of_its_name_that_backs_up_others() {
        let own = scheduled(false).remove(0);
        let selecting = |name: &str, selectors: Value| {
            let mut value = serde_json::to_value(&own).unwrap();
            value["metadata"]["name"] = json!(name);
            value["spec"]["backup"]["labelSelectors"] = selectors;
            object(value)
        };
        let data = json!({"matchLabels": {"zeabur.com/backup-volume": "data"}});
        let every = json!([]);
        let two = json!([data, {"matchLabels": {"zeabur.com/backup-volume": "uploads"}}]);
        let expression = json!([{"matchExpressions": [
            {"key": "zeabur.com/backup-volume", "operator": "Exists"}]}]);
        for selectors in [every.clone(), two, expression] {
            let cluster = with(vec![selecting("data-backup", selectors.clone())], true);
            let (status, body) = send(
                &app(&cluster),
                "POST",
                "/api/v1/projects/shop/volumes/data/backups/stop/plan",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{selectors}: {body}");
        }
        let objects = vec![
            selecting("data-backup", every),
            selecting("nightly", json!([data])),
        ];
        let body = planned(&with(objects, true), "stop").await;
        assert_eq!(body["changes"][0]["name"], "nightly", "{body}");
        assert_eq!(body["changes"].as_array().unwrap().len(), 1, "{body}");
    }

    #[tokio::test]
    async fn a_backup_now_runs_once_with_the_schedules_backend() {
        let objects = scheduled(true);
        let schedule = serde_json::to_value(objects.last().unwrap()).unwrap();
        let body = planned(&with(objects, true), "now").await;
        let changes = body["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1, "{body}");
        let backup = &changes[0]["object"];
        assert_eq!(changes[0]["op"], "create");
        assert_eq!(backup["kind"], "Backup");
        assert!(
            backup["metadata"]["name"]
                .as_str()
                .unwrap()
                .starts_with("data-"),
            "{backup}"
        );
        assert_eq!(backup["spec"]["backend"], schedule["spec"]["backend"]);
        assert_eq!(
            backup["spec"]["labelSelectors"],
            schedule["spec"]["backup"]["labelSelectors"]
        );
        assert_eq!(
            backup["spec"]["podConfigRef"],
            json!({"name": "data-backup"})
        );
    }

    /// Without the schedule that does not read, a backup would go to the storage of the other one.
    #[tokio::test]
    async fn a_schedule_that_does_not_read_is_named_and_not_left_out() {
        let own = scheduled(false).remove(0);
        let mut every = serde_json::to_value(&own).unwrap();
        every["metadata"]["name"] = json!("every");
        every["spec"]["backup"]["labelSelectors"] = json!([]);
        let mut odd = own.clone();
        odd.data["spec"]["podConfigRef"] = json!({"name": 7});
        let app = app(&with(vec![object(every), odd], true));
        for action in ["stop", "now"] {
            let (status, body) = send(
                &app,
                "POST",
                &format!("/api/v1/projects/shop/volumes/data/backups/{action}/plan"),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{action}: {body}");
            assert!(body.to_string().contains("data-backup"), "{action}: {body}");
        }
    }

    #[tokio::test]
    async fn without_a_schedule_there_is_nothing_to_stop_or_back_up() {
        let app = app(&cluster());
        for action in ["stop", "now"] {
            let (status, body) = send(
                &app,
                "POST",
                &format!("/api/v1/projects/shop/volumes/data/backups/{action}/plan"),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{action}: {body}");
        }
    }
}
