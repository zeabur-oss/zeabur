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
                        json!({"metadata":{"name":name,"uid":name,"labels":{"zeabur.com/project":"true"}}}),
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

    fn rotation() -> Value {
        json!({"op":"set","provider":"openai","model":"model-a","key":"new-key","projects":["blog","shop"]})
    }

    fn keyless() -> Value {
        json!({"op":"set","provider":"openai","model":"model-a","projects":["blog","shop"]})
    }

    async fn active(api: &Router) -> String {
        get(api, PATH)
            .await
            .pointer("/agent/credential/key")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn stored(cluster: &MemoryCluster, project: &str, value: &str) -> String {
        cluster
            .inspect(|s| {
                s.secret_values
                    .get(&format!("{project}/{SECRET}"))
                    .unwrap()
                    .iter()
                    .find(|(_, bytes)| bytes.as_slice() == value.as_bytes())
                    .unwrap()
                    .0
                    .clone()
            })
            .unwrap()
    }

    async fn check(
        api: &Router,
        cluster: &MemoryCluster,
        slot: Option<&str>,
        blog: &[(&str, &str)],
        shop: &[(&str, &str)],
    ) {
        let read = get(api, PATH).await;
        assert_eq!(
            read.pointer("/agent/credential/key")
                .and_then(Value::as_str),
            slot
        );
        assert_eq!(read.get("exists").unwrap(), slot.is_some());
        for (name, expected) in [("blog", blog), ("shop", shop)] {
            cluster
                .inspect(|s| {
                    let values = s.secret_values.get(&format!("{name}/{SECRET}"));
                    if expected.is_empty() {
                        assert!(values.is_none());
                    } else {
                        assert_eq!(
                            values.unwrap(),
                            &expected
                                .iter()
                                .map(|(key, value)| ((*key).to_owned(), value.as_bytes().to_vec()))
                                .collect()
                        );
                    }
                })
                .unwrap();
            let state = match slot {
                None => "notSetUp",
                Some(key) if expected.iter().any(|(k, _)| *k == key) => "on",
                Some(_) => "off",
            };
            let row = read
                .get("projects")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row.get("project").unwrap() == name)
                .unwrap();
            assert_eq!(row.get("state").unwrap(), state);
            let project = get(api, &format!("/api/v1/projects/{name}/ai-builder")).await;
            assert_eq!(project.get("state").unwrap(), state);
        }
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
        let request = json!({"request":body,"planId":planned.pointer("/id").unwrap()});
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
        assert_eq!(
            get(&api, PROJECT).await.pointer("/state").unwrap(),
            "notSetUp"
        );
        let (_, planned) = plan(&api, &setup()).await;
        cluster.update(|s| {
            s.refused_rights.insert("create clusterbuilders".into());
        });
        assert_eq!(get(&api, PATH).await.pointer("/canChange").unwrap(), false);
        assert_eq!(
            get(&api, PROJECT).await.pointer("/canEnable").unwrap(),
            false
        );
        assert_eq!(plan(&api, &setup()).await.0, StatusCode::FORBIDDEN);
        assert_eq!(
            apply(&api, &setup(), &planned).await.0,
            StatusCode::FORBIDDEN
        );
        cluster.update(|s| {
            s.refused_rights.clear();
            s.refused_rights.insert("create secrets".into());
        });
        assert_eq!(
            get(&api, PROJECT).await.pointer("/canEnable").unwrap(),
            false
        );
        let saved = save(&api, &setup()).await;
        assert_eq!(saved.pointer("/projects/0/problem").unwrap(), "forbidden");
        assert_eq!(
            get(&api, PROJECT).await.pointer("/state").unwrap(),
            "notSetUp"
        );
        cluster.update(|s| {
            s.forbidden_resources
                .insert("clusterbuilders.builder.zeabur.com".into());
        });
        let read = get(&api, PATH).await;
        assert_eq!(read.pointer("/error/code").unwrap(), 403);
        assert!(read.pointer("/exists").unwrap().is_null());
        assert_eq!(
            get(&api, PROJECT).await.pointer("/state").unwrap(),
            "unknown"
        );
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
        assert_eq!(
            get(&api, PATH).await.pointer("/projects").unwrap(),
            &json!([])
        );
        cluster.update(|s| {
            s.refused_rights.clear();
        });
        assert_eq!(
            get(&api, PATH).await.pointer("/projects/0/state").unwrap(),
            "unknown"
        );
        assert_eq!(
            get(&api, PROJECT).await.pointer("/state").unwrap(),
            "unknown"
        );
        let (_, reviewed) = plan(&api, &setup()).await;
        assert_eq!(reviewed.pointer("/projects/0/problem").unwrap(), "cantRead");
        assert_eq!(
            apply(&api, &setup(), &reviewed).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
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
        let recording = Recording::new(cluster.clone());
        let api = app(&recording);
        cluster.update(|s| {
            s.target_admission_refusals.insert(
                ResourceRef::of::<Secret>().target("blog", SECRET),
                Status::new(403, "Forbidden", KEY),
            );
        });
        let mut body = setup();
        let (_, planned) = plan(&api, &body).await;
        *body.get_mut("key").unwrap() = json!("different");
        assert_eq!(planned, plan(&api, &body).await.1);
        let result = save(&api, &setup()).await;
        assert_eq!(result.pointer("/projects/0/outcome").unwrap(), "stillOff");
        assert_eq!(result.pointer("/projects/1/outcome").unwrap(), "staged");
        assert_eq!(
            get(&api, PROJECT).await.pointer("/state").unwrap(),
            "notSetUp"
        );
        cluster.update(|s| s.target_admission_refusals.clear());
        save(&api, &setup()).await;
        let now = get(&api, PATH).await;
        assert_eq!(now.pointer("/agent/provider").unwrap(), "openai");
        assert_eq!(get(&api, PROJECT).await.pointer("/state").unwrap(), "on");
        let field = now
            .pointer("/agent/credential/key")
            .unwrap()
            .as_str()
            .unwrap();
        cluster
            .inspect(|s| {
                for name in ["blog", "shop"] {
                    assert_eq!(
                        s.secret_values[&format!("{name}/{SECRET}")][field],
                        KEY.as_bytes()
                    );
                }
                assert!(!format!("{:?}", s.writes).contains(KEY));
            })
            .unwrap();
        assert!(
            recording
                .calls()
                .iter()
                .all(|call| !call.starts_with("reveal_secret")
                    && !call.starts_with("list_objects secrets")
                    && !call.starts_with("get_object secrets"))
        );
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
        body.as_object_mut()
            .unwrap()
            .insert("baseUrl".into(), json!(limit));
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
            *body.get_mut("baseUrl").unwrap() = json!(url);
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
        let old = active(&api).await;
        let mut body = setup();
        *body.get_mut("provider").unwrap() = json!("anthropic");
        *body.get_mut("key").unwrap() = Value::Null;
        assert_eq!(plan(&api, &body).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        *body.get_mut("provider").unwrap() = json!("openai");
        body.as_object_mut()
            .unwrap()
            .insert("baseUrl".into(), json!("https://proxy.example/v1"));
        *body.get_mut("key").unwrap() = Value::Null;
        assert_eq!(plan(&api, &body).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        *body.get_mut("key").unwrap() = json!("new-key");
        cluster.update(|s| {
            s.target_admission_refusals.insert(
                ResourceRef::of::<Secret>().target("blog", SECRET),
                Status::new(403, "Forbidden", KEY),
            );
        });
        let result = save(&api, &body).await;
        assert_eq!(result.get("builderProblem").unwrap(), "stagingFailed");
        assert_eq!(result.pointer("/projects/0/problem").unwrap(), "forbidden");
        let next = stored(&cluster, "shop", "new-key");
        assert_ne!(old, next);
        let previous = [(old.as_str(), KEY)];
        check(
            &api,
            &cluster,
            Some(&old),
            &previous,
            &[(&old, KEY), (&next, "new-key")],
        )
        .await;
        cluster.update(|s| s.target_admission_refusals.clear());
        save(&api, &body).await;
        let current = [(next.as_str(), "new-key")];
        check(&api, &cluster, Some(&next), &current, &current).await;
    }

    #[tokio::test]
    async fn a_refused_switch_keeps_the_old_keys() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        cluster.update(|s| {
            s.admission_refusals.insert(
                "ClusterBuilder/agent".into(),
                Status::new(403, "Forbidden", KEY),
            );
        });
        let body = json!({"op":"set","provider":"anthropic","model":"b","key":"new-key","projects":["blog"]});
        let saved = save(&api, &body).await;
        assert_eq!(saved.get("builderProblem").unwrap(), "forbidden");
        let next = stored(&cluster, "blog", "new-key");
        let previous = [(old.as_str(), KEY)];
        check(
            &api,
            &cluster,
            Some(&old),
            &[(&old, KEY), (&next, "new-key")],
            &previous,
        )
        .await;
        cluster.update(|s| s.admission_refusals.clear());
        save(&api, &keyless()).await;
        check(&api, &cluster, Some(&old), &previous, &previous).await;
    }

    #[tokio::test]
    async fn a_lost_switch_answer_is_checked_before_cleanup() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let lossy = app(&Recording::new(cluster.clone()).losing_answers_to("agent"));
        let saved = save(&lossy, &rotation()).await;
        assert!(saved.get("builderProblem").unwrap().is_null());
        let next = active(&api).await;
        assert_ne!(old, next);
        let current = [(next.as_str(), "new-key")];
        check(&api, &cluster, Some(&next), &current, &current).await;
    }

    #[tokio::test]
    async fn only_the_key_changes() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        save(&api, &rotation()).await;
        let next = active(&api).await;
        assert_ne!(old, next);
        let current = [(next.as_str(), "new-key")];
        check(&api, &cluster, Some(&next), &current, &current).await;
        let edit = json!({"op":"set","provider":"openai","model":"b","projects":["blog","shop"]});
        save(&api, &edit).await;
        check(&api, &cluster, Some(&next), &current, &current).await;
    }

    async fn hold_switch(
        recording: Recording<MemoryCluster>,
    ) -> (Arc<tokio::sync::Semaphore>, tokio::task::JoinHandle<Value>) {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let held = recording.holding_writes_of("agent", &gate);
        let slow = app(&held);
        let pending = tokio::spawn(async move { save(&slow, &rotation()).await });
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !held.calls().iter().any(|call| call == "write agent") {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        (gate, pending)
    }

    #[tokio::test]
    async fn an_uncertain_switch_keeps_both_keys() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let lossy = Recording::new(cluster.clone()).losing_answers_to("agent");
        let (gate, pending) = hold_switch(lossy).await;
        cluster.update(|s| {
            s.forbidden_resources
                .insert("clusterbuilders.builder.zeabur.com".into());
        });
        gate.add_permits(1);
        let saved = pending.await.unwrap();
        assert_eq!(saved.get("builderProblem").unwrap(), "unknown");
        assert_eq!(get(&api, PROJECT).await.get("state").unwrap(), "unknown");
        cluster.update(|s| s.forbidden_resources.clear());
        let next = stored(&cluster, "shop", "new-key");
        let both = [(old.as_str(), KEY), (next.as_str(), "new-key")];
        check(&api, &cluster, Some(&next), &both, &both).await;
    }

    #[tokio::test]
    async fn a_failed_patch_test_is_a_change() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let (gate, pending) = hold_switch(Recording::new(cluster.clone())).await;
        cluster.update(|s| {
            s.dynamic.first_mut().unwrap().metadata.resource_version = Some("changed".into());
            s.admission_refusals.insert(
                "ClusterBuilder/agent".into(),
                Status::new(422, "Invalid", KEY),
            );
        });
        gate.add_permits(1);
        let saved = pending.await.unwrap();
        assert_eq!(saved.get("builderProblem").unwrap(), "changed");
        let next = stored(&cluster, "blog", "new-key");
        let both = [(old.as_str(), KEY), (next.as_str(), "new-key")];
        check(&api, &cluster, Some(&old), &both, &both).await;
    }

    #[tokio::test]
    async fn a_keyless_save_finishes_cleanup() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let (gate, pending) = hold_switch(Recording::new(cluster.clone())).await;
        cluster.update(|s| {
            s.target_admission_refusals.insert(
                ResourceRef::of::<Secret>().target("blog", SECRET),
                Status::new(403, "Forbidden", KEY),
            );
        });
        gate.add_permits(1);
        let saved = pending.await.unwrap();
        assert!(saved.get("builderProblem").unwrap().is_null());
        assert_eq!(saved.pointer("/projects/0/outcome").unwrap(), "oldKey");
        assert_eq!(saved.pointer("/projects/0/problem").unwrap(), "forbidden");
        let next = active(&api).await;
        let current = [(next.as_str(), "new-key")];
        check(
            &api,
            &cluster,
            Some(&next),
            &[(&old, KEY), (&next, "new-key")],
            &current,
        )
        .await;
        cluster.update(|s| s.target_admission_refusals.clear());
        save(&api, &keyless()).await;
        check(&api, &cluster, Some(&next), &current, &current).await;
    }

    #[tokio::test]
    async fn a_project_stays_on_until_its_key_is_deleted() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let current = [(old.as_str(), KEY)];
        cluster.update(|s| {
            s.target_admission_refusals.insert(
                ResourceRef::of::<Secret>().target("blog", SECRET),
                Status::new(403, "Forbidden", KEY),
            );
        });
        let edit = json!({"op":"set","provider":"openai","model":"model-a","projects":["shop"]});
        let saved = save(&api, &edit).await;
        assert!(saved.get("builderProblem").unwrap().is_null());
        assert_eq!(saved.pointer("/projects/0/outcome").unwrap(), "stillOn");
        assert_eq!(saved.pointer("/projects/0/problem").unwrap(), "forbidden");
        check(&api, &cluster, Some(&old), &current, &current).await;
        cluster.update(|s| s.target_admission_refusals.clear());
        save(&api, &edit).await;
        check(&api, &cluster, Some(&old), &[], &current).await;
    }

    #[tokio::test]
    async fn keys_stay_until_the_builder_is_gone() {
        for issue in ["forbidden", "removalPending"] {
            let cluster = cluster();
            let api = app(&cluster);
            save(&api, &setup()).await;
            let old = active(&api).await;
            cluster.update(|s| {
                if issue == "forbidden" {
                    s.admission_refusals.insert(
                        "ClusterBuilder/agent".into(),
                        Status::new(403, "Forbidden", KEY),
                    );
                } else {
                    s.dynamic.first_mut().unwrap().metadata.finalizers =
                        Some(vec!["example.com/hold".into()]);
                }
            });
            let remove = json!({"op":"remove"});
            let saved = save(&api, &remove).await;
            assert_eq!(saved.get("builderProblem").unwrap(), issue);
            assert_eq!(saved.pointer("/projects/0/outcome").unwrap(), "kept");
            let previous = [(old.as_str(), KEY)];
            check(&api, &cluster, Some(&old), &previous, &previous).await;
            cluster.update(|s| {
                s.admission_refusals.clear();
                if issue == "removalPending" {
                    s.dynamic.clear();
                }
            });
            save(&api, &remove).await;
            check(&api, &cluster, None, &[], &[]).await;
        }
    }

    #[tokio::test]
    async fn a_recreated_project_needs_a_new_review() {
        let cluster = cluster();
        let api = app(&cluster);
        let body =
            json!({"op":"set","provider":"openai","model":"model-a","key":KEY,"projects":["shop"]});
        save(&api, &body).await;
        let old = active(&api).await;
        let (_, reviewed) = plan(&api, &rotation()).await;
        cluster.update(|s| {
            s.namespaces.first_mut().unwrap().metadata.uid = Some("replacement".into())
        });
        assert_eq!(
            apply(&api, &rotation(), &reviewed).await.0,
            StatusCode::CONFLICT
        );
        check(&api, &cluster, Some(&old), &[], &[(&old, KEY)]).await;
    }

    #[tokio::test]
    async fn an_unlisted_key_cannot_keep_a_project_on() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        cluster.update(|s| {
            s.objects
                .get_mut("blog")
                .unwrap()
                .secrets
                .first_mut()
                .unwrap()
                .secret
                .metadata
                .annotations = None;
        });
        assert_eq!(
            get(&api, PATH).await.pointer("/projects/0/state").unwrap(),
            "off"
        );
        assert_eq!(get(&api, PROJECT).await.get("state").unwrap(), "off");
        assert_eq!(
            plan(&api, &keyless()).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[tokio::test]
    async fn an_access_error_keeps_the_project_visible() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        cluster.update(|s| s.failed_reviews.extend([String::new(), "blog".into()]));
        let read = get(&api, PATH).await;
        assert_eq!(read.pointer("/projects/0/state").unwrap(), "unknown");
        assert_eq!(read.pointer("/projects/1/state").unwrap(), "on");
        assert_eq!(get(&api, PROJECT).await.get("state").unwrap(), "unknown");
        cluster.update(|s| {
            s.failed_reviews.remove("blog");
            s.forbidden_namespaces.insert("blog".into());
        });
        assert_eq!(
            send(&api, "GET", PROJECT, None).await.0,
            StatusCode::FORBIDDEN
        );
        cluster.update(|s| s.namespaces.clear());
        assert_eq!(
            send(&api, "GET", PROJECT, None).await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn imported_addresses_and_old_status_are_hidden() {
        let cluster = with_auth(&json!({"type":"apiKey","apiKey":{"name":SECRET,"key":"old"}}));
        cluster.update(|s| {
            let builder = s.dynamic.first_mut().unwrap();
            builder.metadata.generation = Some(5);
            builder
                .data
                .pointer_mut("/spec/agent/model")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert(
                    "baseUrl".into(),
                    json!(format!(
                        "https://user:{KEY}@proxy.example/v1?key={KEY}#{KEY}"
                    )),
                );
            builder
                .data
                .pointer_mut("/status/conditions/0")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert("observedGeneration".into(), json!(4));
        });
        let api = app(&cluster);
        let read = get(&api, PATH).await;
        assert_eq!(read.get("baseUrl").unwrap(), "https://proxy.example/v1");
        assert_eq!(
            read.pointer("/agent/readiness/reason").unwrap(),
            "latestGenerationNotObserved"
        );
        assert_eq!(read.pointer("/agent/conditions").unwrap(), &json!([]));
        let (status, reviewed) = plan(&api, &rotation()).await;
        assert_eq!(status, StatusCode::OK);
        assert!(reviewed.to_string().contains("https://proxy.example/v1"));
    }

    #[tokio::test]
    async fn model_edits_and_removals_need_no_key() {
        let cluster = cluster();
        let api = app(&cluster);
        let mut body = setup();
        *body.get_mut("key").unwrap() = Value::Null;
        assert_eq!(plan(&api, &body).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        *body.get_mut("projects").unwrap() = json!([]);
        save(&api, &body).await;
        assert_eq!(get(&api, PROJECT).await.pointer("/state").unwrap(), "off");
        save(&api, &setup()).await;
        *body.get_mut("model").unwrap() = json!("model-b");
        *body.get_mut("projects").unwrap() = json!(["shop"]);
        let result = save(&api, &body).await;
        assert_eq!(result.pointer("/projects/0/outcome").unwrap(), "turnedOff");
        assert_eq!(result.pointer("/projects/1/outcome").unwrap(), "stillOn");
        assert_eq!(get(&api, PROJECT).await.pointer("/state").unwrap(), "off");
        *body.get_mut("projects").unwrap() = json!(["blog", "shop"]);
        assert_eq!(plan(&api, &body).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        cluster.update(|s| {
            s.dynamic.push(serde_json::from_value(json!({"apiVersion":"builder.zeabur.com/v1alpha1","kind":"Build",
                "metadata":{"name":"build-1","namespace":"shop","labels":{"zeabur.com/service":"docs"}},
                "spec":{"builderRef":"agent","output":{"image":"registry/docs:v1"}}})).unwrap());
            s.objects.get_mut("shop").unwrap().unreadable.push(zeabur_kube::Unreadable {
                request: zeabur_core::problem::Denied::new("list", "apps", "deployments", Some("shop"), None),
                status: Status::new(403, "Forbidden", "denied"),
            });
        });
        let remove = json!({"op":"remove"});
        let (_, planned) = plan(&api, &remove).await;
        assert_eq!(planned.pointer("/services/shop").unwrap(), &json!(["docs"]));
        assert_eq!(planned.get("unreadProjects").unwrap(), &json!(["shop"]));
        save(&api, &remove).await;
        assert_eq!(get(&api, PATH).await.pointer("/exists").unwrap(), false);
        assert_eq!(
            get(&api, PATH).await.pointer("/projects/1/state").unwrap(),
            "notSetUp"
        );
    }

    #[tokio::test]
    async fn a_foreign_secret_survives_a_rotation_and_removal() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let (_, reviewed) = plan(&api, &setup()).await;
        cluster.update(|s| {
            s.objects
                .get_mut("blog")
                .unwrap()
                .secrets
                .first_mut()
                .unwrap()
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
        *change.get_mut("key").unwrap() = json!("replacement");
        let before = cluster.inspect(|s| s.secret_values.clone()).unwrap();
        let (_, reviewed) = plan(&api, &change).await;
        assert_eq!(
            reviewed.pointer("/projects/0/problem").unwrap(),
            "foreignSecret"
        );
        assert_eq!(
            apply(&api, &change, &reviewed).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        cluster
            .inspect(|s| assert_eq!(s.secret_values, before))
            .unwrap();
        assert_eq!(get(&api, PROJECT).await.get("state").unwrap(), "off");
        let removed = save(&api, &json!({"op":"remove"})).await;
        assert_eq!(
            removed.pointer("/projects/0/problem").unwrap(),
            "foreignSecret"
        );
        assert_eq!(removed.pointer("/projects/1/outcome").unwrap(), "turnedOff");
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

    async fn check_external_edit(api: &Router, cluster: &MemoryCluster, name: &str) {
        for projects in [json!([]), json!(["shop"])] {
            let edit = json!({"op":"set","provider":"anthropic","model":"b","projects":projects});
            let (status, problem) = plan(api, &edit).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
            assert!(
                problem
                    .get("detail")
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .contains(name)
            );
        }
        let edit = json!({"op":"set","provider":"anthropic","model":"b","projects":["blog"]});
        let (_, planned) = plan(api, &edit).await;
        assert_eq!(
            planned.pointer("/projects").unwrap(),
            &json!([
                {"project":"blog","change":"keepOn","problem":null},
                {"project":"shop","change":"keepOff","problem":null}
            ])
        );
        assert!(
            save(api, &edit)
                .await
                .pointer("/builderProblem")
                .unwrap()
                .is_null()
        );
        assert_eq!(get(api, PATH).await.pointer("/agent/model").unwrap(), "b");
        cluster
            .inspect(|s| assert!(s.writes.iter().all(|w| w.target.kind == "ClusterBuilder")))
            .unwrap();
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
            assert_eq!(read.pointer("/projects/0/state").unwrap(), "on");
            assert_eq!(read.pointer("/projects/1/state").unwrap(), "off");
            assert_eq!(
                get(&api, PROJECT).await,
                json!({"state":"on","canEnable":false,"missing":null})
            );
            assert_eq!(
                get(&api, shop).await,
                json!({"state":"off","canEnable":false,"missing":missing})
            );

            check_external_edit(&api, &cluster, name).await;
            cluster.update(|s| {
                s.forbidden_resources.insert(resource.into());
                s.forbidden_in_namespaces.insert(resource.into());
            });
            assert_eq!(
                get(&api, PATH).await.pointer("/projects/0/state").unwrap(),
                "unknown"
            );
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
                planned.pointer("/projects").unwrap(),
                &json!([
                    {"project":"blog","change":"enable","problem":null},
                    {"project":"shop","change":"disable","problem":null}
                ])
            );
            let result = save(&api, &replacement).await;
            assert!(result.pointer("/builderProblem").unwrap().is_null());
            assert_eq!(result.pointer("/projects/0/outcome").unwrap(), "updated");
            assert_eq!(result.pointer("/projects/1/outcome").unwrap(), "turnedOff");
            assert_eq!(
                get(&api, PATH)
                    .await
                    .pointer("/agent/credential/name")
                    .unwrap(),
                SECRET
            );
            assert_eq!(get(&api, PROJECT).await.pointer("/state").unwrap(), "on");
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
        cluster.update(|s| {
            s.dynamic.push(serde_json::from_value(json!({
            "apiVersion":"v1","kind":"ServiceAccount","metadata":{"namespace":"blog","name":"bot"}
        })).unwrap())
        });
        let body = json!({"op":"set","provider":"anthropic","model":"b","projects":["blog"]});
        assert_eq!(
            get(&api, PATH).await.pointer("/signIn").unwrap(),
            "anthropicFederation"
        );
        save(&api, &body).await;
        cluster
            .inspect(|s| {
                assert_eq!(
                    s.dynamic
                        .first()
                        .unwrap()
                        .data
                        .pointer("/spec/agent/model/auth")
                        .unwrap(),
                    &auth
                )
            })
            .unwrap();
        assert_eq!(
            plan(&api, &setup()).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let mut replacement = setup();
        replacement
            .as_object_mut()
            .unwrap()
            .insert("useApiKey".into(), json!(true));
        save(&api, &replacement).await;
        let (_, reviewed) = plan(&api, &replacement).await;
        cluster.update(|s| {
            s.dynamic.first_mut().unwrap().metadata.labels =
                Some([("argocd.argoproj.io/instance".to_owned(), "app".to_owned())].into());
        });
        let now = get(&api, PATH).await;
        assert_eq!(now.pointer("/managedBy").unwrap(), "Argo CD");
        assert_eq!(now.pointer("/canChange").unwrap(), false);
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
        assert_eq!(saved.pointer("/projects/0/outcome").unwrap(), "unknown");
        assert_eq!(
            get(&api, PROJECT).await.pointer("/state").unwrap(),
            "notSetUp"
        );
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
        assert_eq!(saved.pointer("/builderProblem").unwrap(), "invalidSettings");
        assert_eq!(saved.pointer("/projects/0/outcome").unwrap(), "staged");
        assert_eq!(
            get(&api, PROJECT).await.pointer("/state").unwrap(),
            "notSetUp"
        );
        cluster.update(|s| s.create_refusals.clear());
        let mut without = setup();
        *without.get_mut("key").unwrap() = Value::Null;
        assert_eq!(
            plan(&api, &without).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        save(&api, &setup()).await;
        assert_eq!(get(&api, PROJECT).await.pointer("/state").unwrap(), "on");
        let builds = get(&api, "/api/v1/projects/blog/builds").await;
        assert_eq!(builds.pointer("/agent/model").unwrap(), "model-a");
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
        assert_eq!(read.pointer("/canChange").unwrap(), false);
        assert_eq!(read.pointer("/projects/0/project").unwrap(), "blog");
        assert_eq!(read.pointer("/projects/0/state").unwrap(), "on");
        assert!(!read.to_string().contains("shop"));
        assert_eq!(plan(&api, &setup()).await.0, StatusCode::FORBIDDEN);
    }
}
