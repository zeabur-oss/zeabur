//! Review, apply and retry against the caller's cluster.

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::cluster::ai_builder::{AiBuilderApply, LABEL, SECRET};
    use zeabur_core::problem::Status;
    use zeabur_kube::k8s_openapi::api::core::v1::Secret;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{ResourceRef, ServedResource};

    use crate::common::{app, send};

    const PATH: &str = "/api/v1/cluster/ai-builder";
    const PROJECT: &str = "/api/v1/projects/blog/ai-builder";
    const KEY: &str = "never-print-my-key";

    fn cluster() -> MemoryCluster {
        MemoryCluster::new(State {
            namespaces: ["blog", "shop"]
                .map(|name| {
                    serde_json::from_value(
                        json!({"metadata":{"name":name,"labels":{"zeabur.com/project":"true"}}}),
                    )
                    .unwrap()
                })
                .into(),
            served: vec![ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "clusterbuilders",
                "ClusterBuilder",
                false,
            )],
            ..State::default()
        })
    }

    fn setup() -> Value {
        json!({"op":"set","provider":"openai","model":"model-a","key":KEY,"projects":["blog","shop"]})
    }

    async fn get(api: &Router, path: &str) -> Value {
        let (status, answer) = send(api, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert!(!answer.to_string().contains(KEY));
        answer
    }

    async fn plan(api: &Router, body: &Value) -> (StatusCode, Value) {
        let answer = send(api, "POST", &format!("{PATH}/plan"), Some(body)).await;
        assert!(!answer.1.to_string().contains(KEY));
        answer
    }

    async fn apply(api: &Router, body: &Value, planned: &Value) -> (StatusCode, Value) {
        let request = json!({"request":body,"planId":planned["id"]});
        let input: AiBuilderApply = serde_json::from_value(request.clone()).unwrap();
        assert!(!format!("{input:?}").contains(KEY));
        let answer = send(api, "POST", &format!("{PATH}/apply"), Some(&request)).await;
        assert!(!answer.1.to_string().contains(KEY));
        answer
    }

    async fn save(api: &Router, body: &Value) -> Value {
        let (status, planned) = plan(api, body).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, result) = apply(api, body, &planned).await;
        assert_eq!(status, StatusCode::OK, "{result}");
        result
    }

    #[tokio::test]
    async fn the_project_needs_both_rights() {
        let cluster = cluster();
        let api = app(&cluster);
        assert_eq!(get(&api, PROJECT).await["state"], "notSetUp");
        let (_, planned) = plan(&api, &setup()).await;
        cluster.update(|s| {
            s.refused_rights.insert("create clusterbuilders".into());
        });
        assert_eq!(get(&api, PATH).await["canChange"], false);
        assert_eq!(get(&api, PROJECT).await["canEnable"], false);
        assert_eq!(plan(&api, &setup()).await.0, StatusCode::FORBIDDEN);
        assert_eq!(
            apply(&api, &setup(), &planned).await.0,
            StatusCode::FORBIDDEN
        );
        cluster.update(|s| {
            s.refused_rights.clear();
            s.refused_rights.insert("create secrets".into());
        });
        assert_eq!(get(&api, PROJECT).await["canEnable"], false);
        let saved = save(&api, &setup()).await;
        assert_eq!(saved["projects"][0]["problem"], "forbidden");
        assert_eq!(get(&api, PROJECT).await["state"], "off");
        cluster.update(|s| {
            s.forbidden_resources
                .insert("clusterbuilders.builder.zeabur.com".into());
        });
        let read = get(&api, PATH).await;
        assert_eq!(read["error"]["code"], 403);
        assert!(read["exists"].is_null());
        assert_eq!(get(&api, PROJECT).await["state"], "unknown");
        assert!(
            cluster
                .inspect(|s| s.writes.iter().all(|w| w.target.kind != "Secret"))
                .unwrap()
        );
    }

    #[tokio::test]
    async fn unreadable_is_not_off() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        cluster.update(|s| {
            s.forbidden_resources.insert("secrets".into());
            s.forbidden_in_namespaces.insert("secrets".into());
            s.refused_rights.insert("list pods".into());
        });
        assert_eq!(get(&api, PATH).await["projects"], json!([]));
        cluster.update(|s| {
            s.refused_rights.clear();
        });
        assert_eq!(get(&api, PATH).await["projects"][0]["state"], "unknown");
        assert_eq!(get(&api, PROJECT).await["state"], "unknown");
        let done = save(&api, &setup()).await;
        assert_eq!(done["projects"][0]["outcome"], "unknown");
    }

    #[tokio::test]
    async fn a_bad_request_never_echoes_the_key() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt as _;

        let api = app(&cluster());
        // A truncated body, a wrong value and an unknown field.
        for (action, body) in [
            ("plan", format!(r#"{{"op":"set","key":"{KEY}","#)),
            (
                "plan",
                json!({"op":"set","key":KEY,"useApiKey":KEY}).to_string(),
            ),
            (
                "apply",
                json!({"request":setup(),"planId":"id",(KEY):true}).to_string(),
            ),
        ] {
            let request = Request::post(format!("{PATH}/{action}"))
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap();
            let response = api.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            let bytes = axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap();
            assert!(!std::str::from_utf8(&bytes).unwrap().contains(KEY));
        }
    }

    #[tokio::test]
    async fn one_refusal_does_not_stop_the_other_project_or_leak_the_key() {
        #[derive(Clone, Default)]
        struct Log(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Log {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .write(buf)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        tracing::info!("saving AI settings");
        let cluster = cluster();
        let api = app(&cluster);
        cluster.update(|s| {
            s.target_admission_refusals.insert(
                ResourceRef::of::<Secret>().target("blog", SECRET),
                Status::new(403, "Forbidden", KEY),
            );
        });
        let mut body = setup();
        let (_, planned) = plan(&api, &body).await;
        body["key"] = json!("different");
        assert_eq!(planned, plan(&api, &body).await.1);
        let result = save(&api, &setup()).await;
        assert_eq!(result["projects"][0]["outcome"], "stillOff");
        assert_eq!(result["projects"][1]["outcome"], "updated");
        assert_eq!(get(&api, PROJECT).await["state"], "off");
        cluster.update(|s| s.target_admission_refusals.clear());
        save(&api, &setup()).await;
        let now = get(&api, PATH).await;
        assert_eq!(now["agent"]["provider"], "openai");
        assert_eq!(get(&api, PROJECT).await["state"], "on");
        let field = now["agent"]["credential"]["key"].as_str().unwrap();
        cluster
            .inspect(|s| {
                for name in ["blog", "shop"] {
                    assert_eq!(
                        s.secret_values[&format!("{name}/{SECRET}")][field],
                        KEY.as_bytes()
                    );
                }
                assert!(!format!("{:?}", s.writes).contains(KEY));
                assert_eq!(s.secret_reads, 0);
            })
            .unwrap();
        let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert!(text.contains("saving AI settings"));
        assert!(!text.contains(KEY));
    }

    #[tokio::test]
    async fn the_base_url_must_work_as_an_http_address() {
        let api = app(&cluster());
        let mut body = setup();
        let prefix = "http://proxy.models.svc:8080/v1/";
        let limit = format!("{prefix}{}", "模".repeat(2048 - prefix.len()));
        body["baseUrl"] = json!(limit);
        assert_eq!(plan(&api, &body).await.0, StatusCode::OK);
        for url in [
            &format!("{limit}x"),
            "https:proxy",
            "https:///proxy",
            "https://proxy/a b",
            "https://proxy/\nv1",
            "https://user@proxy",
            "https://proxy:99999",
            "https://proxy?a",
            "https://proxy#b",
            "ftp://proxy",
        ] {
            body["baseUrl"] = json!(url);
            assert_eq!(
                plan(&api, &body).await.0,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{url}"
            );
        }
    }

    #[tokio::test]
    async fn changing_destinations_never_reuses_the_old_key() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = get(&api, PATH).await;
        let mut body = setup();
        body["provider"] = json!("anthropic");
        body["key"] = Value::Null;
        assert_eq!(plan(&api, &body).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        body["provider"] = json!("openai");
        body["baseUrl"] = json!("https://proxy.example/v1");
        body["key"] = Value::Null;
        assert_eq!(plan(&api, &body).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        body["key"] = json!("new-key");
        cluster.update(|s| {
            s.target_admission_refusals.insert(
                ResourceRef::of::<Secret>().target("blog", SECRET),
                Status::new(403, "Forbidden", KEY),
            );
        });
        let result = save(&api, &body).await;
        assert_eq!(result["projects"][0]["outcome"], "oldKey");
        let next = get(&api, PATH).await;
        let field = next["agent"]["credential"]["key"].as_str().unwrap();
        assert_ne!(old["agent"]["credential"]["key"], field);
        cluster
            .inspect(|s| {
                assert!(!s.secret_values[&format!("blog/{SECRET}")].contains_key(field));
                assert_eq!(
                    s.secret_values[&format!("shop/{SECRET}")][field],
                    b"new-key"
                );
            })
            .unwrap();
        cluster.update(|s| s.target_admission_refusals.clear());
        save(&api, &body).await;
        cluster
            .inspect(|s| {
                assert_eq!(
                    s.secret_values[&format!("blog/{SECRET}")][field],
                    b"new-key"
                );
            })
            .unwrap();
    }

    #[tokio::test]
    async fn model_edits_and_removals_need_no_key() {
        let cluster = cluster();
        let api = app(&cluster);
        let mut body = setup();
        body["key"] = Value::Null;
        assert_eq!(plan(&api, &body).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        body["projects"] = json!([]);
        save(&api, &body).await;
        assert_eq!(get(&api, PROJECT).await["state"], "off");
        save(&api, &setup()).await;
        body["model"] = json!("model-b");
        body["projects"] = json!(["shop"]);
        let result = save(&api, &body).await;
        assert_eq!(result["projects"][0]["outcome"], "turnedOff");
        assert_eq!(result["projects"][1]["outcome"], "stillOn");
        assert_eq!(get(&api, PROJECT).await["state"], "off");
        body["projects"] = json!(["blog", "shop"]);
        assert_eq!(plan(&api, &body).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        cluster.update(|s| {
            s.dynamic.push(serde_json::from_value(json!({"apiVersion":"builder.zeabur.com/v1alpha1","kind":"Build",
                "metadata":{"name":"build-1","namespace":"shop","labels":{"zeabur.com/service":"docs"}},
                "spec":{"builderRef":"agent"}})).unwrap());
        });
        let remove = json!({"op":"remove"});
        let (_, planned) = plan(&api, &remove).await;
        assert_eq!(planned["services"]["shop"], json!(["docs"]));
        save(&api, &remove).await;
        assert_eq!(get(&api, PATH).await["exists"], false);
        assert_eq!(get(&api, PATH).await["projects"][1]["state"], "notSetUp");
    }

    #[tokio::test]
    async fn a_foreign_secret_survives_a_rotation_and_removal() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let (_, reviewed) = plan(&api, &setup()).await;
        cluster.update(|s| {
            s.objects.get_mut("blog").unwrap().secrets[0]
                .secret
                .metadata
                .labels
                .as_mut()
                .unwrap()
                .remove(LABEL);
        });
        assert_eq!(
            apply(&api, &setup(), &reviewed).await.0,
            StatusCode::CONFLICT
        );
        let mut change = setup();
        change["key"] = json!("replacement");
        let saved = save(&api, &change).await;
        assert_eq!(saved["projects"][0]["problem"], "foreignSecret");
        let removed = save(&api, &json!({"op":"remove"})).await;
        assert_eq!(removed["projects"][0]["outcome"], "stillOn");
        assert_eq!(removed["projects"][1]["outcome"], "turnedOff");
        cluster
            .inspect(|s| {
                assert!(
                    s.secret_values[&format!("blog/{SECRET}")]
                        .values()
                        .any(|v| v == KEY.as_bytes())
                );
            })
            .unwrap();
    }

    fn with_auth(auth: &Value) -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| s.dynamic.push(serde_json::from_value(json!({
            "apiVersion":"builder.zeabur.com/v1alpha1","kind":"ClusterBuilder",
            "metadata":{"name":"agent","namespace":"","resourceVersion":"1"},
            "spec":{"type":"agent","agent":{"model":{"provider":"anthropic","model":"a","auth":auth}},
                "frontend":{"type":"dockerfile.v0"}},
            "status":{"conditions":[{"type":"Ready","status":"True","reason":"Ready","lastTransitionTime":"2026-10-23T08:00:00Z"}]}
        })).unwrap()));
        cluster
    }

    fn federation() -> Value {
        json!({"type":"anthropicFederation","anthropicFederation":{
            "serviceAccountName":"bot","organizationId":"org","federationRuleId":"rule"}})
    }

    #[tokio::test]
    async fn projects_follow_the_current_sign_in() {
        let shop = "/api/v1/projects/shop/ai-builder";
        for (auth, kind, name, missing, resource) in [
            (
                json!({"type":"apiKey","apiKey":{"name":"model","key":"token"}}),
                "Secret",
                "model",
                "secret",
                "secrets",
            ),
            (
                federation(),
                "ServiceAccount",
                "bot",
                "serviceAccount",
                "serviceaccounts",
            ),
        ] {
            let cluster = with_auth(&auth);
            cluster.update(|s| {
                s.dynamic.push(
                    serde_json::from_value(json!({
                        "apiVersion":"v1","kind":kind,"metadata":{"namespace":"blog","name":name}
                    }))
                    .unwrap(),
                );
                s.dynamic.push(serde_json::from_value(json!({
                    "apiVersion":"v1","kind":"Secret","metadata":{"namespace":"shop","name":SECRET,
                    "resourceVersion":"1","labels":{LABEL:"true"}}
                })).unwrap());
            });
            let api = app(&cluster);
            let read = get(&api, PATH).await;
            assert_eq!(read["projects"][0]["state"], "on");
            assert_eq!(read["projects"][1]["state"], "off");
            assert_eq!(
                get(&api, PROJECT).await,
                json!({"state":"on","canEnable":false,"missing":null})
            );
            assert_eq!(
                get(&api, shop).await,
                json!({"state":"off","canEnable":false,"missing":missing})
            );

            let edit = json!({"op":"set","provider":"anthropic","model":"b","projects":[]});
            let (_, planned) = plan(&api, &edit).await;
            assert_eq!(
                planned["projects"],
                json!([
                    {"project":"blog","change":"keepOn","problem":null},
                    {"project":"shop","change":"keepOff","problem":null}
                ])
            );
            assert!(save(&api, &edit).await["builderProblem"].is_null());
            assert_eq!(get(&api, PATH).await["agent"]["model"], "b");
            cluster
                .inspect(|s| assert!(s.writes.iter().all(|w| w.target.kind == "ClusterBuilder")))
                .unwrap();

            cluster.update(|s| {
                s.forbidden_resources.insert(resource.into());
                s.forbidden_in_namespaces.insert(resource.into());
            });
            assert_eq!(get(&api, PATH).await["projects"][0]["state"], "unknown");
            assert_eq!(
                get(&api, PROJECT).await,
                json!({"state":"unknown","canEnable":false,"missing":null})
            );
            cluster.update(|s| {
                s.forbidden_resources.clear();
                s.forbidden_in_namespaces.clear();
            });

            let replacement = json!({"op":"set","provider":"anthropic","model":"b","projects":["blog"],"useApiKey":true,"key":KEY});
            let (_, planned) = plan(&api, &replacement).await;
            assert_eq!(
                planned["projects"],
                json!([
                    {"project":"blog","change":"enable","problem":null},
                    {"project":"shop","change":"disable","problem":null}
                ])
            );
            let result = save(&api, &replacement).await;
            assert!(result["builderProblem"].is_null());
            assert_eq!(result["projects"][0]["outcome"], "updated");
            assert_eq!(result["projects"][1]["outcome"], "turnedOff");
            assert_eq!(get(&api, PATH).await["agent"]["credential"]["name"], SECRET);
            assert_eq!(get(&api, PROJECT).await["state"], "on");
            assert_eq!(
                get(&api, shop).await,
                json!({"state":"off","canEnable":true,"missing":"secret"})
            );
            cluster
                .inspect(|s| {
                    assert!(
                        s.dynamic
                            .iter()
                            .any(|o| o.metadata.name.as_deref() == Some(name))
                    );
                })
                .unwrap();
        }
    }

    #[tokio::test]
    async fn federation_survives_an_edit_and_git_blocks_writes() {
        let auth = federation();
        let cluster = with_auth(&auth);
        let api = app(&cluster);
        let body = json!({"op":"set","provider":"anthropic","model":"b","projects":[]});
        assert_eq!(get(&api, PATH).await["signIn"], "anthropicFederation");
        save(&api, &body).await;
        cluster
            .inspect(|s| assert_eq!(s.dynamic[0].data["spec"]["agent"]["model"]["auth"], auth))
            .unwrap();
        assert_eq!(
            plan(&api, &setup()).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let mut replacement = setup();
        replacement["useApiKey"] = json!(true);
        save(&api, &replacement).await;
        let (_, reviewed) = plan(&api, &replacement).await;
        cluster.update(|s| {
            s.dynamic[0].metadata.labels =
                Some([("argocd.argoproj.io/instance".to_owned(), "app".to_owned())].into());
        });
        let now = get(&api, PATH).await;
        assert_eq!(now["managedBy"], "Argo CD");
        assert_eq!(now["canChange"], false);
        assert_eq!(
            apply(&api, &replacement, &reviewed).await.0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            plan(&api, &json!({"op":"remove"})).await.0,
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn a_lost_answer_does_not_claim_a_key_was_updated() {
        let cluster = Recording::new(cluster()).losing_answers_to(SECRET);
        let api = app(&cluster);
        let saved = save(&api, &setup()).await;
        assert_eq!(saved["projects"][0]["outcome"], "unknown");
        assert_eq!(get(&api, PROJECT).await["state"], "on");
    }

    #[tokio::test]
    async fn an_unsaved_builder_can_be_retried_without_losing_the_projects() {
        let cluster = cluster();
        let api = app(&cluster);
        cluster.update(|s| {
            s.create_refusals.insert(
                "ClusterBuilder".into(),
                Status::new(422, "Invalid", "needs a newer version"),
            );
        });
        let saved = save(&api, &setup()).await;
        assert_eq!(saved["builderProblem"], "invalidSettings");
        assert_eq!(saved["projects"][0]["outcome"], "updated");
        assert_eq!(get(&api, PROJECT).await["state"], "notSetUp");
        cluster.update(|s| s.create_refusals.clear());
        let mut without = setup();
        without["key"] = Value::Null;
        assert_eq!(
            plan(&api, &without).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        save(&api, &setup()).await;
        assert_eq!(get(&api, PROJECT).await["state"], "on");
        let builds = get(&api, "/api/v1/projects/blog/builds").await;
        assert_eq!(builds["agent"]["model"], "model-a");
    }

    #[tokio::test]
    async fn a_member_only_sees_their_projects_when_cluster_wide_lists_are_denied() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        cluster.update(|s| {
            s.cluster_wide_denied = true;
            s.forbidden_resources.insert("secrets".into());
            s.forbidden_namespaces.insert("shop".into());
        });
        let read = get(&api, PATH).await;
        assert_eq!(read["canChange"], false);
        assert_eq!(read["projects"][0]["project"], "blog");
        assert_eq!(read["projects"][0]["state"], "on");
        assert!(!read.to_string().contains("shop"));
        assert_eq!(plan(&api, &setup()).await.0, StatusCode::FORBIDDEN);
    }
}
