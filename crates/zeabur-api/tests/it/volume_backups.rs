//! Backing a volume up on a schedule: the draft plans as it is, and its `Schedule` backs up the
//! labelled claim alone. Stopping deletes the schedule and its `PodConfig`; a backup now runs the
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
                   "annotations": {"k8up.io/backup": "true"}})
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
                "annotations": {"k8up.io/backup": "true"}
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
    async fn stopping_deletes_the_schedule_and_its_pod_config_and_keeps_the_secret() {
        let body = planned(&with(scheduled(true), true), "stop").await;
        assert_eq!(
            body["changes"],
            json!([delete("schedules"), delete("podconfigs")])
        );

        // Nothing owns the Secret, so Kubernetes doesn't delete it with the Schedule.
        let (status, made) = draft(&cluster(), &form(&json!({"type": "root"}))).await;
        assert_eq!(status, StatusCode::OK, "{made}");
        assert_eq!(
            created(&made, "Secret").get("metadata"),
            Some(&json!({"name": "data-backup"}))
        );
    }

    #[tokio::test]
    async fn stopping_a_schedule_without_a_pod_config_deletes_the_schedule_alone() {
        let body = planned(&with(scheduled(false), true), "stop").await;
        assert_eq!(body["changes"], json!([delete("schedules")]));
    }

    /// `schedule` as `name` that uses the `PodConfig` `pod_config` and backs up claim `claim`.
    fn using(
        schedule: &DynamicObject,
        name: &str,
        pod_config: &Value,
        claim: &str,
    ) -> DynamicObject {
        let mut value = serde_json::to_value(schedule).unwrap();
        value["metadata"]["name"] = json!(name);
        value["spec"]["podConfigRef"] = json!({"name": pod_config});
        value["spec"]["backup"]["labelSelectors"][0]["matchLabels"]["zeabur.com/backup-volume"] =
            json!(claim);
        object(value)
    }

    #[tokio::test]
    async fn stopping_keeps_a_pod_config_that_another_schedule_uses_or_may_use() {
        let own = scheduled(true);
        let schedule = own.last().unwrap();
        let another = |pod_config: Value| {
            let mut objects = own.clone();
            objects.push(using(schedule, "uploads-backup", &pod_config, "uploads"));
            objects
        };
        let mut pruning = own.clone();
        let mut prune = serde_json::to_value(using(
            schedule,
            "uploads-backup",
            &json!("uploads-backup"),
            "uploads",
        ))
        .unwrap();
        prune["spec"]["prune"]["podConfigRef"] = json!({"name": "data-backup"});
        pruning.push(object(prune));
        let mut foreign = own.clone();
        foreign[0].metadata.labels = None;
        let shared = vec![using(schedule, "data-backup", &json!("restricted"), "data")];
        for (case, objects, deletes) in [
            ("a config that is not there", shared, 1),
            ("a config of that name made by the person", foreign, 1),
            ("used by another schedule", another(json!("data-backup")), 1),
            ("used by the prunes of another schedule", pruning, 1),
            ("another schedule that does not read", another(json!(7)), 1),
            (
                "another schedule with its own",
                another(json!("uploads-backup")),
                2,
            ),
        ] {
            let body = planned(&with(objects, true), "stop").await;
            let all = [delete("schedules"), delete("podconfigs")];
            assert_eq!(body["changes"], json!(all[..deletes]), "{case}");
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
        let odd = using(&own, "data-backup", &json!(7), "data");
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
