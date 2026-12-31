//! The cluster's backups through Velero: not installed is an answer, setting the location keeps its
//! keys out of every answer, the schedule is created, paused and backed up from, a finished backup
//! goes into a new project while the original runs and back under its own name once it is gone,
//! both without routes and with the plan read from the backup's list, the projects with the times
//! they can be restored to, deleted ones too, domains come back from the backup or move from the
//! project that serves them, and the refusals: someone RBAC does not let write, a plan the cluster
//! moved past, a domain another project serves.

#[cfg(test)]
pub(crate) mod tests {
    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};

    use crate::common::send;
    use crate::support::{TestApi, fixed_app as app, grant_offered_role, refused_requests};
    use crate::velero::run_velero;

    #[tokio::test]
    async fn coverage_reads_velero_once_for_all_projects() {
        let cluster = velero(vec![
            schedule(),
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": "now", "namespace": "velero"},
                "spec": {"includedNamespaces": ["shop"]},
                "status": {"phase": "InProgress"}
            })),
        ]);
        cluster.update(|s| {
            for name in ["blog", "shop"] {
                s.namespaces.push(namespace(
                    name,
                    &json!({zeabur_core::names::LABEL_PROJECT: name}),
                ));
            }
        });
        let recorded = zeabur_kube::recording::Recording::new(cluster);
        let (status, body) = send(
            &TestApi::new(&recorded).router(),
            "GET",
            "/api/v1/cluster/backups/projects",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["running"], true, "{body}");
        for call in [
            "serves velero.io/v1",
            "list_objects schedules.velero.io velero",
            "list_objects backups.velero.io velero",
        ] {
            assert_eq!(recorded.tally().get(call), Some(&1), "{call}");
        }
    }

    const SECRET_KEY: &str = "very-secret-access-key";

    fn served() -> Vec<ServedResource> {
        [
            ("backupstoragelocations", "BackupStorageLocation"),
            ("schedules", "Schedule"),
            ("backups", "Backup"),
            ("podvolumebackups", "PodVolumeBackup"),
            ("restores", "Restore"),
            ("downloadrequests", "DownloadRequest"),
        ]
        .into_iter()
        .map(|(resource, kind)| ServedResource::readable("velero.io", "v1", resource, kind, true))
        .collect()
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    pub(crate) fn velero(dynamic: Vec<DynamicObject>) -> MemoryCluster {
        velero_in("velero", dynamic)
    }

    fn velero_in(namespace: &str, dynamic: Vec<DynamicObject>) -> MemoryCluster {
        let mut state = State {
            served: served(),
            dynamic,
            ..State::default()
        };
        run_velero(&mut state, namespace);
        MemoryCluster::new(state)
    }

    async fn plan(app: &Router, request: &Value) -> (StatusCode, Value) {
        send(app, "POST", "/api/v1/cluster/backups/plan", Some(request)).await
    }

    async fn apply(app: &Router, request: &Value, planned: &Value) -> (StatusCode, Value) {
        send(
            app,
            "POST",
            "/api/v1/cluster/backups/apply",
            Some(&json!({"request": request, "writes": planned["writes"]})),
        )
        .await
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

    async fn applied(app: &Router, request: &Value) -> (Value, Value) {
        let (status, planned) = plan(app, request).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, done) = apply(app, request, &planned).await;
        assert_eq!(status, StatusCode::OK, "{done}");
        (planned, done)
    }

    fn stored(cluster: &MemoryCluster, kind: &str, name: &str) -> Option<Value> {
        cluster
            .inspect(|s| {
                s.dynamic
                    .iter()
                    .find(|o| {
                        o.types.as_ref().is_some_and(|t| t.kind == kind)
                            && o.metadata.name.as_deref() == Some(name)
                    })
                    .map(|o| serde_json::to_value(o).unwrap())
            })
            .flatten()
    }

    pub(crate) fn location() -> DynamicObject {
        object(json!({
            "apiVersion": "velero.io/v1", "kind": "BackupStorageLocation",
            "metadata": {"name": "default", "namespace": "velero", "resourceVersion": "3"},
            "spec": {"provider": "aws", "default": true,
                     "objectStorage": {"bucket": "backups"},
                     "config": {"region": "us-east-1", "s3Url": "http://minio:9000"}},
            "status": {"phase": "Available", "lastValidationTime": "2026-10-23T03:00:00Z"}
        }))
    }

    pub(crate) fn schedule() -> DynamicObject {
        object(json!({
            "apiVersion": "velero.io/v1", "kind": "Schedule",
            "metadata": {"name": "zeabur", "namespace": "velero", "resourceVersion": "8",
                         "creationTimestamp": crate::support::now().to_string()},
            "spec": {"schedule": "0 3 * * *",
                     "template": {"includedNamespaces": ["*"], "ttl": "168h0m0s",
                                  "defaultVolumesToFsBackup": true}}
        }))
    }

    #[tokio::test]
    async fn without_velero_the_answer_says_so_and_nothing_can_be_planned() {
        let cluster = MemoryCluster::new(State::default());
        let app = app(&cluster);
        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(crate::read_error(&found), "NotFound");
        assert_eq!(
            found["verdict"],
            json!({"state": "notInstalled", "health": "idle"})
        );
        let (status, _) = plan(&app, &json!({"op": "backupNow"})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn each_backup_tool_says_whether_it_is_installed_and_which_component_installs_it() {
        let k8up = || ServedResource::readable("k8up.io", "v1", "schedules", "Schedule", true);
        for (served, forbidden, k8up_state, velero_state) in [
            (vec![], None, "NotFound", "NotFound"),
            ([served(), vec![k8up()]].concat(), None, "", ""),
            (
                vec![k8up()],
                Some("schedules.k8up.io"),
                "Forbidden",
                "NotFound",
            ),
            (
                [served(), vec![k8up()]].concat(),
                Some("schedules.k8up.io"),
                "Forbidden",
                "",
            ),
        ] {
            let cluster = MemoryCluster::new(State {
                served,
                forbidden_resources: forbidden.into_iter().map(str::to_owned).collect(),
                ..State::default()
            });
            cluster.update(|s| run_velero(s, "velero"));
            let (status, found) =
                send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
            assert_eq!(status, StatusCode::OK, "{found}");
            assert_eq!(crate::read_error(&found), velero_state);
            let refused: Vec<&Value> = found["errors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| &e["denied"]["group"])
                .collect();
            assert_eq!(refused, forbidden.map(|_| "k8up.io").as_slice(), "{found}");
            let providers: Vec<(&str, &str, &Value)> = found["providers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    (
                        p["module"].as_str().unwrap(),
                        crate::read_error(p),
                        &p["component"],
                    )
                })
                .collect();
            assert_eq!(
                providers,
                [
                    ("k8up", k8up_state, &json!({"id": "k8up", "name": "K8up"})),
                    (
                        "velero",
                        velero_state,
                        &json!({"id": "velero", "name": "Velero"})
                    ),
                ],
                "{found}"
            );
        }
    }

    #[tokio::test]
    async fn the_verdict_says_what_stops_backups_first_then_how_the_newest_went() {
        let paused = || {
            let mut paused = schedule();
            paused.data["spec"]["paused"] = json!(true);
            paused
        };
        let named = |name: &str, default: bool| {
            let mut location = location();
            location.metadata.name = Some(name.to_owned());
            location.data["spec"]["default"] = json!(default);
            location
        };
        let unavailable = || {
            let mut location = location();
            location.data["status"]["phase"] = json!("Unavailable");
            location
        };
        for (objects, state, health, about) in [
            (vec![schedule()], "noLocation", "warn", None),
            (
                vec![unavailable(), schedule()],
                "locationUnavailable",
                "fail",
                None,
            ),
            (vec![location()], "noSchedule", "warn", None),
            (
                vec![named("default", false), schedule()],
                "waiting",
                "progress",
                None,
            ),
            (
                vec![named("other", false), schedule()],
                "noLocation",
                "warn",
                None,
            ),
            (vec![location(), paused()], "paused", "warn", None),
            (vec![location(), schedule()], "waiting", "progress", None),
            (
                vec![location(), schedule(), backup("b1", "Failed")],
                "failed",
                "fail",
                Some("b1"),
            ),
            (
                vec![location(), schedule(), backup("b1", "PartiallyFailed")],
                "partial",
                "warn",
                Some("b1"),
            ),
            (
                vec![location(), paused(), backup("b1", "InProgress")],
                "running",
                "progress",
                Some("b1"),
            ),
            (
                vec![location(), schedule(), backup("b1", "Completed")],
                "ok",
                "ok",
                Some("b1"),
            ),
        ] {
            let (status, found) = send(
                &app(&velero(objects)),
                "GET",
                "/api/v1/cluster/backups",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{found}");
            assert_eq!(found["verdict"]["state"], state);
            assert_eq!(found["verdict"]["health"], health, "{state}");
            assert_eq!(found["verdict"]["backup"].as_str(), about, "{state}");
        }
    }

    #[tokio::test]
    async fn a_location_velero_cannot_use_is_named_with_what_its_check_met() {
        let mut broken = location();
        broken.data["status"] = json!({"phase": "Unavailable",
            "message": "operation error S3: ListObjectsV2, StatusCode: 403, api error AccessDenied"});
        let app = app(&velero(vec![broken, schedule()]));
        let (_, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(
            found["verdict"]["location"],
            json!({"name": "default", "problem": "accessDenied"})
        );
    }

    #[tokio::test]
    async fn an_old_good_backup_is_not_ok_once_a_schedule_makes_no_more() {
        let now = || "2026-12-10T12:00:00Z".parse::<Timestamp>().unwrap();
        let with = |cron: &str, status: Value| {
            let mut schedule = schedule();
            schedule.data["spec"]["schedule"] = json!(cron);
            schedule.data["status"] = status;
            schedule.metadata.creation_timestamp =
                serde_json::from_value(json!("2026-12-01T00:00:00Z")).unwrap();
            schedule
        };
        let last = |time: &str| json!({"phase": "Enabled", "lastBackup": time});
        let refused = json!({"phase": "FailedValidation", "lastBackup": "2026-12-10T03:00:00Z",
                             "validationErrors": ["invalid schedule: end of range (99)"]});
        let ok = json!({"state": "ok", "health": "ok", "backup": "b1"});
        let missed = |since: &str| json!({"state": "missed", "health": "fail", "schedule": "zeabur", "since": since});
        let mut paused = with("0 3 * * *", last("2026-12-07T03:00:00Z"));
        paused.data["spec"]["paused"] = json!(true);
        for (schedule, verdict) in [
            (with("0 3 * * *", last("2026-12-10T03:00:00Z")), ok.clone()),
            (with("0 3 * * *", last("2026-12-09T03:00:00Z")), ok.clone()),
            (
                with("0 3 * * *", last("2026-12-07T03:00:00Z")),
                missed("2026-12-08T03:00:00Z"),
            ),
            (with("0 */6 * * *", last("2026-12-10T06:00:00Z")), ok),
            (
                with("0 */6 * * *", last("2026-12-09T18:00:00Z")),
                missed("2026-12-10T00:00:00Z"),
            ),
            // It never ran, nine days after its creation.
            (
                with("0 3 * * *", json!({"phase": "Enabled"})),
                missed("2026-12-01T03:00:00Z"),
            ),
            (
                with("99 3 * * *", refused),
                json!({"state": "scheduleRefused", "health": "fail", "schedule": "zeabur",
                       "reason": "invalid schedule: end of range (99)"}),
            ),
            (
                with("@every 24h", last("2026-12-07T03:00:00Z")),
                json!({"state": "timesUnknown", "health": "idle", "schedule": "zeabur"}),
            ),
            (paused, json!({"state": "paused", "health": "warn"})),
        ] {
            let cron = schedule.data["spec"]["schedule"].clone();
            let cluster = velero(vec![location(), schedule, backup("b1", "Completed")]);
            let app = TestApi::new(&cluster).with_clock(now).router();
            let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
            assert_eq!(status, StatusCode::OK, "{found}");
            assert_eq!(found["verdict"], verdict, "{cron}");
        }
    }

    #[tokio::test]
    async fn a_new_location_writes_its_keys_to_a_secret_and_no_answer_shows_them() {
        let cluster = velero(vec![]);
        let app = app(&cluster);
        let request = json!({"op": "location", "bucket": "cluster-backups", "prefix": "prod",
            "endpoint": "https://r2.example.com", "region": "auto",
            "accessKeyId": "AKIA1", "secretAccessKey": SECRET_KEY});
        let (planned, done) = applied(&app, &request).await;
        assert!(!shown(&planned).contains(SECRET_KEY), "{planned}");
        assert!(!done.to_string().contains(SECRET_KEY), "{done}");
        let kinds: Vec<(&str, &str)> = planned["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| {
                (
                    w["write"]["type"].as_str().unwrap(),
                    w["target"]["kind"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("create", "Secret"),
                ("create", "Secret"),
                ("create", "BackupStorageLocation")
            ]
        );
        let written = stored(&cluster, "BackupStorageLocation", "default").unwrap();
        assert_eq!(
            written["spec"]["objectStorage"]["bucket"],
            "cluster-backups"
        );
        assert_eq!(written["spec"]["config"]["s3Url"], "https://r2.example.com");
        assert_eq!(
            written["spec"]["credential"],
            json!({"name": "zeabur-backup-credentials", "key": "cloud"})
        );
        assert_eq!(
            written["spec"]["config"]["customerKeyEncryptionSecret"],
            "velero-backup-key/key"
        );
        let key = cluster
            .inspect(|s| s.secret_values["velero/velero-backup-key"]["key"].clone())
            .unwrap();
        assert_eq!(key.len(), 32);
        assert!(
            !planned
                .to_string()
                .contains(&String::from_utf8(key).unwrap())
        );
        let keys = cluster
            .inspect(|s| s.secret_values["velero/zeabur-backup-credentials"]["cloud"].clone())
            .unwrap();
        assert_eq!(
            String::from_utf8(keys).unwrap(),
            format!("[default]\naws_access_key_id=AKIA1\naws_secret_access_key={SECRET_KEY}\n")
        );

        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(crate::read_error(&found), "");
        assert_eq!(found["namespace"], "velero");
        assert_eq!(found["locations"]["items"][0]["bucket"], "cluster-backups");
        assert!(found["locations"]["items"][0].get("phase").is_none());
    }

    #[tokio::test]
    async fn a_new_location_keeps_the_backup_key_that_exists() {
        let key = object(json!({
            "apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": "velero-backup-key", "namespace": "velero",
                         "resourceVersion": "5"},
        }));
        let cluster = velero(vec![key]);
        let app = app(&cluster);
        let request = json!({"op": "location", "bucket": "backups", "endpoint": "http://s3:8333",
            "accessKeyId": "AKIA1", "secretAccessKey": SECRET_KEY});
        let (planned, _) = applied(&app, &request).await;
        let names: Vec<&str> = planned["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["target"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["zeabur-backup-credentials", "default"]);
    }

    #[tokio::test]
    async fn a_component_location_must_be_handed_off_before_backups_edits_it() {
        const BY_HAND: &str = "configuration:\n  backupStorageLocation:\n    - bucket: backups\n";

        let request = json!({"op": "location", "bucket": "other", "endpoint": "https://s3.example.com",
            "accessKeyId": "AKIA1", "secretAccessKey": SECRET_KEY});
        let settings = |spec: Value| {
            object(json!({
                "apiVersion":"helm.cattle.io/v1", "kind":"HelmChartConfig",
                "metadata":{"name":"velero","namespace":"kube-system"},
                "spec":spec
            }))
        };
        let config = |values: Value| settings(json!({"values":values}));
        let explicit = json!({"configuration":{"backupStorageLocation":[{"name":"default","bucket":"backups"}]}});
        for owner in [
            config(explicit),
            config(json!({"configuration":{"backupStorageLocation":[{"bucket":"backups"}]}})),
            settings(json!({"valuesContent": BY_HAND})),
            object(json!({
                "apiVersion":"helm.cattle.io/v1", "kind":"HelmChart",
                "metadata":{"name":"velero","namespace":"kube-system"},
                "spec":{"chart":"velero","valuesContent":BY_HAND}
            })),
        ] {
            let cluster = velero(vec![location(), schedule()]);
            let app = app(&cluster);
            let (status, planned) = plan(&app, &request).await;
            assert_eq!(status, StatusCode::OK, "{planned}");
            cluster.update(|s| {
                s.served.extend([
                    ServedResource::readable(
                        "helm.cattle.io",
                        "v1",
                        "helmcharts",
                        "HelmChart",
                        true,
                    ),
                    ServedResource::readable(
                        "helm.cattle.io",
                        "v1",
                        "helmchartconfigs",
                        "HelmChartConfig",
                        true,
                    ),
                ]);
                s.dynamic.push(owner);
            });
            let (status, problem) = plan(&app, &request).await;
            assert_eq!(status, StatusCode::CONFLICT, "{problem}");
            assert!(problem.to_string().contains("catalog-v4#velero"));
            let (status, problem) = apply(&app, &request, &planned).await;
            assert_eq!(status, StatusCode::CONFLICT, "{problem}");
            assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
            cluster.update(|s| {
                s.dynamic
                    .retain(|o| o.types.as_ref().is_none_or(|t| t.kind != "HelmChartConfig"));
                s.dynamic.push(config(
                    json!({"configuration":{"backupStorageLocation":[]}}),
                ));
            });
            applied(&app, &request).await;
            let stored = stored(&cluster, "BackupStorageLocation", "default").unwrap();
            assert_eq!(stored["spec"]["objectStorage"]["bucket"], "other");
            assert_eq!(
                stored["spec"]["credential"],
                json!({"name":"zeabur-backup-credentials","key":"cloud"})
            );
        }
    }

    #[tokio::test]
    async fn a_location_needs_its_keys_until_it_has_some() {
        let app = app(&velero(vec![]));
        let (status, problem) = plan(
            &app,
            &json!({"op": "location", "bucket": "backups", "endpoint": "http://minio:9000"}),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");

        let cluster = velero(vec![location()]);
        let app = self::app(&cluster);
        let (planned, _) = applied(
            &app,
            &json!({"op": "location", "bucket": "other", "endpoint": "http://minio:9000"}),
        )
        .await;
        assert_eq!(planned["writes"].as_array().unwrap().len(), 1);
        assert_eq!(planned["writes"][0]["write"]["type"], "patch");
        let written = stored(&cluster, "BackupStorageLocation", "default").unwrap();
        assert_eq!(written["spec"]["objectStorage"]["bucket"], "other");
        assert!(written["spec"].get("credential").is_none());
    }

    #[tokio::test]
    async fn the_schedule_asks_for_file_backup_when_the_node_agent_runs() {
        let cluster = velero(vec![location()]);
        let agent: DaemonSet = serde_json::from_value(json!({
            "metadata": {"name": "node-agent", "namespace": "velero"}
        }))
        .unwrap();
        cluster.update(|s| {
            s.objects.get_mut("velero").unwrap().daemon_sets.push(agent);
        });
        let app = app(&cluster);
        applied(
            &app,
            &json!({"op": "schedule", "cron": "0 3 * * *", "keepDays": 14, "namespaces": []}),
        )
        .await;
        let made = stored(&cluster, "Schedule", "zeabur").unwrap();
        assert_eq!(made["spec"]["template"]["defaultVolumesToFsBackup"], true);
    }

    #[tokio::test]
    async fn the_schedule_is_created_paused_and_backed_up_from() {
        let cluster = velero(vec![location()]);
        let app = app(&cluster);
        applied(
            &app,
            &json!({"op": "schedule", "cron": "0 3 * * *", "keepDays": 14,
                    "namespaces": ["shop", "blog"]}),
        )
        .await;
        let made = stored(&cluster, "Schedule", "zeabur").unwrap();
        assert_eq!(
            made["spec"]["template"],
            json!({"includedNamespaces": ["shop", "blog"], "ttl": "336h0m0s",
                   "defaultVolumesToFsBackup": false})
        );

        applied(&app, &json!({"op": "pause", "paused": true})).await;
        let (_, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        let view = &found["schedules"]["items"][0];
        assert_eq!(
            (&view["paused"], &view["keepDays"], &view["zeabur"]),
            (&json!(true), &json!(14), &json!(true))
        );

        let (planned, done) = applied(&app, &json!({"op": "backupNow"})).await;
        let name = done["backup"].as_str().unwrap();
        assert_eq!(planned["backup"], name);
        assert!(name.starts_with("zeabur-"), "{name}");
        let backup = stored(&cluster, "Backup", name).unwrap();
        assert_eq!(
            backup["metadata"]["labels"]["velero.io/schedule-name"],
            "zeabur"
        );
        assert_eq!(backup["spec"], made["spec"]["template"]);
    }

    #[tokio::test]
    async fn a_plan_the_schedule_moved_past_is_refused() {
        let cluster = velero(vec![location(), schedule()]);
        let app = app(&cluster);
        let pause = json!({"op": "pause", "paused": true});
        let (status, planned) = plan(&app, &pause).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        cluster.update(|s| {
            let schedule = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.name.as_deref() == Some("zeabur"))
                .unwrap();
            schedule.metadata.resource_version = Some("9".to_owned());
        });
        let (status, problem) = apply(&app, &pause, &planned).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(
            stored(&cluster, "Schedule", "zeabur").unwrap()["spec"].get("paused"),
            None
        );
    }

    #[tokio::test]
    async fn a_write_rbac_refuses_names_the_right_it_needs() {
        let cluster = velero(vec![location(), schedule()]);
        cluster.update(|s| {
            s.forbidden_writes.insert("Schedule/zeabur".to_owned());
        });
        let app = app(&cluster);
        let pause = json!({"op": "pause", "paused": true});
        let (status, problem) = plan(&app, &pause).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(
            problem["denied"],
            json!({"verb": "patch", "group": "velero.io", "resource": "schedules",
                   "name": "zeabur", "namespace": "velero"})
        );
    }

    #[tokio::test]
    async fn backups_are_listed_newest_first_with_why_one_failed_and_how_big_each_is() {
        let backup = |name: &str, started: &str, status: Value| {
            let mut status = status;
            status["startTimestamp"] = json!(started);
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": name, "namespace": "velero",
                             "labels": {"velero.io/schedule-name": "zeabur"}},
                "spec": {"includedNamespaces": ["*"]}, "status": status
            }))
        };
        let cluster = velero(vec![
            location(),
            schedule(),
            backup(
                "zeabur-20261022030000",
                "2026-10-22T03:00:00Z",
                json!({"phase": "Completed", "expiration": "2026-10-29T03:00:00Z"}),
            ),
            backup(
                "zeabur-20261023030000",
                "2026-10-23T03:00:00Z",
                json!({"phase": "Failed", "failureReason":
                    "backup storage location default is unavailable"}),
            ),
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "PodVolumeBackup",
                "metadata": {"name": "pvb-1", "namespace": "velero",
                             "labels": {"velero.io/backup-name": "zeabur-20261022030000"}},
                "spec": {"backupStorageLocation": "default", "node": "node-1", "volume": "data",
                         "pod": {"name": "api-0", "namespace": "shop"}, "repoIdentifier": ""},
                "status": {"progress": {"bytesDone": 2048}}
            })),
        ]);
        let app = app(&cluster);
        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let names: Vec<&str> = found["backups"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["zeabur-20261023030000", "zeabur-20261022030000"]);
        assert_eq!(found["backups"]["items"][0]["failure"], "other");
        assert_eq!(
            found["backups"]["items"][0]["reason"],
            "backup storage location default is unavailable"
        );
        assert_eq!(found["backups"]["items"][1]["bytes"], 2048);
        assert_eq!(found["totalBackups"], 2);
        assert_eq!(found["canChange"], json!({"allowed": true}));
        assert_eq!(found["canRestore"], json!({"allowed": true}));
    }

    #[tokio::test]
    async fn who_may_change_schedules_may_not_restore_without_its_own_right() {
        let cluster = MemoryCluster::new(State {
            served: served(),
            dynamic: vec![location(), schedule()],
            refused_rights: ["create restores".to_owned()].into(),
            ..State::default()
        });
        cluster.update(|s| run_velero(s, "velero"));
        let (status, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["canChange"], json!({"allowed": true}));
        assert_eq!(
            found["canRestore"],
            json!({"allowed": false, "denied": true})
        );
    }

    #[tokio::test]
    async fn an_object_that_does_not_match_its_definition_is_a_marked_row_that_counts_for_nothing()
    {
        let mut broken = backup("bad", "Failed");
        broken.data["spec"]["includedNamespaces"] = json!("shop");
        let (status, found) = send(
            &app(&velero(vec![
                location(),
                schedule(),
                backup("good", "Completed"),
                broken,
            ])),
            "GET",
            "/api/v1/cluster/backups",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let rows = found["backups"]["items"].as_array().unwrap();
        let row = |name: &str| rows.iter().find(|b| b["name"] == name).unwrap();
        assert_eq!(row("bad")["error"]["reason"], "Invalid");
        assert_eq!(
            row("bad")["error"]["details"]["causes"][0]["reason"],
            "FieldValueInvalid"
        );
        assert_eq!(row("bad")["outcome"], "unknown");
        assert!(row("good").get("error").is_none());
        assert_eq!(found["totalBackups"], 1);
        assert_eq!(found["verdict"]["state"], "unknown");
        assert_eq!(found["verdict"]["error"]["reason"], "Invalid");
        assert!(found["verdict"].get("backup").is_none());
    }

    #[tokio::test]
    async fn a_size_with_an_unreadable_volume_backup_is_unknown_not_the_readable_half() {
        let volume = |name: &str, bytes: i64| {
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "PodVolumeBackup",
                "metadata": {"name": name, "namespace": "velero",
                    "labels": {"velero.io/backup-name": "good"}},
                "spec": {"node": "n", "pod": {"name": "p", "namespace": "shop"},
                    "volume": "data", "backupStorageLocation": "default",
                    "repoIdentifier": "r", "tags": {}},
                "status": {"progress": {"bytesDone": bytes, "totalBytes": bytes}}
            }))
        };
        let mut broken = volume("pvb-2", 7);
        broken.data["status"]["progress"]["bytesDone"] = json!("seven");
        let cluster = velero(vec![
            location(),
            schedule(),
            backup("good", "Completed"),
            volume("pvb-1", 5),
            broken,
        ]);
        let (status, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let row = &found["backups"]["items"][0];
        assert_eq!(row["name"], "good");
        assert!(row.get("bytes").is_none(), "{row}");
        assert_eq!(row["bytesErrors"][0]["reason"], "Invalid");
        assert_eq!(row["bytesErrors"][0]["details"]["name"], "pvb-2");
    }

    #[tokio::test]
    async fn velero_in_another_namespace_is_found_even_when_its_objects_do_not_read() {
        let mut location = location();
        location.metadata.namespace = Some("backup-tools".to_owned());
        location.data["spec"]["objectStorage"] = json!("bucket");
        let mut schedule = schedule();
        schedule.metadata.namespace = Some("backup-tools".to_owned());
        schedule.data["spec"]["schedule"] = json!(5);
        let (status, found) = send(
            &app(&velero_in("backup-tools", vec![location, schedule])),
            "GET",
            "/api/v1/cluster/backups",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["namespace"], "backup-tools");
        assert_eq!(
            found["schedules"]["items"][0]["error"]["reason"], "Invalid",
            "{found}"
        );
        assert_eq!(found["schedules"]["items"][0]["zeabur"], true);
    }

    fn backup(name: &str, phase: &str) -> DynamicObject {
        object(json!({
            "apiVersion": "velero.io/v1", "kind": "Backup",
            "metadata": {"name": name, "namespace": "velero", "resourceVersion": "4"},
            "spec": {"includedNamespaces": ["shop", "blog"]}, "status": {"phase": phase}
        }))
    }

    /// The projects of an answer, by name.
    fn names(answer: &Value) -> Vec<&str> {
        answer["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["project"].as_str())
            .collect()
    }

    fn namespace(name: &str, labels: &Value) -> Namespace {
        serde_json::from_value(json!({
            "metadata": {"name": name, "resourceVersion": "2", "labels": labels}
        }))
        .unwrap()
    }

    fn ingress(name: &str, namespace: &str, host: &str, labels: &Value) -> Ingress {
        serde_json::from_value(json!({
            "metadata": {"name": name, "namespace": namespace, "uid": format!("uid-{name}"),
                         "resourceVersion": "5", "labels": labels},
            "spec": {"rules": [{"host": host}]}
        }))
        .unwrap()
    }

    const KEY: &str = "kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk";

    fn gzip(data: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    /// Velero's archive of a backup that holds `objects` (Ingresses and Namespaces), at the paths
    /// Velero writes.
    fn contents(objects: &[Value]) -> Vec<u8> {
        let mut archive = tar::Builder::new(Vec::new());
        for object in objects {
            let name = object["metadata"]["name"].as_str().unwrap();
            let body = serde_json::to_vec(object).unwrap();
            for folder in ["", "v1-preferredversion/"] {
                let path = object["metadata"]["namespace"].as_str().map_or_else(
                    || format!("resources/namespaces/{folder}cluster/{name}.json"),
                    |namespace| {
                        format!(
                            "resources/ingresses.networking.k8s.io/{folder}namespaces/{namespace}/{name}.json"
                        )
                    },
                );
                let mut header = tar::Header::new_gnu();
                header.set_size(body.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                archive
                    .append_data(&mut header, path, body.as_slice())
                    .unwrap();
            }
        }
        gzip(&archive.into_inner().unwrap())
    }

    fn namespace_in_backup(name: &str, labels: &Value) -> Value {
        json!({"apiVersion": "v1", "kind": "Namespace",
               "metadata": {"name": name, "labels": labels}})
    }

    fn route(namespace: &str, name: &str, host: &str) -> Value {
        json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
               "metadata": {"name": name, "namespace": namespace},
               "spec": {"rules": [{"host": host}]}})
    }

    /// The store of every backup: each holds the projects `shop`, `blog` and `wiki` and the
    /// namespaces `scratch` and `kube-system`. Velero signs URLs to it.
    async fn backup_store(cluster: &MemoryCluster) -> tokio::task::JoinHandle<()> {
        let list = json!({
            "v1/Service": ["shop/api", "shop/postgres", "blog/web"],
            "v1/Secret": ["shop/postgres-app"],
            "batch/v1/CronJob": ["shop/nightly"],
            "networking.k8s.io/v1/Ingress": ["shop/web", "blog/web"],
            "apps/v1/Deployment": ["shop/web"],
            "v1/Namespace": ["blog", "kube-system", "scratch", "shop", "wiki"]
        });
        let project = json!({"zeabur.com/project": "true"});
        let files = vec![
            (
                "-resource-list.json.gz",
                gzip(&serde_json::to_vec(&list).unwrap()),
            ),
            (
                ".tar.gz",
                contents(&[
                    route("shop", "web", "shop.example.com"),
                    route("blog", "web", "blog.example.com"),
                    namespace_in_backup("blog", &project),
                    namespace_in_backup("shop", &project),
                    namespace_in_backup("wiki", &project),
                    namespace_in_backup("scratch", &json!({})),
                    namespace_in_backup("kube-system", &json!({})),
                ]),
            ),
        ];
        let location = store(KEY, files).await;
        let base = location.data["spec"]["config"]["s3Url"]
            .as_str()
            .unwrap()
            .to_owned();
        cluster.update(|s| {
            s.dynamic.retain(|o| {
                o.types
                    .as_ref()
                    .is_none_or(|t| t.kind != "BackupStorageLocation")
            });
            s.dynamic.push(location);
            s.secret_values.insert(
                "velero/velero-backup-key".to_owned(),
                [("key".to_owned(), KEY.as_bytes().to_vec())].into(),
            );
        });
        sign_downloads(cluster, base)
    }

    /// Velero, and the project `shop` with a route.
    fn with_shop() -> MemoryCluster {
        let cluster = velero(vec![
            location(),
            schedule(),
            backup("zeabur-1", "Completed"),
            backup("zeabur-2", "InProgress"),
        ]);
        let deployment: Deployment = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"selector": {}, "template": {"spec": {"containers": [{"name": "web"}]}}}
        }))
        .unwrap();
        cluster.update(|s| {
            s.namespaces = vec![
                namespace(
                    "shop",
                    &json!({"zeabur.com/project": "true",
                           "pod-security.kubernetes.io/enforce": "baseline"}),
                ),
                namespace("other", &json!({})),
            ];
            s.objects.insert(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![deployment],
                    ingresses: vec![ingress("web", "shop", "shop.example.com", &json!({}))],
                    ..NamespaceObjects::default()
                },
            );
        });
        cluster
    }

    fn strings(value: &Value) -> Vec<&str> {
        value
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect()
    }

    #[tokio::test]
    async fn schedule_requires_five_valid_numeric_fields() {
        let app = app(&with_shop());
        for cron in ["99 3 * * *", "@daily", "0 */0 * * *", "0 3 * * 1,,2"] {
            let (status, problem) = plan(&app, &json!({"op":"schedule","cron":cron})).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        }
    }

    #[tokio::test]
    async fn restore_checks_exclusions_and_resolves_patterns_from_inventory() {
        let cluster = with_shop();
        let _velero = backup_store(&cluster).await;
        let request = json!({"op":"restore","backup":"zeabur-1","namespace":"shop","into":"copy"});
        let filters = |spec| {
            cluster.update(|s| {
                s.dynamic
                    .iter_mut()
                    .find(|obj| obj.metadata.name.as_deref() == Some("zeabur-1"))
                    .unwrap()
                    .data["spec"] = spec;
            });
        };
        filters(json!({"includedNamespaces":["*"],"excludedNamespaces":["shop"]}));
        assert_eq!(
            plan(&app(&cluster), &request).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        filters(json!({"includedResources":["configmaps"]}));
        assert_eq!(
            plan(&app(&cluster), &request).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        filters(json!({"includedNamespaces":["sh*"]}));
        let (status, body) = plan(&app(&cluster), &request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["copy"]["inventory"].is_object());
        for name in ["", "shop-absent"] {
            let mut missing = request.clone();
            missing["namespace"] = json!(name);
            assert_eq!(
                plan(&app(&cluster), &missing).await.0,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }

    #[tokio::test]
    async fn a_backup_goes_into_a_new_project_while_the_original_runs() {
        let cluster = with_shop();
        let _velero = backup_store(&cluster).await;
        let app = app(&cluster);
        let request = json!({"op": "restore", "backup": "zeabur-1", "namespace": "shop", "into": " shop-copy "});
        let (planned, done) = applied(&app, &request).await;
        let copy = &planned["copy"];
        assert_eq!(copy["sameName"], false);
        assert_eq!(copy["into"], "shop-copy");
        // What the plan lists comes from the backup, not from the running project.
        assert_eq!(
            copy["inventory"],
            json!({"cronJobs": ["nightly"], "routes": ["Ingress/web"]})
        );

        let name = done["restore"].as_str().unwrap();
        let made = stored(&cluster, "Restore", name).unwrap();
        assert_eq!(
            made["spec"]["namespaceMapping"],
            json!({"shop": "shop-copy"})
        );
        assert_eq!(made["spec"]["includedNamespaces"], json!(["shop"]));
        // The copy takes no hostname from the original, which still serves it.
        let held = strings(&made["spec"]["excludedResources"]);
        for kind in [
            "ingresses.networking.k8s.io",
            "httproutes.gateway.networking.k8s.io",
            "certificates.cert-manager.io",
        ] {
            assert!(held.contains(&kind), "{held:?}");
        }
        assert_eq!(
            made["spec"]["resourceModifier"],
            json!({"kind": "ConfigMap", "name": name})
        );
        let modifier = cluster
            .inspect(|s| {
                s.objects.get("velero").and_then(|o| {
                    o.config_maps
                        .iter()
                        .find(|c| c.metadata.name.as_deref() == Some(name))
                        .cloned()
                })
            })
            .flatten()
            .expect("the resource modifier");
        let rules = &modifier.data.as_ref().unwrap()["cronjobs.yaml"];
        assert!(rules.contains("groupResource: cronjobs.batch"), "{rules}");
        assert!(rules.contains("- shop\n"), "{rules}");
        let owner = &zeabur_graph::OwnerGraph::references(&modifier.metadata)[0];
        assert_eq!(
            (owner.kind.as_str(), owner.name.as_str(), Some(&owner.uid)),
            (
                "Restore",
                name,
                made["metadata"]["uid"].as_str().map(str::to_owned).as_ref()
            )
        );

        let labels = cluster
            .inspect(|s| {
                s.namespaces
                    .iter()
                    .find(|n| n.metadata.name.as_deref() == Some("shop-copy"))
                    .and_then(|n| n.metadata.labels.clone())
            })
            .flatten()
            .expect("the new project");
        assert_eq!(labels["zeabur.com/project"], "true");
        assert_eq!(labels["pod-security.kubernetes.io/enforce"], "baseline");
        assert_eq!(labels["pod-security.kubernetes.io/warn"], "restricted");
        let (_, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(found["restores"]["items"][0]["into"], "shop-copy");

        for (request, status) in [
            (
                json!({"op": "restore", "backup": "zeabur-1", "namespace": "shop"}),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                json!({"op": "restore", "backup": "zeabur-1", "namespace": "shop", "into": "shop"}),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                json!({"op": "restore", "backup": "zeabur-1", "namespace": "shop", "into": "other"}),
                StatusCode::CONFLICT,
            ),
            (
                json!({"op": "restore", "backup": "zeabur-2", "namespace": "shop", "into": "x"}),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                json!({"op": "restore", "backup": "zeabur-1", "namespace": "payments", "into": "x"}),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
        ] {
            let (got, problem) = plan(&app, &request).await;
            assert_eq!(got, status, "{request} {problem}");
        }
    }

    #[tokio::test]
    async fn a_namespace_that_is_gone_comes_back_under_its_own_name_without_its_routes() {
        let cluster = velero(vec![
            location(),
            schedule(),
            backup("zeabur-1", "Completed"),
        ]);
        let _velero = backup_store(&cluster).await;
        let app = app(&cluster);
        let (planned, done) = applied(
            &app,
            &json!({"op": "restore", "backup": "zeabur-1", "namespace": "blog",
                    "into": "ignored"}),
        )
        .await;
        assert_eq!(planned["copy"]["sameName"], true);
        assert_eq!(planned["copy"]["into"], "blog");
        assert_eq!(
            planned["copy"]["inventory"]["routes"],
            json!(["Ingress/web"])
        );
        let kinds: Vec<&str> = planned["writes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|w| w["target"]["kind"].as_str())
            .collect();
        assert_eq!(kinds, ["Namespace", "Restore"]);
        let made = stored(&cluster, "Restore", done["restore"].as_str().unwrap()).unwrap();
        assert_eq!(made["spec"]["includedNamespaces"], json!(["blog"]));
        assert!(
            strings(&made["spec"]["excludedResources"]).contains(&"ingresses.networking.k8s.io")
        );
        assert_eq!(made["spec"].get("resourceModifier"), None);
        assert_eq!(made["spec"].get("namespaceMapping"), None);
    }

    #[tokio::test]
    async fn a_deleted_project_comes_back_with_its_namespace_unless_one_was_made_meanwhile() {
        let cluster = with_shop();
        let _velero = backup_store(&cluster).await;
        let app = app(&cluster);
        let request = json!({"op": "restore", "backup": "zeabur-1", "namespace": "blog"});
        let (status, planned) = plan(&app, &request).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        cluster.update(|s| {
            s.namespaces
                .push(namespace("blog", &json!({"team": "other"})));
        });
        let (status, refused) = apply(&app, &request, &planned).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(
            stored(&cluster, "Restore", planned["restore"].as_str().unwrap()),
            None
        );

        // Velero leaves a namespace that exists as it is, so the plan brings back its labels.
        cluster.update(|s| {
            s.namespaces
                .retain(|n| n.metadata.name.as_deref() != Some("blog"));
        });
        let (_, done) = applied(&app, &request).await;
        let restore = stored(&cluster, "Restore", done["restore"].as_str().unwrap()).unwrap();
        assert_eq!(restore["spec"]["backupName"], "zeabur-1");
        assert_eq!(restore["spec"]["includedNamespaces"], json!(["blog"]));
        let made = cluster
            .inspect(|s| {
                s.namespaces
                    .iter()
                    .find(|n| n.metadata.name.as_deref() == Some("blog"))
                    .cloned()
            })
            .flatten()
            .unwrap();
        let labels = made.metadata.labels.unwrap();
        assert_eq!(labels["zeabur.com/project"], "true");
    }

    #[tokio::test]
    async fn a_whole_cluster_backup_offers_the_projects_it_holds_that_are_gone_until_one_is_made() {
        let cluster = with_shop();
        cluster.update(|s| {
            s.dynamic.push(object(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": "zeabur-all", "namespace": "velero", "resourceVersion": "4"},
                "spec": {"includedNamespaces": ["*"]},
                "status": {"phase": "Completed", "startTimestamp": "2026-12-02T03:00:00Z"}
            })));
        });
        let _velero = backup_store(&cluster).await;
        let app = app(&cluster);
        let (status, gone) = send(
            &app,
            "GET",
            "/api/v1/cluster/backups/deleted-projects",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{gone}");
        assert_eq!(names(&gone), ["blog", "wiki"], "{gone}");
        assert_eq!(gone["items"][1]["points"][0]["backup"], "zeabur-all");

        cluster.update(|s| s.namespaces.push(namespace("blog", &json!({}))));
        let (_, gone) = send(
            &app,
            "GET",
            "/api/v1/cluster/backups/deleted-projects",
            None,
        )
        .await;
        assert_eq!(names(&gone), ["wiki"], "{gone}");

        // Any one backup says what it can bring back, however old it is.
        let of = |backup: &str| format!("/api/v1/cluster/backups/{backup}/projects");
        let (status, held) = send(&app, "GET", &of("zeabur-all"), None).await;
        assert_eq!(status, StatusCode::OK, "{held}");
        assert_eq!(held["point"]["backup"], "zeabur-all");
        assert_eq!(held["deleted"], json!(["wiki"]), "{held}");
        assert_eq!(held["errors"], json!([]), "{held}");
        let (status, _) = send(&app, "GET", &of("none"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (planned, _) = applied(
            &app,
            &json!({"op": "restore", "backup": "zeabur-all", "namespace": "wiki"}),
        )
        .await;
        assert_eq!(planned["copy"]["sameName"], true);
    }

    #[tokio::test]
    async fn a_backup_made_with_another_key_says_so_before_a_restore() {
        let cluster = with_shop();
        let mut earlier = backup("earlier-1", "Completed");
        earlier.data["status"]["startTimestamp"] = json!("2026-12-01T03:00:00Z");
        cluster.update(|s| s.dynamic.push(earlier));
        let _velero = backup_store(&cluster).await;
        let app = app(&cluster);
        for request in [
            json!({"op": "restore", "backup": "earlier-1", "namespace": "shop", "into": "shop-2"}),
            json!({"op": "restore", "backup": "earlier-1", "namespace": "blog"}),
            json!({"op": "attachDomains", "backup": "earlier-1", "namespace": "shop"}),
        ] {
            let (_, problem) = plan(&app, &request).await;
            assert_eq!(problem["code"], "backup_key", "{request}: {problem}");
        }
        let (_, problem) = send(
            &app,
            "GET",
            "/api/v1/cluster/backups/earlier-1/projects",
            None,
        )
        .await;
        assert_eq!(problem["code"], "backup_key", "{problem}");
        let shop =
            json!({"op": "restore", "backup": "zeabur-1", "namespace": "shop", "into": "shop-2"});
        let (status, planned) = plan(&app, &shop).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
    }

    #[tokio::test]
    async fn the_oldest_backup_tells_whether_an_earlier_key_is_still_needed() {
        let made = |name: &str, day: u32| {
            let mut made = backup(name, "Completed");
            made.data["status"]["startTimestamp"] = json!(format!("2026-12-{day:02}T03:00:00Z"));
            made
        };
        let deleted = "/api/v1/cluster/backups/deleted-projects";
        // The oldest is among those searched for deleted projects, or older than them.
        for later in [1, 18] {
            let cluster = with_shop();
            cluster.update(|s| {
                s.dynamic
                    .extend((2..2 + later).map(|day| made(&format!("later-{day}"), day)));
            });
            let _velero = backup_store(&cluster).await;
            let app = app(&cluster);
            let (_, found) = send(&app, "GET", deleted, None).await;
            assert_eq!(found["otherKey"], false, "{found}");
            cluster.update(|s| s.dynamic.push(made("earlier-1", 1)));
            let (_, found) = send(&app, "GET", deleted, None).await;
            assert_eq!(found["otherKey"], true, "{found}");
            assert_eq!(found["errors"], json!([]), "{found}");
        }
    }

    #[tokio::test]
    async fn the_oldest_backup_that_could_not_be_checked_is_an_error_once() {
        let cluster = with_shop();
        let _velero = backup_store(&cluster).await;
        cluster.update(|s| {
            let mut oldest = backup("zeabur-0", "Completed");
            oldest.data["status"]["startTimestamp"] = json!("2026-12-01T03:00:00Z");
            s.dynamic.push(oldest);
        });
        let app = app(&cluster);
        // The backup key can't be read.
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let deleted = "/api/v1/cluster/backups/deleted-projects";
        let (_, found) = send(&app, "GET", deleted, None).await;
        assert_eq!(found["otherKey"], false, "{found}");
        assert_eq!(found["errors"][0]["code"], 403, "{found}");
        assert_eq!(found["errors"].get(1), None, "{found}");
    }

    #[tokio::test]
    async fn backups_in_the_bucket_that_velero_cannot_read_are_not_all_well() {
        let mut bucket = location();
        bucket.data["spec"]["config"]["customerKeyEncryptionSecret"] =
            json!("velero-backup-key/key");
        bucket.data["status"]["lastSyncedTime"] = json!(crate::support::now().to_string());
        let cluster = velero(vec![bucket, schedule(), backup("zeabur-1", "Completed")]);
        let app = app(&cluster);
        let url = "/api/v1/cluster/backups";
        cluster.update(|s| {
            s.objects.get_mut("velero").unwrap().pods.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "velero-0", "namespace": "velero", "labels": {"name": "velero"}},
                    "spec": {"containers": [{"name": "velero"}]},
                    "status": {"phase": "Running"}
                }))
                .unwrap(),
            );
        });
        let (_, found) = send(&app, "GET", url, None).await;
        assert_eq!(found["verdict"]["state"], "ok", "{found}");

        cluster.update(|s| {
            let refused = |backup: &str| {
                format!(
                    "time=\"2026-12-29T03:00:01Z\" level=error \
                     msg=\"Error checking backup exist from backup store\" backup={backup} \
                     backupLocation=velero/default controller=backup-sync \
                     error=\"operation error S3: HeadObject, https response error \
                     StatusCode: 403, RequestID: 1, HostID: , api error Forbidden: Forbidden\"\n"
                )
            };
            // Velero read `zeabur-1` after this line.
            s.logs.insert(
                "velero/velero-0".to_owned(),
                refused("zeabur-0") + &refused("zeabur-1"),
            );
        });
        let (_, found) = send(&app, "GET", url, None).await;
        assert_eq!(
            found["verdict"],
            json!({"state": "otherKey", "health": "warn"})
        );
        assert_eq!(found["unread"][0]["name"], "zeabur-0", "{found}");
        assert_eq!(found["unread"][0]["otherKey"], true, "{found}");
        assert_eq!(found["unread"].get(1), None, "{found}");

        // Only the start of a very long log is read.
        cluster.update(|s| {
            let log = s.logs.get_mut("velero/velero-0").unwrap();
            log.push_str(&"level=info msg=\"Backing up item\"\n".repeat(1 << 18));
        });
        let (_, found) = send(&app, "GET", url, None).await;
        assert_eq!(found["unread"][0]["name"], "zeabur-0", "{found}");
        assert_eq!(found["errors"][0]["code"], 503, "{found}");

        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("pods/log".to_owned());
        });
        let (_, found) = send(&app, "GET", url, None).await;
        assert_eq!(found["errors"][0]["code"], 403, "{found}");
    }

    #[tokio::test]
    async fn domains_come_back_from_the_backup_unless_another_project_serves_them() {
        let cluster = with_shop();
        cluster.update(|s| {
            s.namespaces.push(namespace("blog", &json!({})));
        });
        let _velero = backup_store(&cluster).await;
        let app = app(&cluster);

        let home = json!({"op": "attachDomains", "backup": "zeabur-1", "namespace": "blog"});
        let (planned, done) = applied(&app, &home).await;
        assert_eq!(planned["hosts"], json!(["blog.example.com"]));
        assert_eq!(planned.get("held"), None);
        let made = stored(&cluster, "Restore", done["restore"].as_str().unwrap()).unwrap();
        assert_eq!(
            made["spec"],
            json!({"backupName": "zeabur-1", "includedNamespaces": ["blog"],
                   "includedResources": ["ingresses.networking.k8s.io",
                                         "httproutes.gateway.networking.k8s.io"]})
        );
        let (_, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        let listed = found["restores"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == done["restore"])
            .unwrap();
        assert_eq!(listed["resources"][0], "ingresses.networking.k8s.io");

        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.ingresses
                .push(ingress("taken", "shop", "blog.example.com", &json!({})));
        });
        let (status, planned) = plan(&app, &home).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(
            planned["held"],
            json!([{"host": "blog.example.com", "project": "shop"}])
        );
        assert_eq!(planned["writes"], json!([]));
        assert_eq!(planned.get("restore"), None);
        let (status, done) = apply(&app, &home, &planned).await;
        assert_eq!(status, StatusCode::OK, "{done}");
        assert_eq!(done["written"], json!([]));

        cluster.update(|s| {
            s.namespaces
                .retain(|n| n.metadata.name.as_deref() != Some("blog"));
        });
        let (status, problem) = plan(&app, &home).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
    }

    /// A store at 127.0.0.1 that answers, only with the customer key `key`, the body of the first
    /// of `files` whose suffix ends the path, and the location of it. Backups named `earlier-…`
    /// were made with another key: a real store refuses them the same way.
    async fn store(key: &'static str, files: Vec<(&'static str, Vec<u8>)>) -> DynamicObject {
        use axum::extract::Path;
        use axum::http::HeaderMap;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let files = std::sync::Arc::new(files);
        let app = Router::new().route(
            "/{*path}",
            axum::routing::get(
                move |Path(path): Path<String>, headers: HeaderMap| async move {
                    let body = files
                        .iter()
                        .find(|(suffix, _)| path.ends_with(suffix))
                        .map_or_default(|(_, body)| body.clone());
                    let sent = |name: &str| {
                        headers
                            .get(name)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or_default()
                            .to_owned()
                    };
                    let encoded =
                        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, key);
                    if sent("x-amz-server-side-encryption-customer-algorithm") != "AES256"
                        || sent("x-amz-server-side-encryption-customer-key-md5").is_empty()
                    {
                        (StatusCode::BAD_REQUEST, Vec::new())
                    } else if sent("x-amz-server-side-encryption-customer-key") != encoded
                        || path.contains("/earlier-")
                    {
                        let refused = "<Error><Code>AccessDenied</Code>\
                                       <Message>Access Denied.</Message></Error>";
                        (StatusCode::FORBIDDEN, refused.into())
                    } else {
                        (StatusCode::OK, body)
                    }
                },
            ),
        );
        tokio::spawn(async move { axum::serve(listener, app).await });
        object(json!({
            "apiVersion": "velero.io/v1", "kind": "BackupStorageLocation",
            "metadata": {"name": "default", "namespace": "velero", "resourceVersion": "3"},
            "spec": {"provider": "aws", "default": true,
                     "objectStorage": {"bucket": "backups"},
                     "config": {"region": "us-east-1",
                                "s3Url": format!("http://127.0.0.1:{port}"),
                                "customerKeyEncryptionSecret": "velero-backup-key/key"}}
        }))
    }

    /// Plays Velero: signs a URL for every `DownloadRequest` at `base`.
    fn sign_downloads(cluster: &MemoryCluster, base: String) -> tokio::task::JoinHandle<()> {
        let cluster = cluster.clone();
        tokio::spawn(async move {
            loop {
                cluster.update(|s| {
                    for request in s.dynamic.iter_mut().filter(|o| {
                        o.types.as_ref().is_some_and(|t| t.kind == "DownloadRequest")
                    }) {
                        let target = &request.data["spec"]["target"];
                        let backup = target["name"].as_str().unwrap_or_default().to_owned();
                        let file = match target["kind"].as_str() {
                            Some("BackupResourceList") => "-resource-list.json.gz",
                            _ => ".tar.gz",
                        };
                        request.data["status"] = json!({
                            "phase": "Processed",
                            "downloadURL": format!("{base}/backups/backups/{backup}/{backup}{file}?X-Amz-Signature=x"),
                            "expiration": "2026-10-25T00:10:00Z"
                        });
                    }
                });
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
    }

    #[tokio::test]
    async fn a_backup_downloads_through_zeabur_with_its_key_and_no_url_reaches_the_page() {
        let location = store(KEY, vec![(".tar.gz", b"tarball".to_vec())]).await;
        let base = location.data["spec"]["config"]["s3Url"]
            .as_str()
            .unwrap()
            .to_owned();
        let cluster = velero(vec![location, schedule(), backup("zeabur-1", "Completed")]);
        cluster.update(|s| {
            s.secret_values.insert(
                "velero/velero-backup-key".to_owned(),
                [("key".to_owned(), KEY.as_bytes().to_vec())].into(),
            );
        });
        let velero = sign_downloads(&cluster, base.clone());
        let app = app(&cluster);
        let request = axum::http::Request::get("/api/v1/cluster/backups/zeabur-1/download")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = tower::ServiceExt::oneshot(app.clone(), request)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()["content-disposition"]
                .to_str()
                .unwrap()
                .contains("zeabur-1.tar.gz")
        );
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        assert_eq!(&bytes[..], b"tarball");

        // A second download in the same second makes its own request. The person needs no right to
        // the schedules.
        cluster.update(|s| {
            for refused in [&mut s.forbidden_resources, &mut s.forbidden_in_namespaces] {
                refused.insert("schedules.velero.io".to_owned());
            }
        });
        let request = axum::http::Request::get("/api/v1/cluster/backups/zeabur-1/download")
            .body(axum::body::Body::empty())
            .unwrap();
        let again = tower::ServiceExt::oneshot(app.clone(), request)
            .await
            .unwrap();
        assert_eq!(again.status(), StatusCode::OK);

        // A URL to another host is not fetched.
        velero.abort();
        assert!(velero.await.is_err_and(|e| e.is_cancelled()));
        let _other = sign_downloads(&cluster, "http://127.0.0.2:9".to_owned());
        let (status, problem) = send(
            &app,
            "GET",
            "/api/v1/cluster/backups/zeabur-1/download",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{problem}");
        assert!(
            !problem.to_string().contains("X-Amz-Signature"),
            "{problem}"
        );
    }

    /// As Velero does with `spec.objectStorage.caCertRef`.
    #[tokio::test]
    async fn a_backup_downloads_from_a_store_whose_ca_the_location_names() {
        use zeabur_test_support::tls::{ca_a, ca_b, serve};

        let base = format!("https://{}", serve().await);
        let mut location = location();
        location.data["spec"]["objectStorage"]["caCertRef"] =
            json!({"name": "zeabur-backup-ca", "key": "ca.crt"});
        location.data["spec"]["config"] = json!({"region": "us-east-1", "s3Url": base});
        let cluster = velero(vec![location, schedule(), backup("zeabur-1", "Completed")]);
        let _velero = sign_downloads(&cluster, base);
        let app = app(&cluster);
        for (ca, status) in [
            (ca_a(), StatusCode::OK),
            (ca_b(), StatusCode::SERVICE_UNAVAILABLE),
        ] {
            cluster.update(|s| {
                s.secret_values.insert(
                    "velero/zeabur-backup-ca".to_owned(),
                    [("ca.crt".to_owned(), ca.as_bytes().to_vec())].into(),
                );
            });
            let request = axum::http::Request::get("/api/v1/cluster/backups/zeabur-1/download")
                .body(axum::body::Body::empty())
                .unwrap();
            let response = tower::ServiceExt::oneshot(app.clone(), request)
                .await
                .unwrap();
            assert_eq!(response.status(), status);
        }
    }

    #[tokio::test]
    async fn a_backup_is_used_only_from_the_location_it_names() {
        let mut gone = backup("zeabur-1", "Completed");
        gone.data["spec"]["storageLocation"] = json!("earlier");
        let location = store(KEY, Vec::new()).await;
        let cluster = velero(vec![location, schedule(), gone]);
        let app = app(&cluster);
        let download = "/api/v1/cluster/backups/zeabur-1/download";
        let restore = json!({"op": "restore", "backup": "zeabur-1", "namespace": "shop", "into": "shop-copy"});
        for (method, url, body) in [
            ("GET", download, None),
            ("POST", "/api/v1/cluster/backups/plan", Some(&restore)),
        ] {
            let (status, problem) = send(&app, method, url, body).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{url}: {problem}");
            let detail = problem["detail"].as_str().unwrap();
            assert!(detail.contains("location earlier"), "{url}: {detail}");
        }
    }

    /// The answer to a download of `zeabur-1`, and how long it took.
    async fn downloaded(cluster: &MemoryCluster) -> (StatusCode, Value, std::time::Duration) {
        let asked = tokio::time::Instant::now();
        let (status, answer) = send(
            &app(cluster),
            "GET",
            "/api/v1/cluster/backups/zeabur-1/download",
            None,
        )
        .await;
        (status, answer, asked.elapsed())
    }

    fn finished() -> MemoryCluster {
        velero(vec![
            location(),
            schedule(),
            backup("zeabur-1", "Completed"),
        ])
    }

    /// A person who may create a `DownloadRequest` but not read it back is told the right they
    /// miss, at once.
    #[tokio::test(start_paused = true)]
    async fn a_download_request_that_cannot_be_read_names_the_right_it_needs() {
        let cluster = finished();
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("downloadrequests.velero.io".to_owned());
        });
        let (status, problem, took) = downloaded(&cluster).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["denied"]["verb"], "get", "{problem}");
        assert_eq!(
            problem["denied"]["resource"], "downloadrequests",
            "{problem}"
        );
        assert!(took < std::time::Duration::from_secs(1), "{took:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_read_of_a_download_request_ends_the_download_at_once() {
        let broken = finished();
        broken.update(|s| {
            s.broken.insert("get downloadrequests.velero.io".to_owned());
        });
        let malformed = finished();
        let velero = malformed.clone();
        let writer = tokio::spawn(async move {
            loop {
                velero.update(|s| {
                    let requests = s.dynamic.iter_mut().filter(|o| {
                        o.types
                            .as_ref()
                            .is_some_and(|t| t.kind == "DownloadRequest")
                    });
                    for request in requests {
                        request.data["status"] = json!({"phase": 1});
                    }
                });
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        });
        for cluster in [&broken, &malformed] {
            let (status, problem, took) = downloaded(cluster).await;
            assert!(status.is_server_error(), "{status}: {problem}");
            assert!(took < std::time::Duration::from_secs(1), "{took:?}");
        }
        writer.abort();
    }

    /// Velero that never signs, and a read that never answers, both end at the time limit. Few
    /// reads are made until then: a search of deleted projects waits for several requests at once.
    #[tokio::test(start_paused = true)]
    async fn a_download_that_velero_does_not_prepare_ends_in_time_after_few_reads() {
        for hangs in [false, true] {
            let cluster = finished();
            if hangs {
                cluster.update(|s| {
                    s.hanging.insert("downloadrequests.velero.io".to_owned());
                });
            }
            let (status, problem, took) = downloaded(&cluster).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{problem}");
            assert!(
                problem["detail"].as_str().unwrap().contains("in time"),
                "{problem}"
            );
            assert!(took < std::time::Duration::from_secs(31), "{took:?}");
            let reads = cluster.inspect(|s| s.object_reads).unwrap();
            assert!(reads < 30, "{reads} reads");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_download_the_person_leaves_reads_no_more() {
        let cluster = finished();
        let left = tokio::time::timeout(std::time::Duration::from_secs(5), downloaded(&cluster));
        assert!(left.await.is_err());
        let reads = || cluster.inspect(|s| s.object_reads).unwrap();
        let before = reads();
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        assert_eq!(reads(), before);
    }

    #[tokio::test]
    async fn a_refused_read_is_not_velero_missing() {
        let cluster = velero(vec![location(), schedule()]);
        cluster.update(|s| {
            for resource in ["schedules", "backupstoragelocations", "backups"] {
                s.forbidden_resources
                    .insert(format!("{resource}.velero.io"));
                s.forbidden_in_namespaces
                    .insert(format!("{resource}.velero.io"));
            }
        });
        let app = app(&cluster);
        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(crate::read_error(&found), "Forbidden");
        assert_eq!(found["verdict"]["state"], "unknown");
        assert_eq!(found["verdict"]["error"]["reason"], "Forbidden");
        for (list, resource) in [
            ("locations", "backupstoragelocations"),
            ("schedules", "schedules"),
            ("backups", "backups"),
        ] {
            assert_eq!(found[list]["error"]["denied"]["resource"], resource);
        }
        assert_eq!(found["restores"], json!({"items": []}));
    }

    #[tokio::test]
    async fn setting_or_resuming_the_schedule_is_sent_and_a_pause_or_refused_apply_is_not() {
        let cluster = velero(vec![location()]);
        let (used, seen) = crate::support::recorder();
        let app = TestApi::new(&cluster).with_used(used).router();
        applied(
            &app,
            &json!({"op": "schedule", "cron": "0 3 * * *", "keepDays": 7, "namespaces": []}),
        )
        .await;
        applied(&app, &json!({"op": "pause", "paused": true})).await;
        applied(&app, &json!({"op": "backupNow"})).await;
        let resume = json!({"op": "pause", "paused": false});
        let (status, planned) = plan(&app, &resume).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        cluster.update(|s| {
            let schedule = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.name.as_deref() == Some("zeabur"))
                .unwrap();
            schedule.metadata.resource_version = Some("99".to_owned());
        });
        assert_eq!(apply(&app, &resume, &planned).await.0, StatusCode::CONFLICT);
        assert_eq!(
            crate::support::taken(&seen),
            [zeabur_telemetry::Feature::BackupEnabled]
        );
        applied(&app, &json!({"op": "pause", "paused": false})).await;
        assert_eq!(
            crate::support::taken(&seen),
            [
                zeabur_telemetry::Feature::BackupEnabled,
                zeabur_telemetry::Feature::BackupEnabled
            ]
        );
    }

    #[tokio::test]
    async fn a_schedule_that_does_not_match_velero_s_crd_plans_no_write_from_it() {
        let mut broken = schedule();
        broken.data["spec"]["template"]["ttl"] = json!(7);
        let cluster = velero(vec![location(), broken]);
        let app = app(&cluster);
        for request in [
            json!({"op": "pause", "paused": true}),
            json!({"op": "backupNow"}),
            json!({"op": "schedule", "cron": "0 3 * * *", "keepDays": 7, "namespaces": []}),
        ] {
            let (status, planned) = plan(&app, &request).await;
            assert_eq!(
                status,
                StatusCode::INTERNAL_SERVER_ERROR,
                "{request}: {planned}"
            );
        }
    }

    #[tokio::test]
    async fn a_schedules_location_is_unknown_when_a_location_does_not_read() {
        let odd = object(json!({
            "apiVersion": "velero.io/v1", "kind": "BackupStorageLocation",
            "metadata": {"name": "default", "namespace": "velero", "resourceVersion": "3"},
            "spec": {"provider": "aws", "default": true}
        }));
        let cluster = velero(vec![odd, schedule()]);
        let (status, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let row = &found["schedules"]["items"][0];
        assert!(row.get("location").is_none(), "{row}");
        assert_eq!(row["locationErrors"][0]["code"], 422, "{row}");

        let cluster = velero(vec![location(), schedule()]);
        let (_, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(found["schedules"]["items"][0]["location"], "default");
        assert!(
            found["schedules"]["items"][0]
                .get("locationErrors")
                .is_none()
        );
    }

    #[tokio::test]
    async fn no_backup_runs_while_veleros_server_is_down() {
        let cluster = velero(vec![location(), schedule()]);
        let app = app(&cluster);
        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["verdict"]["state"], "waiting");
        for down in [
            json!({"availableReplicas": 1, "conditions": [{"type": "Available", "status": "False"}]}),
            json!({"conditions": [{"type": "Available", "status": "True"}]}),
        ] {
            cluster.update(|s| {
                let server = &mut s.objects.get_mut("velero").unwrap().deployments[0];
                server.status = serde_json::from_value(down.clone()).unwrap();
            });
            let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
            assert_eq!(status, StatusCode::OK, "{found}");
            assert_eq!(
                found["verdict"],
                json!({"state": "serverDown", "health": "fail"}),
                "{down}"
            );
        }
    }

    #[tokio::test]
    async fn a_location_and_its_project_agree_on_a_failed_backup() {
        let failed = object(json!({
            "apiVersion": "velero.io/v1", "kind": "Backup",
            "metadata": {"name": "zeabur-1", "namespace": "velero", "resourceVersion": "4"},
            "spec": {"includedNamespaces": ["shop"]},
            "status": {"phase": "Failed", "startTimestamp": "2026-12-02T03:00:00Z",
                       "failureReason": "AccessDenied"}
        }));
        let cluster = velero(vec![location(), schedule(), failed]);
        cluster.update(|s| {
            s.namespaces.push(namespace(
                "shop",
                &json!({zeabur_core::names::LABEL_PROJECT: "shop"}),
            ));
            s.namespaces.push(namespace("blog", &json!({})));
        });
        let app = app(&cluster);
        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["locations"]["items"][0]["phase"], "Available");
        assert_eq!(found["locations"]["items"][0]["state"], "failing");
        assert_eq!(found["backups"]["items"][0]["location"], "default");
        let (status, project) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{project}");
        let (status, targets) = send(&app, "GET", "/api/v1/cluster/backups/projects", None).await;
        assert_eq!(status, StatusCode::OK, "{targets}");
        let shop = &targets["items"][0];
        assert_eq!(shop["project"], "shop");
        assert_eq!(shop["restorableTo"], Value::Null, "{shop}");
        assert_eq!(shop["points"], json!([]), "{shop}");
        let row = &shop["targets"][0];
        assert_eq!(row["target"]["kind"], "namespace");
        assert_eq!(row["state"], "failing");
        assert!(
            project["coverage"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c == row),
            "{project}"
        );
    }

    /// A project can be restored only to a backup that ended with its data in the store: not one
    /// that runs or failed, not one that started before the project, and a partly failed one does
    /// not count as far back.
    #[tokio::test]
    async fn a_project_is_restorable_only_to_a_backup_that_left_its_data() {
        let run = |name: &str, phase: &str, day: u8| {
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": name, "namespace": "velero", "resourceVersion": "4",
                    "labels": {"velero.io/schedule-name":"weekly"}},
                "spec": {"storageLocation":"archive","includedNamespaces": ["*"], "excludedNamespaces": ["blog"]},
                "status": {"phase": phase,
                           "startTimestamp": format!("2026-12-{day:02}T03:00:00Z"),
                           "completionTimestamp": format!("2026-12-{day:02}T03:05:00Z")}
            }))
        };
        // The complete one stays a choice behind more partly failed ones than the list holds.
        let partly = (0..40).map(|n| run(&format!("partly-{n}"), "PartiallyFailed", 4));
        let mut objects = vec![
            location(),
            schedule(),
            run("older-than-the-project", "Completed", 1),
            run("during-its-creation", "Completed", 2),
            run("good", "Completed", 3),
            run("failed", "Failed", 5),
            run("running", "InProgress", 6),
        ];
        objects.extend(partly);
        let cluster = velero(objects);
        cluster.update(|s| {
            for name in ["shop", "blog"] {
                let mut project = namespace(name, &json!({"zeabur.com/project": "true"}));
                project.metadata.creation_timestamp =
                    serde_json::from_value(json!("2026-12-02T03:02:00Z")).unwrap();
                s.namespaces.push(project);
            }
        });
        let (status, found) = send(
            &app(&cluster),
            "GET",
            "/api/v1/cluster/backups/projects",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(names(&found), ["blog", "shop"]);
        let [blog, shop] = [&found["items"][0], &found["items"][1]];
        assert_eq!(blog["points"], json!([]), "left out of every backup");
        assert_eq!(shop["restorableTo"], "2026-12-03T03:05:00Z", "{shop}");
        assert_eq!(shop["points"][0]["location"], "archive");
        assert_eq!(shop["points"][0]["schedule"], "weekly");
        let points: Vec<&str> = shop["points"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["backup"].as_str())
            .collect();
        let (oldest, newer) = points.split_last().unwrap();
        assert_eq!(*oldest, "good");
        assert!(!newer.is_empty(), "{points:?}");
        assert!(
            newer.iter().all(|name| name.starts_with("partly")),
            "{points:?}"
        );
    }

    #[tokio::test]
    async fn a_backup_of_some_objects_only_is_no_time_to_restore_a_project_to() {
        let run = |name: &str, filters: Value, day: u8| {
            let mut spec = filters;
            spec["includedNamespaces"] = json!(["shop", "gone"]);
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": name, "namespace": "velero", "resourceVersion": "4"},
                "spec": spec,
                "status": {"phase": "Completed",
                           "startTimestamp": format!("2026-12-{day:02}T03:00:00Z"),
                           "completionTimestamp": format!("2026-12-{day:02}T03:05:00Z")}
            }))
        };
        let cluster = velero(vec![
            location(),
            run("whole", json!({}), 3),
            run("settings", json!({"includedResources": ["configmaps"]}), 4),
            run(
                "web",
                json!({"labelSelector": {"matchLabels": {"app": "web"}}}),
                5,
            ),
        ]);
        cluster.update(|s| {
            let project = namespace("shop", &json!({"zeabur.com/project": "true"}));
            s.namespaces.push(project);
        });
        let app = app(&cluster);
        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups/projects", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let points = found["items"][0]["points"].as_array().unwrap();
        assert_eq!(points.len(), 1, "{points:?}");
        assert_eq!(points[0]["backup"], "whole");

        for (backup, unsure) in [("settings", false), ("web", true)] {
            let uri = format!("/api/v1/cluster/backups/{backup}/projects");
            let (status, held) = send(&app, "GET", &uri, None).await;
            assert_eq!(status, StatusCode::OK, "{held}");
            assert_eq!(held["live"], json!([]), "{held}");
            assert_eq!(held["deleted"], json!([]), "{held}");
            assert_eq!(held["errors"][0]["message"].is_string(), unsure, "{held}");
        }
    }

    /// The first line's facts: since when backups fail, when the next one runs, and whether a
    /// person hears of it.
    #[tokio::test]
    async fn a_failing_cluster_says_since_when_and_that_nobody_is_told() {
        let run = |name: &str, phase: &str, day: u8| {
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": name, "namespace": "velero", "resourceVersion": "4"},
                "spec": {"includedNamespaces": ["*"]},
                "status": {"phase": phase,
                           "startTimestamp": format!("2026-12-{day:02}T03:00:00Z")}
            }))
        };
        let cluster = velero(vec![
            location(),
            schedule(),
            run("good", "Completed", 1),
            run("first", "Failed", 2),
            run("last", "Failed", 3),
        ]);
        let (status, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["verdict"]["since"], "2026-12-02T03:00:00Z");
        assert!(found["nextRun"].is_string(), "{found}");
        assert_eq!(found["notice"]["state"], "nobody", "{found}");
    }

    /// Velero is read where its server works: an install of its own in another namespace
    /// counts, and objects in a namespace no server works in do not.
    #[tokio::test]
    async fn velero_is_read_where_its_server_works() {
        let run = |namespace: &str, phase: &str, started: &str| {
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": "zeabur-1", "namespace": namespace, "resourceVersion": "4"},
                "spec": {"includedNamespaces": ["*"]},
                "status": {"phase": phase, "startTimestamp": started}
            }))
        };
        let mut other = location();
        other.metadata.namespace = Some("velero-2".to_owned());
        let cluster = velero_in(
            "velero-2",
            vec![
                location(),
                other,
                run("velero", "Completed", "2026-12-02T01:00:00Z"),
                run("velero-2", "Failed", "2026-12-02T02:00:00Z"),
            ],
        );
        let (status, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["namespace"], "velero-2", "{found}");
        assert_eq!(
            found["locations"]["items"].as_array().unwrap().len(),
            1,
            "{found}"
        );
        assert_eq!(found["totalBackups"], 1, "{found}");
    }

    /// Two Velero servers in different namespaces: the page says it cannot tell which is
    /// Zeabur's instead of picking one.
    #[tokio::test]
    async fn two_velero_servers_are_a_conflict() {
        let cluster = velero(vec![location()]);
        cluster.update(|s| run_velero(s, "velero-2"));
        let (status, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{found}");
        assert!(
            found["detail"].as_str().unwrap().contains("velero-2"),
            "{found}"
        );
    }

    /// Two Velero servers still leave a project's pages readable: its backups are those of
    /// every server.
    #[tokio::test]
    async fn two_velero_servers_leave_a_project_readable() {
        let mut elsewhere = schedule();
        elsewhere.metadata.namespace = Some("velero-2".to_owned());
        let cluster = velero(vec![location(), elsewhere]);
        cluster.update(|s| {
            run_velero(s, "velero-2");
            s.namespaces.push(namespace(
                "shop",
                &json!({zeabur_core::names::LABEL_PROJECT: "shop"}),
            ));
        });
        let app = app(&cluster);
        let (status, project) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{project}");
        assert_eq!(
            project["schedules"][0]["name"], "velero-2/zeabur",
            "{project}"
        );
        let (status, gaps) = send(&app, "GET", "/api/v1/projects/shop/gaps", None).await;
        assert_eq!(status, StatusCode::OK, "{gaps}");
        let (status, live) = send(&app, "GET", "/api/v1/cluster/backups/projects", None).await;
        assert_eq!(status, StatusCode::OK, "{live}");
        assert_eq!(live["items"][0]["scheduled"], true, "{live}");
        assert_eq!(live["items"][0]["errors"][0]["code"], 409, "{live}");
    }

    /// A project's suggestions use the claims and StatefulSets they already read: a database's
    /// claim has none of its own, and a refused list is named once.
    #[tokio::test]
    async fn the_suggestions_to_back_up_use_the_claims_they_read() {
        let cluster = velero(vec![location()]);
        let claim = |name: &str| {
            serde_json::from_value(json!({"metadata": {"name": name, "namespace": "shop"},
                "spec": {"accessModes": ["ReadWriteOnce"]}}))
            .unwrap()
        };
        let members = serde_json::from_value(json!({
            "metadata": {"name": "pg", "namespace": "shop", "uid": "s-pg",
                "ownerReferences": [{"apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                    "name": "pg", "uid": "u-pg", "controller": true}]},
            "spec": {"serviceName": "pg", "selector": {}, "template": {},
                "volumeClaimTemplates": [{"metadata": {"name": "data"}}]}
        }))
        .unwrap();
        cluster.update(|s| {
            s.namespaces.push(namespace("shop", &json!({})));
            s.objects.insert(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    persistent_volume_claims: vec![claim("data-pg-0"), claim("files")],
                    stateful_sets: vec![members],
                    ..NamespaceObjects::default()
                },
            );
        });
        let recorded = zeabur_kube::recording::Recording::new(cluster.clone());
        let app = TestApi::new(&recorded).router();
        let gaps = async || {
            let (status, gaps) = send(&app, "GET", "/api/v1/projects/shop/gaps", None).await;
            assert_eq!(status, StatusCode::OK, "{gaps}");
            let items = gaps["items"].as_array().unwrap().iter();
            let claims: Vec<Value> = items
                .filter(|g| g["rule"] == "volume-without-backup")
                .map(|g| g["subject"]["name"].clone())
                .collect();
            let errors = gaps["errors"].as_array().unwrap().iter();
            let refused = errors.filter(|e| e["details"]["kind"] == "statefulsets");
            (claims, refused.count())
        };
        assert_eq!(gaps().await, (vec![json!("files")], 0));
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("statefulsets.apps".to_owned());
        });
        assert_eq!(gaps().await, (vec![json!("data-pg-0"), json!("files")], 1));
        let calls = recorded.calls();
        let again = |call: &&String| {
            ["persistentvolumeclaims", "statefulsets", "secrets"]
                .iter()
                .any(|resource| call.starts_with("list") && call.contains(resource))
        };
        assert_eq!(calls.iter().find(again), None, "{calls:?}");
    }

    /// Velero's resources without its server: Velero is not installed.
    #[tokio::test]
    async fn velero_without_its_server_is_not_installed() {
        let cluster = MemoryCluster::new(State {
            served: served(),
            dynamic: vec![location()],
            ..State::default()
        });
        let (status, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["namespace"], "velero", "{found}");
        assert_eq!(found["locations"]["error"]["reason"], "NotFound", "{found}");
    }

    #[tokio::test]
    async fn the_offered_role_reads_every_list_of_the_backups_page() {
        let cluster = velero(vec![location(), schedule()]);
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "k8up.io",
                "v1",
                "schedules",
                "Schedule",
                true,
            ));
        });
        let app = app(&cluster);
        grant_offered_role(&cluster, &app, "backups").await;
        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert!(refused_requests(&found).is_empty(), "{found}");
        assert_eq!(found["locations"]["items"][0]["name"], "default", "{found}");
    }

    #[tokio::test]
    async fn a_refused_backup_list_names_its_request_in_its_place() {
        let cluster = velero(vec![location(), schedule()]);
        for (list, resource) in [
            ("locations", "backupstoragelocations"),
            ("schedules", "schedules"),
            ("backups", "backups"),
            ("restores", "restores"),
        ] {
            cluster.update(|s| {
                s.forbidden_in_namespaces = [format!("{resource}.velero.io")].into();
            });
            let (_, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
            assert_eq!(
                found[list]["error"]["denied"],
                json!({"verb": "list", "group": "velero.io", "resource": resource,
                       "namespace": "velero"}),
                "{found}"
            );
            assert_eq!(found["errors"], json!([]), "{found}");
            assert_eq!(
                found.get("totalBackups").is_none(),
                list == "backups",
                "{found}"
            );
        }
    }

    /// The newest backup is the one that started last, on both pages, even when an older one
    /// finishes later.
    #[tokio::test]
    async fn a_location_and_its_project_take_the_backup_that_started_last() {
        let run = |name: &str, phase: &str, started: &str, finished: &str| {
            object(json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": name, "namespace": "velero", "resourceVersion": "4"},
                "spec": {"includedNamespaces": ["shop"]},
                "status": {"phase": phase, "startTimestamp": started,
                           "completionTimestamp": finished}
            }))
        };
        let cluster = velero(vec![
            location(),
            schedule(),
            run(
                "zeabur-1",
                "Failed",
                "2026-12-02T01:00:00Z",
                "2026-12-02T03:00:00Z",
            ),
            run(
                "zeabur-2",
                "Completed",
                "2026-12-02T02:00:00Z",
                "2026-12-02T02:30:00Z",
            ),
        ]);
        cluster.update(|s| {
            s.namespaces.push(namespace(
                "shop",
                &json!({zeabur_core::names::LABEL_PROJECT: "shop"}),
            ));
        });
        let app = app(&cluster);
        let (status, found) = send(&app, "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["locations"]["items"][0]["state"], "ok", "{found}");
        let (status, project) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{project}");
        let row = project["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["target"]["kind"] == "namespace")
            .unwrap();
        assert_eq!(row["state"], "ok", "{project}");
    }

    #[tokio::test]
    async fn a_location_whose_backups_are_refused_is_unknown_not_waiting() {
        let cluster = velero(vec![location(), schedule()]);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("backups.velero.io".to_owned());
        });
        let (status, found) = send(&app(&cluster), "GET", "/api/v1/cluster/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(
            found["locations"]["items"][0]["state"], "unknown",
            "{found}"
        );
        assert_eq!(found["verdict"]["state"], "unknown", "{found}");
        let row = &found["schedules"]["items"][0];
        assert!(row.get("lastSuccess").is_none(), "{row}");
        assert_eq!(row["historyErrors"][0]["reason"], "Forbidden", "{row}");
        assert_eq!(found["verdict"]["error"]["reason"], "Forbidden", "{found}");
    }

    #[tokio::test]
    async fn a_project_whose_backups_are_refused_is_unread_on_the_cluster() {
        let cluster = velero(vec![location(), schedule()]);
        cluster.update(|s| {
            s.namespaces.push(namespace(
                "shop",
                &json!({zeabur_core::names::LABEL_PROJECT: "shop"}),
            ));
            s.forbidden_in_namespaces
                .insert("backups.velero.io".to_owned());
        });
        let app = app(&cluster);
        let (status, project) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{project}");
        assert_eq!(project["errors"][0]["reason"], "Forbidden", "{project}");
        let shop = project["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["target"]["kind"] == "namespace")
            .unwrap();
        assert_eq!(shop["state"], "unknown", "{project}");
        assert_eq!(shop["errors"][0]["reason"], "Forbidden", "{project}");
        let (status, targets) = send(&app, "GET", "/api/v1/cluster/backups/projects", None).await;
        assert_eq!(status, StatusCode::OK, "{targets}");
        let shop = &targets["items"][0];
        assert_eq!(shop["project"], "shop", "{targets}");
        assert_eq!(shop["errors"][0]["reason"], "Forbidden", "{targets}");
    }

    #[tokio::test]
    async fn without_velero_s_api_a_person_who_cannot_list_deployments_sees_it_not_installed() {
        let cluster = MemoryCluster::new(State::default());
        cluster.update(|s| {
            s.namespaces.push(namespace(
                "shop",
                &json!({zeabur_core::names::LABEL_PROJECT: "shop"}),
            ));
            s.forbidden_resources.insert("deployments.apps".to_owned());
        });
        let app = app(&cluster);
        let (status, project) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{project}");
        let velero = project["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["module"] == "velero")
            .unwrap();
        assert_eq!(crate::read_error(velero), "NotFound", "{project}");
    }

    #[tokio::test]
    async fn a_project_restore_is_sent_after_it_is_written() {
        let cluster = velero(vec![
            location(),
            schedule(),
            backup("zeabur-1", "Completed"),
        ]);
        let _velero = backup_store(&cluster).await;
        let (used, seen) = crate::support::recorder();
        let app = TestApi::new(&cluster).with_used(used).router();
        applied(
            &app,
            &json!({"op": "restore", "backup": "zeabur-1", "namespace": "blog"}),
        )
        .await;
        assert_eq!(
            crate::support::taken(&seen),
            [zeabur_telemetry::Feature::DataRestored(
                zeabur_telemetry::RestoreKind::Project
            )]
        );
    }
}
