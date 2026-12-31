//! Notification channels: not installed is an answer, a refused read is not "not installed", a
//! channel's URL stays in its Secret and out of every answer, and a channel is added, changed,
//! edited, tested and removed through plans. Out-of-date rules are an update of VictoriaMetrics
//! on the capabilities list only when Zeabur installed it; otherwise this page updates them.

#[cfg(test)]
pub(crate) mod tests {
    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::ServedResource;
    use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_telemetry::Feature;

    use crate::common::{app, send};
    use crate::support::{TestApi, recorder, taken};

    const HOOK: &str = "https://hooks.slack.com/services/T0/B0/very-secret";
    const BASE: &str = "/api/v1/projects/shop/notifications";

    pub(crate) fn alerting() -> MemoryCluster {
        MemoryCluster::new(State {
            served: vec![
                ServedResource::readable(
                    "operator.victoriametrics.com",
                    "v1beta1",
                    "vmalertmanagerconfigs",
                    "VMAlertmanagerConfig",
                    true,
                ),
                ServedResource::readable(
                    "operator.victoriametrics.com",
                    "v1beta1",
                    "vmrules",
                    "VMRule",
                    true,
                ),
            ],
            ..State::default()
        })
    }

    async fn applied(app: &Router, base: &str, request: &Value) -> (Value, Value) {
        let (status, planned) = send(app, "POST", &format!("{base}/plan"), Some(request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, done) = send(
            app,
            "POST",
            &format!("{base}/apply"),
            Some(&json!({"request": request, "writes": planned["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{done}");
        (planned, done)
    }

    /// The YAML a plan shows, which never holds a secret.
    fn shown(planned: &Value) -> String {
        planned["writes"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|w| [&w["beforeYaml"], &w["afterYaml"]])
            .filter_map(Value::as_str)
            .collect()
    }

    pub(crate) fn add() -> Value {
        json!({"op": "add", "name": "ops", "events": ["out-of-memory", "crash-loop"],
               "settings": {"type": "slack", "webhookUrl": HOOK}})
    }

    #[tokio::test]
    async fn without_alerting_the_answer_says_so_and_nothing_can_be_planned() {
        let app = app(&MemoryCluster::new(State::default()));
        let (status, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(crate::read_error(&found), "NotFound");
        assert_eq!(found["component"]["id"], "victoria-metrics");
        let (status, _) = send(&app, "POST", &format!("{BASE}/plan"), Some(&add())).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_refused_read_is_not_alerting_missing() {
        let cluster = alerting();
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("vmalertmanagerconfigs.operator.victoriametrics.com".to_owned());
        });
        let (status, found) = send(&app(&cluster), "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(crate::read_error(&found), "Forbidden");
        assert_eq!(found["errors"][0]["reason"], "Forbidden");
    }

    #[tokio::test]
    async fn a_channel_is_added_changed_edited_tested_and_removed_and_its_url_never_shown() {
        let cluster = alerting();
        let app = app(&cluster);
        let (planned, done) = applied(&app, BASE, &add()).await;
        assert!(!shown(&planned).contains("very-secret"), "{planned}");
        assert!(!done.to_string().contains("very-secret"), "{done}");
        assert_eq!(
            done["written"],
            json!([
                "Secret/zeabur-notify-ops",
                "VMAlertmanagerConfig/zeabur-notify-ops"
            ])
        );
        let url = cluster
            .inspect(|s| s.secret_values["shop/zeabur-notify-ops"]["url"].clone())
            .unwrap();
        assert_eq!(String::from_utf8(url).unwrap(), HOOK);

        let (status, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!found.to_string().contains("very-secret"), "{found}");
        assert_eq!(crate::read_error(&found), "");
        let channel = &found["channels"][0];
        assert_eq!(channel["name"], "ops");
        assert_eq!(channel["kind"], "slack");
        assert_eq!(channel["target"], Value::Null);
        assert_eq!(channel["status"], "waiting");
        assert_eq!(channel["events"], json!(["crash-loop", "out-of-memory"]));
        assert_eq!(
            found["verdict"],
            json!({"outcome": "waiting", "count": 1, "health": "idle"})
        );

        let (planned, _) = applied(
            &app,
            BASE,
            &json!({"op": "events", "name": "ops", "events": ["build-failed"]}),
        )
        .await;
        assert_eq!(planned["writes"][0]["write"]["type"], "patch");
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(found["channels"][0]["events"], json!(["build-failed"]));

        let (planned, _) = applied(
            &app,
            BASE,
            &json!({"op": "edit", "name": "ops", "events": ["crash-loop"],
                    "settings": {"type": "slack", "webhookUrl": ""}}),
        )
        .await;
        assert_eq!(planned["writes"].as_array().unwrap().len(), 1, "{planned}");
        assert_eq!(
            planned["writes"][0]["target"]["kind"],
            "VMAlertmanagerConfig"
        );
        let (planned, _) = applied(
            &app,
            BASE,
            &json!({"op": "edit", "name": "ops", "events": ["crash-loop"],
                    "settings": {"type": "slack", "webhookUrl": "https://hooks.slack.com/services/new-secret"}}),
        )
        .await;
        assert_eq!(
            planned["writes"][0]["target"]["kind"], "Secret",
            "{planned}"
        );
        assert_eq!(planned["writes"][0]["write"]["type"], "patch");
        assert!(!shown(&planned).contains("new-secret"), "{planned}");
        let (status, _) = send(
            &app,
            "POST",
            &format!("{BASE}/plan"),
            Some(
                &json!({"op": "edit", "name": "ops", "events": ["crash-loop"],
                         "settings": {"type": "discord", "webhookUrl": HOOK}}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "the kind stays");

        let (planned, _) = applied(&app, BASE, &json!({"op": "test", "name": "ops"})).await;
        let job = planned["writes"][0]["target"]["name"].as_str().unwrap();
        assert!(job.starts_with("zeabur-notify-test-ops-"), "{job}");
        assert!(
            planned["writes"][0]["afterYaml"]
                .as_str()
                .unwrap()
                .contains("zeabur.com/notification-test: ops")
        );

        let (_, done) = applied(&app, BASE, &json!({"op": "remove", "name": "ops"})).await;
        assert_eq!(
            done["written"],
            json!([
                "VMAlertmanagerConfig/zeabur-notify-ops",
                "Secret/zeabur-notify-ops"
            ])
        );
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(found["channels"], json!([]));
        assert_eq!(found["verdict"]["outcome"], "none");
    }

    /// The operator writes the status of a channel. That does not refuse its removal, but another
    /// channel made under its name since the review does.
    #[tokio::test]
    async fn a_removal_is_for_the_channel_whatever_its_operator_writes() {
        let status_written: fn(&mut ObjectMeta) =
            |meta| meta.resource_version = Some("900".to_owned());
        let made_again: fn(&mut ObjectMeta) = |meta| meta.uid = Some("again".to_owned());
        for (meanwhile, expected) in [
            (status_written, StatusCode::OK),
            (made_again, StatusCode::CONFLICT),
        ] {
            let cluster = alerting();
            let app = app(&cluster);
            applied(&app, BASE, &add()).await;
            let remove = json!({"op": "remove", "name": "ops"});
            let (_, planned) = send(&app, "POST", &format!("{BASE}/plan"), Some(&remove)).await;
            cluster.update(|s| {
                let channel = s
                    .dynamic
                    .iter_mut()
                    .find(|o| o.metadata.name.as_deref() == Some("zeabur-notify-ops"));
                meanwhile(&mut channel.unwrap().metadata);
            });
            let (status, answer) = send(
                &app,
                "POST",
                &format!("{BASE}/apply"),
                Some(&json!({"request": remove, "writes": planned["writes"]})),
            )
            .await;
            assert_eq!(status, expected, "{answer}");
        }
    }

    #[tokio::test]
    async fn an_apply_refuses_a_write_a_channel_is_not_made_of() {
        let cluster = alerting();
        let app = app(&cluster);
        let (_, planned) = send(&app, "POST", &format!("{BASE}/plan"), Some(&add())).await;
        let mut writes = planned["writes"].clone();
        writes[0]["target"]["namespace"] = json!("other");
        writes[0]["write"]["body"]["metadata"]["namespace"] = json!("other");
        let (status, problem) = send(
            &app,
            "POST",
            &format!("{BASE}/apply"),
            Some(&json!({"request": add(), "writes": writes})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
        let mut writes = planned["writes"].clone();
        writes[1]["target"] = json!({"apiVersion": "rbac.authorization.k8s.io/v1",
            "kind": "Role", "plural": "roles", "namespace": "shop", "name": "zeabur-notify-ops"});
        let (status, problem) = send(
            &app,
            "POST",
            &format!("{BASE}/apply"),
            Some(&json!({"request": add(), "writes": writes})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
        assert_eq!(cluster.inspect(|s| s.secret_values.len()).unwrap(), 0);
    }

    #[tokio::test]
    async fn the_cluster_offers_cluster_events_and_a_project_cannot_take_them() {
        let app = app(&alerting());
        let (status, found) = send(&app, "GET", "/api/v1/cluster/notifications", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["namespace"], "observability");
        assert_eq!(found["rules"], "missing");
        assert!(
            found["events"]
                .as_array()
                .unwrap()
                .contains(&json!("node-not-ready"))
        );
        let (status, _) = send(
            &app,
            "POST",
            &format!("{BASE}/plan"),
            Some(
                &json!({"op": "add", "name": "ops", "events": ["node-not-ready"],
                         "settings": {"type": "slack", "webhookUrl": HOOK}}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn the_cluster_writes_zeaburs_rules_again_when_they_are_missing_or_outdated() {
        const CLUSTER: &str = "/api/v1/cluster/notifications";
        let cluster = alerting();
        let app = app(&cluster);
        let rules = |app: &Router| {
            let app = app.clone();
            async move { send(&app, "GET", CLUSTER, None).await.1["rules"].clone() }
        };
        assert_eq!(rules(&app).await, "missing");
        let (planned, _) = applied(&app, CLUSTER, &json!({"op": "rules"})).await;
        assert_eq!(planned["writes"][0]["target"]["kind"], "VMRule");
        assert_eq!(planned["writes"][0]["write"]["type"], "create");
        assert_eq!(planned["writes"][0]["beforeYaml"], Value::Null);
        assert_eq!(rules(&app).await, "current");
        // The next version applies the rules again, so an apply has to own their fields.
        cluster.update(|s| {
            let made = s
                .dynamic
                .iter()
                .find(|o| o.metadata.name.as_deref() == Some("zeabur-notifications"));
            let managers = made.unwrap().metadata.managed_fields.as_deref().unwrap();
            assert_eq!(managers.len(), 1, "{managers:?}");
            assert_eq!(managers[0].manager.as_deref(), Some("zeabur"));
            assert_eq!(managers[0].operation.as_deref(), Some("Apply"));
        });

        cluster.update(|s| {
            for object in &mut s.dynamic {
                if object.metadata.name.as_deref() == Some("zeabur-notifications") {
                    object.metadata.annotations.get_or_insert_default().insert(
                        "catalog.zeabur.com/source-digest".to_owned(),
                        "older".to_owned(),
                    );
                }
            }
        });
        assert_eq!(rules(&app).await, "outdated");
        let (planned, _) = applied(&app, CLUSTER, &json!({"op": "rules"})).await;
        assert!(planned["writes"][0]["beforeYaml"].is_string(), "{planned}");
        assert_eq!(rules(&app).await, "current");

        let (status, _) = send(
            &app,
            "POST",
            &format!("{BASE}/plan"),
            Some(&json!({"op": "rules"})),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn outdated_rules_are_an_update_on_the_list_only_when_zeabur_installed_victoria_metrics()
    {
        const CLUSTER: &str = "/api/v1/cluster/notifications";
        let cluster = alerting();
        let app = app(&cluster);
        let outdated = |app: &Router| {
            let app = app.clone();
            async move {
                let (status, list) = send(&app, "GET", "/api/v1/cluster/capabilities", None).await;
                assert_eq!(status, StatusCode::OK, "{list}");
                list["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|c| c["installations"].as_array().unwrap())
                    .find(|i| i["component"] == "victoria-metrics")
                    .unwrap()
                    .get("outdated")
                    .cloned()
            }
        };
        // VictoriaMetrics installed with Helm, by hand; the rules from this page, by an older
        // Zeabur.
        cluster.update(|s| {
            s.served.push(ServedResource::readable("apiextensions.k8s.io","v1","customresourcedefinitions","CustomResourceDefinition",false));
            s.dynamic.push(serde_json::from_value(json!({"apiVersion":"apiextensions.k8s.io/v1","kind":"CustomResourceDefinition","metadata":{"name":"vmsingles.operator.victoriametrics.com"}})).unwrap());
            s.dynamic.push(serde_json::from_value(json!({"apiVersion":"apps/v1","kind":"Deployment","metadata":{"name":"vm","namespace":"metrics","labels":{"helm.sh/chart":"victoria-metrics-k8s-stack-0.96.0"}}})).unwrap());
        });
        applied(&app, CLUSTER, &json!({"op": "rules"})).await;
        cluster.update(|s| {
            for object in &mut s.dynamic {
                if object.metadata.name.as_deref() == Some("zeabur-notifications") {
                    object.metadata.annotations.get_or_insert_default().insert(
                        "catalog.zeabur.com/source-digest".to_owned(),
                        "older".to_owned(),
                    );
                }
            }
        });
        assert_eq!(outdated(&app).await, None);
        let (_, found) = send(&app, "GET", CLUSTER, None).await;
        assert_eq!(found["rules"], "outdated");

        // The same rules with VictoriaMetrics from a HelmChart Zeabur wrote.
        cluster.update(|s| {
            s.dynamic.retain(|o| o.metadata.name.as_deref()!=Some("vm"));
            s.served.push(ServedResource::readable("helm.cattle.io","v1","helmcharts","HelmChart",true));
            s.dynamic.push(serde_json::from_value(json!({"apiVersion":"helm.cattle.io/v1","kind":"HelmChart","metadata":{"name":"vm","namespace":"kube-system","labels":{"app.kubernetes.io/managed-by":"zeabur","catalog.zeabur.com/component":"victoria-metrics","catalog.zeabur.com/release":"k8s-stack"}},"spec":{"chart":"victoria-metrics-k8s-stack"}})).unwrap());
        });
        assert_eq!(outdated(&app).await, Some(json!(true)));
    }

    #[tokio::test]
    async fn adding_or_changing_a_channel_is_sent_and_a_test_a_removal_or_a_refused_apply_is_not() {
        let cluster = alerting();
        let (used, seen) = recorder();
        let app = TestApi::new(&cluster).with_used(used).router();
        applied(&app, BASE, &add()).await;
        assert_eq!(taken(&seen), [Feature::NotificationsConfigured]);
        applied(
            &app,
            BASE,
            &json!({"op": "events", "name": "ops", "events": ["build-failed"]}),
        )
        .await;
        let stale_request = json!({"op": "events", "name": "ops", "events": ["crash-loop"]});
        let (_, stale) = send(&app, "POST", &format!("{BASE}/plan"), Some(&stale_request)).await;
        applied(&app, BASE, &json!({"op": "test", "name": "ops"})).await;
        applied(&app, BASE, &json!({"op": "remove", "name": "ops"})).await;
        let (status, _) = send(
            &app,
            "POST",
            &format!("{BASE}/apply"),
            Some(&json!({"request": stale_request, "writes": stale["writes"]})),
        )
        .await;
        assert_ne!(status, StatusCode::OK);
        assert_eq!(
            taken(&seen),
            [
                Feature::NotificationsConfigured,
                Feature::NotificationsConfigured
            ]
        );

        let cluster_base = "/api/v1/cluster/notifications";
        applied(
            &app,
            cluster_base,
            &json!({"op": "add", "name": "ops", "events": ["node-not-ready"],
                    "settings": {"type": "slack", "webhookUrl": HOOK}}),
        )
        .await;
        assert_eq!(taken(&seen).last(), Some(&Feature::NotificationsConfigured));
    }
}
