//! Review, apply and retry against the caller's cluster.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::cluster::ai_builder::{AiBuilderApply, LABEL};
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
            .pointer("/agent/credential/name")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn stored(cluster: &MemoryCluster, project: &str, value: &str) -> String {
        cluster
            .inspect(|s| {
                s.secret_values
                    .iter()
                    .find_map(|(path, values)| {
                        let name = path.strip_prefix(&format!("{project}/"))?;
                        (values.get("api-key")?.as_slice() == value.as_bytes())
                            .then(|| name.to_owned())
                    })
                    .unwrap()
            })
            .unwrap()
    }

    async fn check(
        api: &Router,
        cluster: &MemoryCluster,
        active: Option<&str>,
        blog: &[(&str, &str)],
        shop: &[(&str, &str)],
    ) {
        let read = get(api, PATH).await;
        assert_eq!(
            read.pointer("/agent/credential/name")
                .and_then(Value::as_str),
            active
        );
        assert_eq!(read.get("exists").unwrap(), active.is_some());
        let mut values = BTreeMap::new();
        for (name, expected) in [("blog", blog), ("shop", shop)] {
            for (secret, value) in expected {
                let data = [("api-key".to_owned(), value.as_bytes().to_vec())];
                values.insert(format!("{name}/{secret}"), BTreeMap::from(data));
            }
            let state = match active {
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
        cluster
            .inspect(|s| assert_eq!(s.secret_values, values))
            .unwrap();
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
        assert_eq!(send(&api, "GET", PATH, None).await.0, StatusCode::FORBIDDEN);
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
        assert_eq!(plan(&api, &setup()).await.0, StatusCode::FORBIDDEN);
        assert_eq!(
            get(&api, PROJECT).await.pointer("/state").unwrap(),
            "notSetUp"
        );
        cluster.update(|s| {
            s.refused_rights.clear();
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
    async fn only_immutable_secrets_get_the_key() {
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
            s.create_refusals
                .insert("Secret".into(), Status::new(403, "Forbidden", KEY));
        });
        let mut body = setup();
        let (_, planned) = plan(&api, &body).await;
        *body.get_mut("key").unwrap() = json!("different");
        assert_eq!(planned, plan(&api, &body).await.1);
        let result = save(&api, &setup()).await;
        assert_eq!(result.pointer("/projects/0/problem").unwrap(), "forbidden");
        cluster.update(|s| s.create_refusals.clear());
        save(&api, &setup()).await;
        let name = active(&api).await;
        assert!(name.starts_with("zeabur-ai-builder-"));
        let keys = [(name.as_str(), KEY)];
        check(&api, &cluster, Some(&name), &keys, &keys).await;
        cluster
            .inspect(|s| {
                for secret in s.objects.values().flat_map(|o| &o.secrets) {
                    assert_eq!(secret.secret.immutable, Some(true));
                    assert_eq!(
                        secret
                            .secret
                            .metadata
                            .labels
                            .as_ref()
                            .unwrap()
                            .get(LABEL)
                            .unwrap(),
                        "true"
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
        save(&api, &body).await;
        assert_ne!(active(&api).await, old);
    }

    #[tokio::test]
    async fn a_refusal_keeps_the_previous_keys() {
        for project in ["blog", "shop", "agent"] {
            let cluster = cluster();
            let api = app(&cluster);
            save(&api, &setup()).await;
            let old = active(&api).await;
            cluster.update(|s| {
                if project == "agent" {
                    s.admission_refusals.insert(
                        "ClusterBuilder/agent".into(),
                        Status::new(403, "Forbidden", KEY),
                    );
                } else {
                    s.forbidden_namespaces.insert(project.into());
                }
            });
            let saved = save(&api, &rotation()).await;
            let issue = if project == "agent" {
                "forbidden"
            } else {
                "stagingFailed"
            };
            assert_eq!(saved.get("builderProblem").unwrap(), issue);
            cluster.update(|s| s.forbidden_namespaces.clear());
            let previous = [(old.as_str(), KEY)];
            check(&api, &cluster, Some(&old), &previous, &previous).await;
            assert_eq!(saved.pointer("/projects/0/unusedKey"), Some(&json!(false)));
        }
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
    async fn retry_after_creation_or_rotation_keeps_the_new_key() {
        let cluster = cluster();
        let api = app(&Recording::new(cluster.clone()).retrying_writes_of("agent"));
        for (request, value) in [(setup(), KEY), (rotation(), "new-key")] {
            let saved = save(&api, &request).await;
            assert_eq!(saved.get("builderProblem"), Some(&Value::Null));
            let name = active(&api).await;
            let keys = [(name.as_str(), value)];
            check(&api, &cluster, Some(&name), &keys, &keys).await;
        }
    }

    #[tokio::test]
    async fn another_builder_keeps_its_key() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let (gate, pending) = hold_switch(Recording::new(cluster.clone()), rotation()).await;
        cluster.update(|s| {
            let mut other = s.dynamic.first().unwrap().clone();
            other.metadata.name = Some("other".into());
            s.dynamic.push(other);
        });
        gate.add_permits(1);
        let result = pending.await.unwrap();
        assert_eq!(
            result.pointer("/projects/0/leftoverKeys"),
            Some(&json!([old]))
        );
        save(&api, &json!({"op":"remove"})).await;
        let keys = [(old.as_str(), KEY)];
        check(&api, &cluster, None, &keys, &keys).await;
    }

    #[tokio::test]
    async fn cleanup_ignores_foreign_secrets() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let foreign = "zeabur-ai-builder-backup";
        cluster.update(|s| {
            let secrets = &mut s.objects.get_mut("blog").unwrap().secrets;
            let mut backup = secrets.first().unwrap().clone();
            backup.secret.metadata.name = Some(foreign.into());
            secrets.push(backup);
            secrets.first_mut().unwrap().secret.metadata.labels = None;
        });
        save(&api, &json!({"op":"remove"})).await;
        cluster
            .inspect(|s| {
                let blog = &s.objects["blog"];
                assert!(
                    blog.secrets
                        .iter()
                        .any(|k| k.secret.metadata.name.as_deref() == Some(foreign))
                );
            })
            .unwrap();
        assert_eq!(stored(&cluster, "blog", KEY), old);
    }

    #[tokio::test]
    async fn a_terminating_secret_cannot_be_reused() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        cluster.update(|s| {
            let secret = &mut s
                .objects
                .get_mut("blog")
                .unwrap()
                .secrets
                .first_mut()
                .unwrap()
                .secret;
            secret.metadata.deletion_timestamp =
                Some(serde_json::from_value(json!("2026-12-10T00:00:00Z")).unwrap());
        });
        assert_eq!(get(&api, PROJECT).await.get("state"), Some(&json!("off")));
        assert_eq!(
            get(&api, PATH).await.pointer("/projects/0/state"),
            Some(&json!("off"))
        );
        assert_eq!(
            plan(&api, &keyless()).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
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
        body: Value,
    ) -> (Arc<tokio::sync::Semaphore>, tokio::task::JoinHandle<Value>) {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let held = recording.holding_writes_of("agent", &gate);
        let slow = app(&held);
        let pending = tokio::spawn(async move { save(&slow, &body).await });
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
    async fn cleanup_blocks_a_staged_switch() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let (gate, pending) = hold_switch(Recording::new(cluster.clone()), rotation()).await;
        save(&api, &keyless()).await;
        gate.add_permits(1);
        assert_eq!(
            pending.await.unwrap().get("builderProblem"),
            Some(&json!("changed"))
        );
        let keys = [(old.as_str(), KEY)];
        check(&api, &cluster, Some(&old), &keys, &keys).await;
    }

    #[tokio::test]
    async fn cleanup_and_a_later_rotation_compete() {
        for switch_first in [true, false] {
            let cluster = cluster();
            let api = app(&cluster);
            save(&api, &setup()).await;
            let old = active(&api).await;
            let mut edit = keyless();
            *edit.get_mut("projects").unwrap() = json!(["shop"]);
            let (cleanup, first) = hold_switch(Recording::new(cluster.clone()), edit).await;
            let (switch, second) = hold_switch(Recording::new(cluster.clone()), rotation()).await;
            let (winner, won, loser, lost) = if switch_first {
                (switch, second, cleanup, first)
            } else {
                (cleanup, first, switch, second)
            };
            winner.add_permits(1);
            assert!(won.await.unwrap().get("builderProblem").unwrap().is_null());
            loser.add_permits(1);
            assert_eq!(
                lost.await.unwrap().get("builderProblem"),
                Some(&json!("changed"))
            );
            if switch_first {
                let next = active(&api).await;
                let keys = [(next.as_str(), "new-key")];
                check(&api, &cluster, Some(&next), &keys, &keys).await;
            } else {
                check(&api, &cluster, Some(&old), &[], &[(&old, KEY)]).await;
            }
        }
    }

    #[tokio::test]
    async fn removal_blocks_a_staged_switch() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let (gate, pending) = hold_switch(Recording::new(cluster.clone()), rotation()).await;
        save(&api, &json!({"op":"remove"})).await;
        gate.add_permits(1);
        let lost = pending.await.unwrap();
        assert_eq!(lost.pointer("/projects/0/state"), Some(&json!("notSetUp")));
        check(&api, &cluster, None, &[], &[]).await;
    }

    #[tokio::test]
    async fn unreadable_builders_keep_both_keys() {
        for lost in [true, false] {
            let cluster = cluster();
            let api = app(&cluster);
            save(&api, &setup()).await;
            let old = active(&api).await;
            let mut recording = Recording::new(cluster.clone());
            if lost {
                recording = recording.losing_answers_to("agent");
            }
            let (gate, pending) = hold_switch(recording, rotation()).await;
            cluster.update(|s| {
                s.forbidden_resources
                    .insert("clusterbuilders.builder.zeabur.com".into());
            });
            gate.add_permits(1);
            let saved = pending.await.unwrap();
            let problem = if lost { json!("unknown") } else { Value::Null };
            assert_eq!(saved.get("builderProblem"), Some(&problem));
            assert_eq!(saved.pointer("/projects/0/state"), Some(&json!("unknown")));
            assert_eq!(get(&api, PROJECT).await.get("state").unwrap(), "unknown");
            cluster.update(|s| s.forbidden_resources.clear());
            let next = stored(&cluster, "shop", "new-key");
            let leftover = if lost { json!([]) } else { json!([old]) };
            assert_eq!(saved.pointer("/projects/1/leftoverKeys"), Some(&leftover));
            let both = [(old.as_str(), KEY), (next.as_str(), "new-key")];
            check(&api, &cluster, Some(&next), &both, &both).await;
        }
    }

    #[tokio::test]
    async fn a_failed_read_after_saving_is_unknown() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let (gate, pending) = hold_switch(Recording::new(cluster.clone()), rotation()).await;
        cluster.update(|s| {
            s.forbidden_resources.insert("secrets".into());
            s.forbidden_in_namespaces.insert("secrets".into());
        });
        gate.add_permits(1);
        let result = pending.await.unwrap();
        assert!(result.get("builderProblem").unwrap().is_null());
        assert_eq!(result.pointer("/projects/0/state"), Some(&json!("unknown")));
        assert_eq!(
            result.pointer("/projects/0/problem"),
            Some(&json!("cantRead"))
        );
    }

    #[tokio::test]
    async fn a_failed_patch_test_is_a_change() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let (gate, pending) = hold_switch(Recording::new(cluster.clone()), rotation()).await;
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
        let previous = [(old.as_str(), KEY)];
        check(&api, &cluster, Some(&old), &previous, &previous).await;
    }

    #[tokio::test]
    async fn a_keyless_save_finishes_cleanup() {
        for (project, path) in [("blog", "/projects/0"), ("shop", "/projects/1")] {
            let cluster = cluster();
            let api = app(&cluster);
            save(&api, &setup()).await;
            let old = active(&api).await;
            cluster.update(|s| {
                s.target_admission_refusals.insert(
                    ResourceRef::of::<Secret>().target(project, &old),
                    Status::new(403, "Forbidden", KEY),
                );
            });
            let saved = save(&api, &rotation()).await;
            assert!(saved.get("builderProblem").unwrap().is_null());
            let row = saved.pointer(path).unwrap();
            assert_eq!(row.get("unusedKey"), Some(&json!(true)));
            assert_eq!(row.get("problem"), Some(&json!("forbidden")));
            assert_eq!(row.get("state"), Some(&json!("on")));
            assert_eq!(stored(&cluster, project, KEY), old);
            let next = active(&api).await;
            let current = [(next.as_str(), "new-key")];
            cluster.update(|s| s.target_admission_refusals.clear());
            save(&api, &keyless()).await;
            check(&api, &cluster, Some(&next), &current, &current).await;
        }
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
                ResourceRef::of::<Secret>().target("blog", &old),
                Status::new(403, "Forbidden", KEY),
            );
        });
        let edit = json!({"op":"set","provider":"openai","model":"model-a","projects":["shop"]});
        let saved = save(&api, &edit).await;
        assert!(saved.get("builderProblem").unwrap().is_null());
        assert_eq!(saved.pointer("/projects/0/state").unwrap(), "on");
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
            assert_eq!(saved.pointer("/projects/0/state").unwrap(), "on");
            if issue == "removalPending" {
                assert_eq!(get(&api, PATH).await.get("canChange"), Some(&json!(false)));
                for body in [keyless(), rotation()] {
                    assert_eq!(plan(&api, &body).await.0, StatusCode::CONFLICT);
                }
            }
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
    async fn a_removal_can_be_finished_after_the_builder_is_gone() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        assert_eq!(get(&api, PATH).await.get("keysLeft"), Some(&json!([])));
        let old = active(&api).await;
        cluster.update(|s| {
            s.target_admission_refusals.insert(
                ResourceRef::of::<Secret>().target("blog", &old),
                Status::new(403, "Forbidden", KEY),
            );
        });
        let remove = json!({"op":"remove"});
        save(&api, &remove).await;
        let read = get(&api, PATH).await;
        assert_eq!(read.get("exists"), Some(&json!(false)));
        assert_eq!(read.get("canRemove"), Some(&json!(true)));
        assert_eq!(read.get("keysLeft"), Some(&json!(["blog"])));
        cluster.update(|s| s.target_admission_refusals.clear());
        save(&api, &remove).await;
        assert_eq!(get(&api, PATH).await.get("keysLeft"), Some(&json!([])));
        check(&api, &cluster, None, &[], &[]).await;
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
            s.namespaces.first_mut().unwrap().metadata.uid = Some("replacement".into());
        });
        assert_eq!(
            apply(&api, &rotation(), &reviewed).await.0,
            StatusCode::CONFLICT
        );
        check(&api, &cluster, Some(&old), &[], &[(&old, KEY)]).await;
    }

    #[tokio::test]
    async fn project_access_can_be_unknown_or_denied() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        cluster.update(|s| {
            s.failed_reviews.insert("blog".into());
        });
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
        let cluster = with_auth(
            &json!({"type":"apiKey","apiKey":{"name":"zeabur-ai-builder-example","key":"api-key"}}),
        );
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
        let mut request = rotation();
        request
            .as_object_mut()
            .unwrap()
            .insert("useApiKey".into(), json!(true));
        let (status, reviewed) = plan(&api, &request).await;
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
        assert_eq!(result.pointer("/projects/0/state").unwrap(), "off");
        assert_eq!(result.pointer("/projects/1/state").unwrap(), "on");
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
            if kind == "ServiceAccount" {
                cluster.update(|s| {
                    s.forbidden_resources.insert("secrets".into());
                    s.forbidden_in_namespaces.insert("secrets".into());
                });
                assert_eq!(
                    get(&api, PATH).await.pointer("/projects/0/state").unwrap(),
                    "on"
                );
            }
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
            let result = save(&api, &replacement).await;
            assert!(result.pointer("/builderProblem").unwrap().is_null());
            assert_eq!(result.pointer("/projects/0/state").unwrap(), "on");
            assert_eq!(result.pointer("/projects/1/state").unwrap(), "off");
            assert_eq!(active(&api).await, stored(&cluster, "blog", KEY));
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
        })).unwrap());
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
                );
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
        check(&api, &cluster, None, &[], &[]).await;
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
    async fn federation_can_clean_up_a_failed_switch() {
        let cluster = with_auth(&federation());
        let api = app(&cluster);
        cluster.update(|s|{
            s.dynamic.push(serde_json::from_value(json!({"apiVersion":"v1","kind":"ServiceAccount","metadata":{"namespace":"blog","name":"bot"}})).unwrap());
            s.admission_refusals.insert("ClusterBuilder/agent".into(), Status::new(403,"Forbidden",KEY));
        });
        let keep = json!({"op":"set","provider":"anthropic","model":"a","projects":["blog"]});
        let mut changed = keep.clone();
        changed
            .as_object_mut()
            .unwrap()
            .insert("baseUrl".into(), json!("https://other.example"));
        assert_eq!(
            plan(&api, &changed).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let switch = json!({"op":"set","provider":"openai","model":"a","projects":["blog"],"useApiKey":true,"key":KEY});
        let (gate, pending) = hold_switch(Recording::new(cluster.clone()), switch).await;
        let name = stored(&cluster, "blog", KEY);
        cluster.update(|s| {
            s.admission_refusals
                .insert(format!("Secret/{name}"), Status::new(403, "Forbidden", KEY));
        });
        gate.add_permits(1);
        let saved = pending.await.unwrap();
        assert_eq!(saved.pointer("/projects/0/unusedKey"), Some(&json!(true)));
        assert_eq!(
            saved.pointer("/projects/0/leftoverKeys"),
            Some(&json!([name]))
        );
        cluster.update(|s| {
            s.admission_refusals.clear();
        });
        save(&api, &keep).await;
        assert_eq!(active(&api).await, "bot");
        assert!(cluster.inspect(|s| s.secret_values.is_empty()).unwrap());
    }

    #[tokio::test]
    async fn settings_need_access_to_every_project() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        let old = active(&api).await;
        let (_, reviewed) = plan(&api, &rotation()).await;
        cluster.update(|s| {
            s.writes.clear();
            s.refused_rights.insert("delete secrets".into());
        });
        assert_eq!(get(&api, PROJECT).await.get("state"), Some(&json!("on")));
        let (status, problem) = send(&api, "GET", PATH, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            problem.get("denied"),
            Some(&json!({"verb":"delete","group":"","resource":"secrets"}))
        );
        assert_eq!(plan(&api, &rotation()).await.0, StatusCode::FORBIDDEN);
        assert_eq!(
            apply(&api, &rotation(), &reviewed).await.0,
            StatusCode::FORBIDDEN
        );
        cluster
            .inspect(|s| assert_eq!(s.writes, Vec::<zeabur_kube::WriteRequest>::new()))
            .unwrap();
        cluster.update(|s| s.refused_rights.clear());
        let keys = [(old.as_str(), KEY)];
        check(&api, &cluster, Some(&old), &keys, &keys).await;
    }

    #[tokio::test]
    async fn a_refused_key_shows_until_it_is_replaced() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "buildruns",
                "BuildRun",
                true,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion":"builder.zeabur.com/v1alpha1","kind":"BuildRun",
                    "metadata":{"namespace":"blog","name":"docs-1","creationTimestamp":"2099-01-01T00:00:00Z"},
                    "spec":{"buildRef":"docs","revision":"1ce75d0"},
                    "status":{"phase":"Failed","reason":"PlanFailed","builder":"agent",
                        "completionTime":"2099-01-01T00:01:00Z",
                        "plan":{"stopped":"ModelFailed","modelCalled":true,
                            "detail":"ProviderResponseError: status 401 Unauthorized: {}"}}
                }))
                .unwrap(),
            );
        });
        let refused = |settings: &Value, project: usize| {
            settings
                .pointer(&format!("/projects/{project}/refusedAt"))
                .cloned()
        };
        let read = get(&api, PATH).await;
        assert_eq!(refused(&read, 0), Some(json!("2099-01-01T00:01:00Z")));
        assert_eq!(refused(&read, 1), Some(Value::Null));

        // The second key came while the build ran, so the build may have asked with the first.
        for replaced in ["2099-01-02T00:00:00Z", "2099-01-01T00:00:30Z"] {
            cluster.update(|s| {
                let blog = s.objects.get_mut("blog").unwrap();
                let secret = &mut blog.secrets.first_mut().unwrap().secret;
                secret.metadata.creation_timestamp =
                    Some(serde_json::from_value(json!(replaced)).unwrap());
            });
            assert_eq!(refused(&get(&api, PATH).await, 0), Some(Value::Null));
        }
    }

    #[tokio::test]
    async fn a_model_the_provider_does_not_have_shows_until_it_is_changed() {
        let cluster = cluster();
        let api = app(&cluster);
        save(&api, &setup()).await;
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "buildruns",
                "BuildRun",
                true,
            ));
        });
        let ran = |project: &str, day: u8, builder: &str, plan: Value| {
            cluster.update(|s| {
                s.dynamic.push(
                    serde_json::from_value(json!({
                        "apiVersion":"builder.zeabur.com/v1alpha1","kind":"BuildRun",
                        "metadata":{"namespace":project,"name":format!("docs-{day}"),
                            "creationTimestamp":format!("2099-01-0{day}T00:00:00Z")},
                        "spec":{"buildRef":"docs","revision":"1ce75d0"},
                        "status":{"phase":"Failed","reason":"PlanFailed","builder":builder,
                            "completionTime":format!("2099-01-0{day}T00:01:00Z"),"plan":plan}
                    }))
                    .unwrap(),
                );
            });
        };
        let unknown = json!({"stopped":"ModelFailed","modelCalled":true,"detail":
            "ProviderResponseError: status 404 Not Found: The model `model-a` does not exist"});
        // Such as another address of the provider, with the same model and key.
        let changed = |at: &str| {
            cluster.update(|s| {
                let builder = s.dynamic.iter_mut().find(|o| {
                    o.types.as_ref().is_some_and(|t| t.kind == "ClusterBuilder")
                        && o.metadata.name.as_deref() == Some("agent")
                });
                builder.unwrap().metadata.managed_fields = Some(vec![
                    serde_json::from_value(
                        json!({"manager":"zeabur","operation":"Apply","time":at}),
                    )
                    .unwrap(),
                ]);
            });
        };
        let since = |settings: Value| settings.get("modelUnknownAt").cloned();

        ran("blog", 3, "agent", unknown.clone());
        let answered = json!({"dockerfile":"agent","modelCalled":true});
        ran("shop", 4, "agent-of-a-team", answered.clone());
        assert_eq!(
            since(get(&api, PATH).await),
            Some(json!("2099-01-03T00:01:00Z"))
        );
        changed("2099-01-04T00:00:00Z");
        assert_eq!(since(get(&api, PATH).await), Some(Value::Null));
        ran("blog", 5, "agent", unknown);
        assert_eq!(
            since(get(&api, PATH).await),
            Some(json!("2099-01-05T00:01:00Z"))
        );
        ran("shop", 6, "agent", answered);
        assert_eq!(since(get(&api, PATH).await), Some(Value::Null));
    }
}
