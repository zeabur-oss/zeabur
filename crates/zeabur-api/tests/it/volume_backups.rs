//! Backing a volume up on a schedule: the form plans, and its `Schedule` backs up the labelled
//! claim alone. Stopping deletes the schedule and its `PodConfig`; a backup now runs the schedule
//! once.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource, WriteBody};

    use crate::common::{app, planned_and_applied, send};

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
                "metadata": {"name": "data-backup", "namespace": "shop", "resourceVersion": "1"},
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
        json!({"op": "backUpVolume", "claim": "data",
               "endpoint": "https://s3.test/", "bucket": "backups", "path": "", "region": "eu",
               "keys": {"type": "typed", "accessKey": "id", "secretKey": "key"},
               "time": {"weekly": false, "day": 0, "minute": 180},
               "keepDays": 7, "keepLast": 3, "keepWeekly": 4, "as": run_as})
    }

    async fn plan(cluster: &MemoryCluster, change: &Value) -> (StatusCode, Value) {
        send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({ "changes": [change] })),
        )
        .await
    }

    /// The bodies the plan creates of `kind`.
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
    async fn a_schedule_backs_up_the_labelled_claim() {
        let cluster = cluster();
        let (status, plan) = plan(
            &cluster,
            &form(&json!({"type": "user", "user": 1000, "fsGroup": 1000})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let schedule = created(&plan, "Schedule");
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
            plan["objects"].as_array().unwrap().iter().any(|o| {
                o["target"]["kind"] == "PersistentVolumeClaim" && o["write"]["type"] == "patch"
            }),
            "{plan}"
        );
        assert_eq!(
            created(&plan, "PodConfig")["spec"]["template"]["spec"]["securityContext"]["runAsUser"],
            1000
        );
    }

    /// The plan holds no restic password: the apply makes it.
    #[tokio::test]
    async fn the_password_is_made_at_apply() {
        let cluster = cluster();
        let planned = planned_and_applied(
            &app(&cluster),
            "shop",
            json!([form(&json!({"type": "root"}))]),
        )
        .await;
        assert_eq!(
            created(&planned, "Secret")["stringData"]["RESTIC_PASSWORD"],
            zeabur_plan::FILLED_AT_APPLY
        );
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let written = writes
            .iter()
            .filter(|w| w.target.kind == "Secret")
            .find_map(|w| {
                if let WriteBody::Create(body) = &w.body {
                    Some(body)
                } else {
                    None
                }
            })
            .expect("the Secret is created");
        let password = written["stringData"]["RESTIC_PASSWORD"].as_str().unwrap();
        assert_eq!(password.len(), 22, "{password}");
    }

    #[tokio::test]
    async fn retention_out_of_bounds_is_refused() {
        let cluster = cluster();
        let mut change = form(&json!({"type": "root"}));
        change["keepLast"] = json!(101);
        let (status, body) = plan(&cluster, &change).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    async fn planned(cluster: &MemoryCluster, op: &str) -> Value {
        let (status, plan) = plan(cluster, &json!({"op": op, "claim": "data"})).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        plan
    }

    /// What the plan deletes, as `<plural>/<name>`.
    fn deleted(plan: &Value) -> Vec<String> {
        plan["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["write"]["type"] == "delete")
            .map(|o| {
                format!(
                    "{}/{}",
                    o["target"]["plural"].as_str().unwrap(),
                    o["target"]["name"].as_str().unwrap()
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn stopping_deletes_the_schedule_and_its_pod_config_and_keeps_the_secret() {
        let plan = planned(&with(scheduled(true), true), "stopVolumeBackups").await;
        assert_eq!(
            deleted(&plan),
            ["schedules/data-backup", "podconfigs/data-backup"]
        );
    }

    #[tokio::test]
    async fn stopping_a_schedule_without_a_pod_config_deletes_the_schedule_alone() {
        let plan = planned(&with(scheduled(false), true), "stopVolumeBackups").await;
        assert_eq!(deleted(&plan), ["schedules/data-backup"]);
    }

    #[tokio::test]
    async fn a_backup_now_runs_once_with_the_schedules_backend() {
        let objects = scheduled(true);
        let schedule = serde_json::to_value(objects.last().unwrap()).unwrap();
        let plan = planned(&with(objects, true), "backUpVolumeNow").await;
        let backup = created(&plan, "Backup");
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

    #[tokio::test]
    async fn without_a_schedule_there_is_nothing_to_stop_or_back_up() {
        let cluster = cluster();
        for op in ["stopVolumeBackups", "backUpVolumeNow"] {
            let (status, body) = plan(&cluster, &json!({"op": op, "claim": "data"})).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{op}: {body}");
        }
    }
}
