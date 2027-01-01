//! What the apply of a cluster setting takes: the writes of its plan, and beside them only what is
//! listed here.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};

    use crate::common::{app, send};
    use crate::support::{TestApi, apply_setting};
    use crate::{
        ai_builder, backups, build_permissions, github_app, maintenance, notifications,
        reservation, s3_destinations, store_fences,
    };

    const VERBS: [&str; 6] = [
        "create",
        "patch",
        "mergePatch",
        "apply",
        "delete",
        "ephemeralContainers",
    ];

    async fn planned(app: &Router, base: &str, request: &Value) -> Value {
        let (status, planned) = send(app, "POST", &format!("{base}/plan"), Some(request)).await;
        assert_eq!(status, StatusCode::OK, "{request}: {planned}");
        planned
    }

    /// `write` as another verb would write the same object.
    fn as_verb(write: &Value, verb: &str) -> Value {
        let target = &write["target"];
        let mut metadata = json!({"name": target["name"]});
        if target["namespace"] != "" {
            metadata["namespace"] = target["namespace"].clone();
        }
        let body = json!({"apiVersion": target["apiVersion"], "kind": target["kind"],
            "metadata": metadata});
        let mut changed = write.clone();
        changed.as_object_mut().unwrap().remove("fill");
        changed["write"] = json!({"type": verb, "uid": "uid", "operations": [], "body": body,
            "fieldManager": "zeabur", "take": []});
        changed
    }

    /// `write` with one thing changed, by what was changed. A body names the same object as its
    /// target, so only the scope of the setting can refuse it.
    fn changes(write: &Value) -> Vec<(String, Value)> {
        let mut changed = Vec::new();
        for (what, field, value) in [
            ("kind", "kind", "Other"),
            ("resource", "plural", "others"),
            ("name", "name", "another"),
            ("no name", "name", ""),
            ("namespace", "namespace", "elsewhere"),
            ("group", "apiVersion", "example.com/v1"),
        ] {
            let mut write = write.clone();
            write["target"][field] = json!(value);
            if let Some(body) = write
                .pointer_mut("/write/body")
                .filter(|b| b["kind"].is_string())
            {
                match field {
                    "kind" | "apiVersion" => body[field] = json!(value),
                    "name" | "namespace" => body["metadata"][field] = json!(value),
                    _ => {}
                }
            }
            changed.push((what.to_owned(), write));
        }
        let own = write["write"]["type"].as_str().unwrap();
        for verb in VERBS.into_iter().filter(|verb| *verb != own) {
            changed.push((verb.to_owned(), as_verb(write, verb)));
        }
        changed
    }

    /// Asserts that the plan is taken, and that of its writes with one thing changed exactly
    /// `others` are, each a kind and what was changed.
    async fn assert_scope(app: &Router, setting: &Value, planned: &Value, others: &[&str]) {
        // No setting makes this write, so nothing is sent and the answer names the first refused.
        let never = json!({"target": {"apiVersion": "v1", "kind": "Pod", "plural": "pods",
            "namespace": "shop", "name": "never"}, "write": {"type": "delete"}});
        let mut taken = BTreeSet::new();
        for write in planned["writes"].as_array().unwrap() {
            for (what, changed) in changes(write) {
                let what = format!("{} {what}", write["target"]["kind"].as_str().unwrap());
                let body = json!({"writes": [changed, never]});
                let (status, problem) = apply_setting(app, setting.clone(), &body).await;
                assert_eq!(
                    status,
                    StatusCode::BAD_REQUEST,
                    "{setting} {what}: {problem}"
                );
                let detail = problem["detail"].as_str().unwrap();
                if detail.starts_with("Write 1 ") {
                    taken.insert(what);
                } else {
                    assert!(detail.starts_with("Write 0 "), "{setting} {what}: {detail}");
                }
            }
        }
        let others: BTreeSet<String> = others.iter().map(|other| (*other).to_owned()).collect();
        assert_eq!(taken, others, "{setting}");
        let (status, applied) = apply_setting(app, setting.clone(), planned).await;
        assert_eq!(status, StatusCode::OK, "{setting}: {applied}");
        let written = applied["written"].as_array().unwrap().len();
        assert_eq!(written, planned["writes"].as_array().unwrap().len());
        assert_ne!(written, 0, "{setting}");
    }

    #[tokio::test]
    async fn servers_take_only_the_writes_of_their_plans() {
        let router = app(&maintenance::tests::cluster());
        let node = "/api/v1/cluster/nodes/vps-3";
        let labels = json!({"set": {"disk": "ssd"}});
        let plan = planned(&router, &format!("{node}/labels"), &labels).await;
        let setting = json!({"type": "nodeLabels", "node": "vps-3"});
        assert_scope(&router, &setting, &plan, &[]).await;
        for action in ["cordon", "uncordon", "remove"] {
            let request = json!({"action": action});
            let plan = planned(&router, &format!("{node}/maintenance"), &request).await;
            let setting = json!({"type": "nodeMaintenance", "node": "vps-3", "action": action});
            assert_scope(&router, &setting, &plan, &[]).await;
        }

        let router = app(&reservation::tests::with_builder(&json!({})));
        let setting = json!({"type": "nodeReservation", "node": "vps-3"});
        for (request, others) in [
            (json!({"type": "builds"}), &[][..]),
            (
                json!({"type": "chosen", "services":
                    [{"namespace": "shop", "group": "apps", "kind": "Deployment", "name": "api"}]}),
                &["Deployment name", "Deployment namespace"],
            ),
        ] {
            let plan = planned(&router, &format!("{node}/reservation"), &request).await;
            assert_scope(&router, &setting, &plan, others).await;
        }
    }

    #[tokio::test]
    async fn channels_and_destinations_take_only_the_writes_of_their_plans() {
        let router = app(&notifications::tests::alerting());
        let changes = [
            "Secret patch",
            "Secret delete",
            "VMAlertmanagerConfig patch",
            "VMAlertmanagerConfig delete",
        ];
        for (base, request, others) in [
            (
                "/api/v1/projects/shop/notifications",
                notifications::tests::add(),
                &changes[..],
            ),
            (
                "/api/v1/projects/shop/notifications",
                json!({"op": "events", "name": "ops", "events": ["build-failed"]}),
                &["VMAlertmanagerConfig create", "VMAlertmanagerConfig delete"],
            ),
            (
                "/api/v1/projects/shop/notifications",
                json!({"op": "test", "name": "ops"}),
                &["Job name"],
            ),
            (
                "/api/v1/projects/shop/notifications",
                json!({"op": "remove", "name": "ops"}),
                &[
                    "Secret create",
                    "Secret patch",
                    "VMAlertmanagerConfig create",
                    "VMAlertmanagerConfig patch",
                ],
            ),
            (
                "/api/v1/cluster/notifications",
                json!({"op": "rules"}),
                &["VMRule apply"],
            ),
        ] {
            let plan = planned(&router, base, &request).await;
            let setting = notifications::tests::setting(base, &request);
            assert_scope(&router, &setting, &plan, others).await;
        }

        let router = app(&s3_destinations::tests::cluster());
        let base = "/api/v1/cluster/s3-destinations";
        let setting = json!({"type": "s3Destination", "name": "r2"});
        let plan = planned(&router, base, &s3_destinations::tests::destination()).await;
        // The keys of a Secret elsewhere can be a copy of the destination's.
        let others = [
            "ConfigMap delete",
            "ConfigMap patch",
            "Secret delete",
            "Secret patch",
        ];
        assert_scope(&router, &setting, &plan, &others).await;
        let router = app(&s3_destinations::tests::cluster());
        s3_destinations::tests::copied_twice(&router).await;
        let plan = planned(&router, base, &s3_destinations::tests::rotate()).await;
        let others = [
            "ConfigMap create",
            "ConfigMap delete",
            "Secret create",
            "Secret delete",
            "Secret name",
            "Secret namespace",
        ];
        // Only a copy can have another name.
        let mut own = plan["writes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|write| {
                let target = &write["target"];
                target["kind"] == "Secret" && target["namespace"] == "zeabur-s3-destinations"
            })
            .unwrap()
            .clone();
        own["target"]["name"] = json!("other");
        let (status, problem) =
            apply_setting(&router, setting.clone(), &json!({"writes": [own]})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
        let detail = problem["detail"].as_str().unwrap();
        assert!(detail.contains("Zeabur does not plan it"), "{detail}");
        assert_scope(&router, &setting, &plan, &others).await;
    }

    #[tokio::test]
    async fn backups_take_only_the_writes_of_their_plans() {
        let schedule = ["Schedule create", "Schedule delete", "Schedule name"];
        let restore = [
            "ConfigMap create",
            "ConfigMap delete",
            "ConfigMap name",
            "ConfigMap patch",
            "Restore delete",
            "Restore name",
            "Restore patch",
        ];
        for (request, others) in [
            (json!({"op": "schedule"}), &schedule[..]),
            (json!({"op": "pause", "paused": true}), &schedule),
            (
                json!({"op": "backupNow"}),
                &["Backup delete", "Backup name", "Backup patch"],
            ),
            (
                json!({"op": "restore", "backup": "zeabur-1", "namespace": "shop", "into": "copy"}),
                &restore,
            ),
            (
                json!({"op": "attachDomains", "backup": "zeabur-1", "namespace": "blog"}),
                &["Restore delete", "Restore name", "Restore patch"],
            ),
            (
                json!({"op": "location", "bucket": "backups", "accessKeyId": "AKIA",
                    "secretAccessKey": "secret"}),
                &[
                    "BackupStorageLocation create",
                    "BackupStorageLocation delete",
                    "BackupStorageLocation name",
                    "Secret delete",
                    "Secret name",
                    "Secret patch",
                ],
            ),
        ] {
            let cluster = backups::tests::with_shop();
            let _velero = backups::tests::backup_store(&cluster).await;
            cluster.update(|s| {
                s.namespaces
                    .push(backups::tests::namespace("blog", &json!({})));
            });
            let router = app(&cluster);
            let plan = planned(&router, "/api/v1/cluster/backups", &request).await;
            let setting = json!({"type": "backups", "request": request});
            assert_scope(&router, &setting, &plan, others).await;
        }
    }

    #[tokio::test]
    async fn builds_and_stores_take_only_the_writes_of_their_plans() {
        let router = app(&ai_builder::tests::cluster());
        let base = "/api/v1/cluster/ai-builder";
        let plan = planned(&router, base, &ai_builder::tests::setup()).await;
        let others = [
            "ClusterBuilder delete",
            "ClusterBuilder patch",
            "Secret delete",
            "Secret namespace",
            "Secret patch",
        ];
        assert_scope(&router, &json!({"type": "aiBuilder"}), &plan, &others).await;

        let (_, router, fake) = github_app::tests::setup().await;
        let setting = json!({"type": "githubApp"});
        let plan = github_app::tests::converted(&router, &fake).await;
        assert_scope(&router, &setting, &plan, &["Secret patch"]).await;
        let grant = json!({"installationId": github_app::tests::INSTALLATION,
            "namespaces": ["shop"]});
        let plan = planned(&router, "/api/v1/cluster/github-app", &grant).await;
        let others = ["ConfigMap namespace", "ConfigMap patch"];
        assert_scope(&router, &setting, &plan, &others).await;

        let router = app(&build_permissions::tests::cluster());
        let base = "/api/v1/cluster/build-permissions";
        let plan = planned(&router, base, &json!({})).await;
        assert_scope(&router, &json!({"type": "buildPermissions"}), &plan, &[]).await;

        let router = TestApi::new(&store_fences::tests::cluster())
            .with_settings(store_fences::tests::in_cluster())
            .router();
        let base = "/api/v1/cluster/store-fences/zeabur-metrics-store";
        let plan = planned(&router, base, &json!({})).await;
        let setting = json!({"type": "storeFence", "name": "zeabur-metrics-store"});
        assert_scope(&router, &setting, &plan, &[]).await;
    }

    #[tokio::test]
    async fn an_unknown_setting_is_refused() {
        let router = app(&maintenance::tests::cluster());
        for setting in [
            json!({"type": "other"}),
            json!({}),
            json!({"type": "nodeLabels"}),
        ] {
            let body = json!({"writes": []});
            let (status, problem) = apply_setting(&router, setting, &body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
        }
    }
}
