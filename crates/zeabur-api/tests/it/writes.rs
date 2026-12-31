//! Plan, then apply, against an in-memory cluster: a plan writes nothing; an apply carries out
//! exactly the reviewed writes, dry runs first, and refuses a write outside the project or one
//! whose object changed since the plan; of many applies of one plan, one wins.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::Router;
    use axum::http::StatusCode;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::{Value, json};
    use tokio::sync::Semaphore;
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace};
    use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource, WriteBody};

    use crate::common::{app, apply_body, send};
    use crate::support::TestApi;

    fn deployment(name: &str, labels: &Value) -> Deployment {
        serde_json::from_value(json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": "shop", "resourceVersion": "41", "labels": labels},
            "spec": {
                "selector": {"matchLabels": {"app": name}},
                "template": {
                    "metadata": {"labels": {"app": name}},
                    "spec": {"containers": [{"name": "app", "image": "example/app:1",
                        "env": [{"name": "MODE", "value": "production"}]}]}
                }
            }
        }))
        .unwrap()
    }

    pub(crate) fn cluster() -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec!["developers".to_owned()],
                ..Identity::default()
            },
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![
                        deployment("web", &json!({"app": "web"})),
                        deployment("chart", &json!({"app.kubernetes.io/managed-by": "Helm"})),
                    ],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    async fn post(app: Router, uri: &str, body: &Value) -> (StatusCode, Value) {
        send(&app, "POST", uri, Some(body)).await
    }

    fn keep_file(path: &str, text: &str) -> Value {
        json!({"op":"keepFile","workload":{"kind":"Deployment","name":"web"},
            "container":"app","path":path,"content":{"text":text},"secret":true})
    }

    async fn file_version(app: &Router, secret: bool) -> String {
        let (path, pointer) = if secret {
            ("secrets", "/items/0/resourceVersion")
        } else {
            ("configmaps", "/items/0/origin/resourceVersion")
        };
        let (status, body) = send(app, "GET", &format!("/api/v1/projects/shop/{path}"), None).await;
        assert_eq!(status, StatusCode::OK);
        body.pointer(pointer).unwrap().as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn a_file_edit_respects_the_version_opened_before_review_and_apply() {
        for secret in [false, true] {
            let cluster = cluster();
            let app = app(&cluster);
            let mut kept = keep_file("/config", "original");
            kept["secret"] = json!(secret);
            let created = crate::support::planned_and_applied(&app, "shop", json!([kept])).await;
            let name = created.pointer("/objects/0/target/name").unwrap();
            let kind = if secret { "Secret" } else { "ConfigMap" };
            let version = file_version(&app, secret).await;
            let plan_url = "/api/v1/projects/shop/plan";
            let (status, _) = post(app.clone(), plan_url, &json!({"changes":[kept]})).await;
            assert_eq!(status, StatusCode::CONFLICT);
            kept["content"] = json!({"text":"draft"});
            kept["resourceVersion"] = json!(version);
            let edit = |value: &str| {
                json!({"op":"data","kind":kind,"name":name,"resourceVersion":version,
                "changes":[{"op":"set","key":"file","value":value}]})
            };
            let draft = edit("draft");
            let reviewed = plan(&app, &json!({"changes":[draft]})).await;
            if secret {
                assert!(!reviewed.to_string().contains("draft"));
                assert!(!reviewed.to_string().contains(&STANDARD.encode("original")));
            }
            crate::support::planned_and_applied(&app, "shop", json!([edit("later")])).await;
            for stale in [&draft, &kept] {
                let (status, problem) =
                    post(app.clone(), plan_url, &json!({"changes":[stale]})).await;
                assert_eq!(status, StatusCode::CONFLICT, "{kind}");
                assert_eq!(problem.pointer("/code"), Some(&json!("file_changed")));
            }
            let (status, _) = post(
                app.clone(),
                "/api/v1/projects/shop/apply",
                &apply_body(&json!([draft]), &reviewed),
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT);
            cluster
                .inspect(|s| {
                    if secret {
                        let at = format!("shop/{}", name.as_str().unwrap());
                        assert_eq!(s.secret_values[&at]["file"], b"later");
                    } else {
                        assert_eq!(
                            s.objects["shop"].config_maps[0].data.as_ref().unwrap()["file"],
                            "later"
                        );
                    }
                })
                .unwrap();
        }
    }

    #[tokio::test]
    async fn a_missing_value_is_not_an_explicit_empty_edit() {
        for secret in [false, true] {
            let cluster = cluster();
            let app = app(&cluster);
            let mut kept = keep_file("/config", "original");
            kept["secret"] = json!(secret);
            let created = crate::support::planned_and_applied(&app, "shop", json!([kept])).await;
            let name = created
                .pointer("/objects/0/target/name")
                .unwrap()
                .as_str()
                .unwrap();
            let kind = if secret { "Secret" } else { "ConfigMap" };
            let mut edit = json!({"op":"data","kind":kind,"name":name,
                "resourceVersion":file_version(&app,secret).await,
                "changes":[{"op":"set","key":"file"}]});
            let (status, problem) = post(
                app.clone(),
                "/api/v1/projects/shop/plan",
                &json!({"changes":[edit]}),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(
                problem["detail"],
                "The request body has a wrong value at `changes[0]`: missing field `value`."
            );
            edit["changes"][0]["value"] = json!("");
            crate::support::planned_and_applied(&app, "shop", json!([edit])).await;
            cluster
                .inspect(|s| {
                    if secret {
                        assert_eq!(s.secret_values[&format!("shop/{name}")]["file"], b"");
                    } else {
                        assert_eq!(
                            s.objects["shop"].config_maps[0].data.as_ref().unwrap()["file"],
                            ""
                        );
                    }
                })
                .unwrap();
        }
    }

    #[tokio::test]
    async fn a_secret_file_is_filled_only_at_apply() {
        let cluster = cluster();
        let app = app(&cluster);
        for value in ["private-value", "new-private-value"] {
            let mut change = keep_file("/token", value);
            if value == "new-private-value" {
                change["resourceVersion"] = json!(file_version(&app, true).await);
            }
            let planned = crate::support::planned_and_applied(&app, "shop", json!([change])).await;
            let answer = planned.to_string();
            assert!(!answer.contains(value));
            assert!(!answer.contains(&STANDARD.encode(value)));
            assert!(!answer.contains(&STANDARD.encode("private-value")));
            assert!(
                cluster
                    .inspect(|s| s
                        .secret_values
                        .values()
                        .any(|v| v.get("file").is_some_and(|b| b == value.as_bytes())))
                    .unwrap()
            );
        }
        let mut invalid = keep_file("/token", "");
        invalid["content"] = json!({"base64":"bad-private-value"});
        let (status, error) = post(
            app.clone(),
            "/api/v1/projects/shop/plan",
            &json!({"changes":[invalid]}),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(!error.to_string().contains("private-value"));
        let stop = json!({"op":"stopKeepingFile","workload":{"kind":"Deployment","name":"web"},
            "container":"app","path":"/token"});
        crate::support::planned_and_applied(&app, "shop", json!([stop])).await;
        assert!(cluster.inspect(|s| s.secret_values.is_empty()).unwrap());
    }

    #[tokio::test]
    async fn saving_again_replaces_replicas_and_unmounting_spares_a_shared_file() {
        let cluster = cluster();
        let app = app(&cluster);
        let mut change = keep_file("/config", "original");
        change["secret"] = json!(false);
        let created = crate::support::planned_and_applied(&app, "shop", json!([change])).await;
        let name = created["objects"][0]["target"]["name"].as_str().unwrap();
        let bytes = vec![255; 1024 * 1024];
        change["resourceVersion"] = json!(file_version(&app, false).await);
        change["content"] = json!({"base64":STANDARD.encode(&bytes)});
        crate::support::planned_and_applied(&app, "shop", json!([change])).await;
        let stop = json!({"op":"stopKeepingFile","workload":{"kind":"Deployment","name":"web"},
            "container":"app","path":"/config"});
        let review = plan(&app, &json!({"changes":[stop]})).await;
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let map = objects
                .config_maps
                .iter()
                .find(|m| m.metadata.name.as_deref() == Some(name))
                .unwrap();
            assert_eq!(map.binary_data.as_ref().unwrap()["file"].0, bytes);
            assert!(!map.data.as_ref().is_some_and(|d| d.contains_key("file")));
            let template = &objects.deployments[0].spec.as_ref().unwrap().template;
            assert!(
                template
                    .metadata
                    .as_ref()
                    .unwrap()
                    .annotations
                    .as_ref()
                    .unwrap()
                    .contains_key("kubectl.kubernetes.io/restartedAt")
            );
            let mut other = deployment("worker", &json!({}));
            other
                .spec
                .as_mut()
                .unwrap()
                .template
                .spec
                .as_mut()
                .unwrap()
                .containers[0]
                .env_from =
                Some(serde_json::from_value(json!([{"configMapRef":{"name":name}}])).unwrap());
            objects.deployments.push(other);
        });
        let (status, problem) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&json!([stop]), &review),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        crate::support::planned_and_applied(&app, "shop", json!([stop])).await;
        cluster
            .inspect(|s| {
                let objects = &s.objects["shop"];
                assert!(
                    objects
                        .config_maps
                        .iter()
                        .any(|m| m.metadata.name.as_deref() == Some(name))
                );
                let spec = objects.deployments[0]
                    .spec
                    .as_ref()
                    .unwrap()
                    .template
                    .spec
                    .as_ref()
                    .unwrap();
                assert_eq!(spec.volumes.as_deref().unwrap_or_default(), []);
                assert_eq!(
                    spec.containers[0]
                        .volume_mounts
                        .as_deref()
                        .unwrap_or_default(),
                    []
                );
            })
            .unwrap();
    }

    #[tokio::test]
    async fn a_foreign_config_file_is_left_alone() {
        let cluster = cluster();
        let app = app(&cluster);
        let change = json!({"op":"keepFile","workload":{"kind":"Deployment","name":"web"},
            "container":"app","path":"/app.ini","content":{"text":"new"},"secret":false});
        let body = json!({"changes":[change]});
        let uri = "/api/v1/projects/shop/plan";
        let (status, answer) = post(app.clone(), uri, &body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let name = answer
            .pointer("/objects/0/target/name")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().config_maps.push(
                serde_json::from_value(
                    json!({"metadata":{"name":name,"namespace":"shop"},"data":{"file":"mine"}}),
                )
                .unwrap(),
            );
        });
        let (status, answer) = post(app, uri, &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
        assert!(answer.to_string().contains("file_taken"));
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }

    pub(crate) fn rename(workload: &str, name: &str) -> Value {
        json!({"op": "setServiceDisplayName",
            "workload": {"kind": "Deployment", "name": workload}, "displayName": name})
    }

    #[tokio::test]
    async fn service_display_name_changes_only_the_annotation_and_keeps_the_app_label() {
        let cluster = cluster();
        let mut web = deployment("service-123", &json!({"app.kubernetes.io/name": "cache"}));
        web.metadata.annotations = Some(BTreeMap::from([("other".to_owned(), "kept".to_owned())]));
        cluster.update(|s| s.objects.get_mut("shop").unwrap().deployments = vec![web]);
        let app = app(&cluster);
        let read = "/api/v1/projects/shop";
        let (_, document) = send(&app, "GET", read, None).await;
        let initial = &document["services"][0];
        assert_eq!(initial["appName"], "cache");
        assert!(initial.get("displayName").is_none());

        let changes = json!([rename("service-123", "  Session cache  ")]);
        let planned = crate::support::planned_and_applied(&app, "shop", changes).await;
        let object = &planned["objects"][0];
        assert_eq!(object["target"]["name"], "service-123");
        assert_eq!(object["changes"].as_array().unwrap().len(), 1);
        assert_eq!(
            object["changes"][0]["path"],
            "metadata.annotations.zeabur.com/display-name"
        );
        assert_eq!(object["changes"][0]["after"], "Session cache");

        let (_, document) = send(&app, "GET", read, None).await;
        let (_, projects) = send(&app, "GET", "/api/v1/projects", None).await;
        for view in [
            &document["services"][0],
            &projects["items"][0]["workloads"]["services"][0],
        ] {
            assert_eq!(view["id"], initial["id"]);
            assert_eq!(view["name"], "service-123");
            assert_eq!(view["displayName"], "Session cache");
            assert_eq!(view["appName"], "cache");
        }

        crate::support::planned_and_applied(&app, "shop", json!([rename("service-123", " ")]))
            .await;
        let (_, document) = send(&app, "GET", read, None).await;
        let reset = &document["services"][0];
        assert!(reset.get("displayName").is_none());
        assert_eq!(reset["appName"], "cache");
    }

    #[tokio::test]
    async fn service_display_name_rejects_invalid_names_and_managed_workloads() {
        let cluster = cluster();
        let app = app(&cluster);
        for (change, expected) in [
            (rename("web", &"a".repeat(65)), StatusCode::BAD_REQUEST),
            (rename("web", "two\nlines"), StatusCode::BAD_REQUEST),
            (rename("chart", "Custom title"), StatusCode::CONFLICT),
        ] {
            let (status, problem) = post(
                app.clone(),
                "/api/v1/projects/shop/plan",
                &json!({"changes": [change]}),
            )
            .await;
            assert_eq!(status, expected, "{problem}");
        }
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    fn set_env(workload: &str) -> Value {
        json!({"changes": [{"op": "env", "workload": {"kind": "Deployment", "name": workload},
            "changes": [{"op": "set", "name": "MODE", "value": "maintenance"}]}]})
    }

    async fn plan(app: &Router, request: &Value) -> Value {
        let (status, body) = post(app.clone(), "/api/v1/projects/shop/plan", request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn a_plan_writes_nothing_and_its_apply_writes_exactly_the_plan() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, &set_env("web")).await;
        assert_eq!(
            cluster.inspect(|s| (s.writes.len(), s.dry_runs)),
            Some((0, 1)),
            "a plan only dry-runs its write"
        );
        let object = &planned["objects"][0];
        assert_eq!(object["target"]["name"], "web");
        assert_eq!(
            object["changes"][0]["path"],
            "spec.template.spec.containers[name=app].env[name=MODE].value"
        );
        assert_eq!(object["changes"][0]["before"], "production");
        assert_eq!(object["changes"][0]["after"], "maintenance");

        let (status, applied) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&set_env("web")["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(applied["applied"][0]["resourceVersion"], "42");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert_eq!(writes.len(), 1);
        let WriteBody::JsonPatch(operations) = &writes[0].body else {
            panic!("an env change is a JSON Patch");
        };
        let (uid, reviewed) = operations.split_first().unwrap();
        assert_eq!(json!(uid)["value"], object["write"]["uid"]);
        assert_eq!(json!(reviewed), object["write"]["operations"]);
        assert_eq!(
            reviewed[0],
            zeabur_plan::json::test("/metadata/resourceVersion", json!("41"))
        );
    }

    #[tokio::test]
    async fn a_rebuild_reads_the_build_and_plans_a_run() {
        let cluster = cluster();
        let app = app(&cluster);
        let (status, problem) = post(
            app.clone(),
            "/api/v1/projects/shop/plan",
            &json!({"changes": [{"op": "rebuild", "build": "web"}]}),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "builds",
                "Build",
                true,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                    "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "7"},
                    "spec": {"builderRef": "dockerfile",
                        "source": {"type": "git", "git": {"url": "https://example.com/acme/web", "ref": "main"}}}
                }))
                .unwrap(),
            );
        });
        let planned = plan(
            &app,
            &json!({"changes": [{"op": "rebuild", "build": "web"}]}),
        )
        .await;
        let object = &planned["objects"][0];
        assert_eq!(object["target"]["kind"], "BuildRun");
        assert_eq!(object["after"]["spec"]["buildRef"], "web");
    }

    #[tokio::test]
    async fn pasted_policies_have_the_same_risk_as_objects() {
        let app = app(&cluster());
        for (spec, risk) in [
            (
                json!({"podSelector": {}}),
                json!({"level": "high", "reasons": [{"reason": "isolates"}]}),
            ),
            (
                json!({"podSelector": {}, "ingress": [{}]}),
                json!({"level": "normal", "reasons": []}),
            ),
        ] {
            let policy = json!({"apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                "metadata": {"name": "web"}, "spec": spec});
            for change in [
                json!({"op": "create", "object": policy}),
                json!({"op": "create", "yaml": serde_saphyr::to_string(&policy).unwrap()}),
            ] {
                let planned = plan(&app, &json!({"changes": [change]})).await;
                assert_eq!(planned.get("risk"), Some(&risk), "{change}");
            }
        }
    }

    #[tokio::test]
    async fn a_ready_made_network_policy_is_created_once() {
        let cluster = cluster();
        let app = app(&cluster);
        let policy = json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "zeabur-isolate-web"},
            "spec": {"podSelector": {"matchLabels": {"app": "web"}}, "policyTypes": ["Ingress"]}
        });
        let request = json!({"changes": [{"op": "create", "object": policy}]});
        let planned = plan(&app, &request).await;
        let (status, applied) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&request["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let WriteBody::Create(body) = &writes[0].body else {
            panic!("a creation is a POST");
        };
        assert_eq!(body["metadata"]["namespace"], "shop");

        // Once it exists, the same creation is refused rather than applied over it.
        cluster.update(|s| {
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                    "metadata": {"name": "zeabur-isolate-web", "namespace": "shop"},
                    "spec": {"podSelector": {}}
                }))
                .unwrap(),
            );
        });
        let (status, problem) = post(app, "/api/v1/projects/shop/plan", &request).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    }

    #[tokio::test]
    async fn a_page_server_is_planned_and_applied_from_the_vendored_template() {
        let cluster = cluster();
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "pageServer", "maintenance": "<p>Back soon</p>"}]});
        let planned = plan(&app, &request).await;
        let (status, applied) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&request["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let created: Vec<&Value> = writes
            .iter()
            .map(|w| {
                // The page server is a template, so `zeabur-catalog` creates its objects.
                let WriteBody::CreateAs {
                    field_manager: "zeabur-catalog",
                    object,
                } = &w.body
                else {
                    panic!("not a creation: {:?}", w.body);
                };
                object
            })
            .collect();
        let named = |kind: &str, name: &str| {
            created
                .iter()
                .copied()
                .find(|o| o["kind"] == kind && o["metadata"]["name"] == name)
        };
        assert!(named("Deployment", "error-pages").is_some());
        let service = named("Service", "error-pages").unwrap();
        assert_eq!(
            service["metadata"]["labels"]["zeabur.com/page-server"],
            "true"
        );
        let pages = named("ConfigMap", "error-pages").unwrap();
        assert_eq!(pages["data"]["maintenance.html"], "<p>Back soon</p>");
        assert_eq!(pages["metadata"]["namespace"], "shop");
    }

    /// Sets the generation of the Deployment `name`, and its `resourceVersion` to `version`.
    fn set_meta(cluster: &MemoryCluster, name: &str, generation: i64, version: &str) {
        cluster.update(|s| {
            let deployment = s
                .objects
                .get_mut("shop")
                .and_then(|o| {
                    o.deployments
                        .iter_mut()
                        .find(|d| d.metadata.name.as_deref() == Some(name))
                })
                .unwrap();
            deployment.metadata.generation = Some(generation);
            deployment.metadata.resource_version = Some(version.to_owned());
        });
    }

    #[tokio::test]
    async fn a_status_write_after_the_plan_does_not_make_it_stale() {
        let cluster = cluster();
        set_meta(&cluster, "web", 3, "41");
        let app = app(&cluster);
        let planned = plan(&app, &set_env("web")).await;
        let operations = &planned["objects"][0]["write"]["operations"];
        assert_eq!(
            operations[0],
            json!({"op": "test", "path": "/metadata/generation", "value": 3})
        );
        // The rollout controller writes the status: resourceVersion moves, generation does not.
        set_meta(&cluster, "web", 3, "57");
        let (status, applied) = post(
            app,
            "/api/v1/projects/shop/apply",
            &apply_body(&set_env("web")["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
    }

    #[tokio::test]
    async fn a_spec_change_after_the_plan_makes_it_stale() {
        let cluster = cluster();
        set_meta(&cluster, "web", 3, "41");
        let app = app(&cluster);
        let planned = plan(&app, &set_env("web")).await;
        // Someone else edits the spec: the generation moves.
        set_meta(&cluster, "web", 4, "60");
        let (status, problem) = post(
            app,
            "/api/v1/projects/shop/apply",
            &apply_body(&set_env("web")["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    }

    /// Given a create at an api version the cluster serves but discovery does not prefer, when its
    /// plan is applied unchanged, then the write is sent at that version.
    #[tokio::test]
    async fn a_create_at_another_served_version_applies() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource {
                verbs: ["create", "get", "list", "patch"]
                    .map(str::to_owned)
                    .to_vec(),
                ..ServedResource::readable("example.com", "v1", "widgets", "Widget", true)
            });
        });
        let app = app(&cluster);
        let changes = json!({"changes": [{"op": "create", "object": {
            "apiVersion": "example.com/v1beta1", "kind": "Widget", "metadata": {"name": "old"}}}]});
        let planned = plan(&app, &changes).await;
        let (status, applied) = post(
            app,
            "/api/v1/projects/shop/apply",
            &apply_body(&changes["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert_eq!(writes[0].target.api_version, "example.com/v1beta1");
    }

    /// Given reviewed writes altered to reach outside the project, when they are applied, then
    /// the first one outside is refused by its index and reason, and nothing is sent.
    #[tokio::test]
    async fn a_write_outside_the_project_is_refused_before_anything_is_sent() {
        let cluster = cluster();
        // A cluster-scoped kind of another group that is also called Namespace.
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "example.com",
                "v1",
                "namespaces",
                "Namespace",
                false,
            ));
        });
        let app = app(&cluster);
        let env = set_env("web");
        let planned = plan(&app, &env).await;
        let config = json!({"changes": [{"op": "create", "object": {"apiVersion": "v1",
            "kind": "ConfigMap", "metadata": {"name": "settings"}}}]});
        let created = plan(&app, &config).await;
        let dry_runs = cluster.inspect(|s| s.dry_runs).unwrap();
        let cases = [
            (
                &env,
                &planned,
                "/writes/0/target/plural",
                json!("statefulsets"),
                "the plural is not of that kind",
            ),
            (
                &env,
                &planned,
                "/writes/0/target/apiVersion",
                json!("batch/v1"),
                "the cluster does not serve that group and plural",
            ),
            (
                &env,
                &planned,
                "/writes/0/target",
                json!({"apiVersion": "v1", "kind": "Namespace", "plural": "namespaces", "name": "other"}),
                "it is neither in the project's namespace nor the project's Namespace",
            ),
            (
                &env,
                &planned,
                "/writes/0/target",
                json!({"apiVersion": "v1", "kind": "Node", "plural": "nodes", "name": "node-1"}),
                "it is neither in the project's namespace nor the project's Namespace",
            ),
            (
                &env,
                &planned,
                "/writes/0/target",
                json!({"apiVersion": "v1", "kind": "Node", "plural": "nodes", "name": "shop"}),
                "it is neither in the project's namespace nor the project's Namespace",
            ),
            (
                &env,
                &planned,
                "/writes/0/target",
                json!({"apiVersion": "example.com/v1", "kind": "Namespace",
                       "plural": "namespaces", "name": "shop"}),
                "it is neither in the project's namespace nor the project's Namespace",
            ),
            (
                &config,
                &created,
                "/writes/0/write/body/metadata/name",
                json!("other"),
                "its body names another object",
            ),
            (
                &config,
                &created,
                "/writes/0/write/body/metadata/namespace",
                json!("kube-system"),
                "its body names another namespace",
            ),
            (
                &config,
                &created,
                "/writes/0/write/body/metadata/labels",
                json!(["web"]),
                "its body does not read as an object",
            ),
        ];
        for (request, planned, pointer, value, reason) in cases {
            let mut body = apply_body(&request["changes"], planned);
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            body.pointer_mut(parent).unwrap()[key] = value;
            let (status, problem) = post(app.clone(), "/api/v1/projects/shop/apply", &body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{pointer}: {problem}");
            assert!(
                problem["detail"].as_str().unwrap().contains(reason),
                "{pointer}: {problem}"
            );
        }
        assert_eq!(
            cluster.inspect(|s| (s.writes.len(), s.dry_runs)),
            Some((0, dry_runs))
        );
    }

    /// An object deleted and made again since a review has the same name and another `uid`.
    #[tokio::test]
    async fn a_plan_names_the_object_it_read_by_uid() {
        let cluster = cluster();
        let app = app(&cluster);
        for uid in ["first", "second"] {
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                objects.deployments[0].metadata.uid = Some(uid.to_owned());
            });
            let planned = plan(&app, &set_env("web")).await;
            assert_eq!(planned["objects"][0]["uid"], uid, "{planned}");
        }
    }

    /// Given a write whose answer is lost after the cluster took it, when the plan is applied,
    /// then the problem names that write as unknown rather than written or refused.
    #[tokio::test]
    async fn a_write_whose_answer_is_lost_is_unknown() {
        let cluster = cluster();
        let app =
            app(&zeabur_kube::recording::Recording::new(cluster.clone()).losing_answers_to("web"));
        let planned = plan(&app, &set_env("web")).await;
        let (status, problem) = post(
            app,
            "/api/v1/projects/shop/apply",
            &apply_body(&set_env("web")["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{problem}");
        assert_eq!(problem["unknown"]["name"], "web", "{problem}");
        assert!(problem.get("applied").is_none(), "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(1));
    }

    #[tokio::test]
    async fn an_object_changed_after_the_plan_is_not_overwritten() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, &set_env("web")).await;
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.deployments[0].metadata.resource_version = Some("50".to_owned());
        });
        let (status, problem) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&set_env("web")["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn of_sixty_four_concurrent_applies_of_one_plan_exactly_one_succeeds() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, &set_env("web")).await;
        let body = apply_body(&set_env("web")["changes"], &planned);
        let mode = || {
            cluster
                .inspect(|s| {
                    let web = &s.objects["shop"].deployments[0];
                    let pod = web.spec.as_ref()?.template.spec.as_ref()?;
                    pod.containers
                        .first()?
                        .env
                        .as_ref()?
                        .iter()
                        .find(|var| var.name == "MODE")?
                        .value
                        .clone()
                })
                .flatten()
        };
        assert_eq!(mode().as_deref(), Some("production"));
        let answers =
            crate::common::apply_together(&app, "/api/v1/projects/shop/apply", &body, 64).await;
        crate::common::winner(answers);
        assert_eq!(mode().as_deref(), Some("maintenance"));
    }

    #[tokio::test]
    async fn an_edit_of_a_helm_object_is_refused_but_a_restart_is_planned() {
        let cluster = cluster();
        let app = app(&cluster);
        let (status, problem) =
            post(app.clone(), "/api/v1/projects/shop/plan", &set_env("chart")).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["managedBy"], "Helm", "{problem}");
        assert_eq!(problem["type"], "/problems/managed");
        assert_eq!(problem["title"], "Another tool manages it");
        assert_eq!(problem["kind"], "managed");
        let restart = json!({"changes": [{"op": "restart", "workload": {"kind": "Deployment", "name": "chart"}}]});
        let planned = plan(&app, &restart).await;
        // One write method: a restart is a JSON Patch, its first operation testing the
        // resourceVersion read.
        let write = &planned["objects"][0]["write"];
        assert_eq!(write["type"], "patch");
        let operations = write["operations"].as_array().unwrap();
        assert_eq!(operations[0]["op"], "test");
        assert_eq!(operations[0]["path"], "/metadata/resourceVersion");
        assert!(
            operations.iter().any(|op| op
                .to_string()
                .contains("kubectl.kubernetes.io~1restartedAt")
                || op.to_string().contains("kubectl.kubernetes.io/restartedAt")),
            "{write}"
        );
    }

    #[test]
    fn extra_restarts_do_not_allocate_for_unrelated_workloads() {
        use zeabur_plan::{Change, Input, PlanRequest, plan};
        use zeabur_test_support::allocations::measure;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let extra = |size: usize| {
            let mut snapshot = zeabur_graph::Snapshot {
                namespace: "shop".to_owned(),
                ..zeabur_graph::Snapshot::default()
            };
            for index in 0..size {
                let name = format!("web-{index}");
                snapshot
                    .deployments
                    .push(deployment(&name, &json!({"app": name})));
            }
            let allocated = |end: usize| {
                let changes = (0..end)
                    .map(|index| Change::Restart {
                        workload: zeabur_model::WorkloadRef {
                            kind: zeabur_model::WorkloadKind::Deployment,
                            name: format!("web-{index}"),
                        },
                    })
                    .collect();
                let request = PlanRequest { changes };
                let input = Input::new(&snapshot, "2026-12-25T00:00:00Z");
                let (planned, allocations) =
                    measure(&runtime, async { plan(input, &request).unwrap() });
                assert!(
                    planned
                        .objects
                        .iter()
                        .any(|o| o.target.name == format!("web-{}", end - 1))
                );
                allocations.bytes_total
            };
            allocated(32) - allocated(1)
        };
        let small = extra(32);
        let large = extra(512);
        assert!(
            large < small + small / 10,
            "extra restart bytes: {small} in 32 workloads, {large} in 512"
        );
    }

    /// A restart is low risk while the service keeps serving, and high otherwise, with the workload
    /// named.
    #[tokio::test]
    async fn a_restarts_risk_is_what_its_rollout_says() {
        let cluster = cluster();
        let app = app(&cluster);
        let restart = json!({"changes": [{"op": "restart",
            "workload": {"kind": "Deployment", "name": "web"}}]});
        let rolls = plan(&app, &restart).await;
        assert_eq!(rolls["risk"], json!({"level": "low", "reasons": []}));
        cluster.update(|s| {
            let web = s.objects.get_mut("shop").and_then(|o| {
                o.deployments
                    .iter_mut()
                    .find(|d| d.metadata.name.as_deref() == Some("web"))
            });
            if let Some(spec) = web.and_then(|web| web.spec.as_mut()) {
                spec.replicas = Some(1);
                spec.strategy = serde_json::from_value(json!({"type": "Recreate"})).ok();
            }
        });
        let stops = plan(&app, &restart).await;
        assert_eq!(stops["risk"]["level"], "high", "{stops}");
        assert_eq!(
            stops["risk"]["reasons"],
            json!([{"reason": "interrupts", "workloads": [{"kind": "Deployment", "name": "web"}]}])
        );
    }

    #[tokio::test]
    async fn a_refused_write_writes_nothing_and_keeps_kubernetes_answer() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, &set_env("web")).await;
        cluster.update(|s| {
            s.forbidden_writes.insert("Deployment/web".to_owned());
        });
        let (status, problem) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&set_env("web")["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(problem["kubernetes"]["code"], 403);
        // The refused request, from what Zeabur sent (`failureOf` names the permission from it).
        assert_eq!(
            problem["denied"],
            json!({"verb": "patch", "group": "apps", "resource": "deployments",
                   "name": "web", "namespace": "shop"})
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// Zeabur plans a Job's env edit; kube-apiserver's dry run refuses the immutable pod template
    /// at plan time, and the answer names the field.
    #[tokio::test]
    async fn a_jobs_pod_template_change_is_refused_by_the_dry_run_naming_the_field() {
        let cluster = cluster();
        cluster.update(|s| {
            let job = serde_json::from_value(json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": "migrate", "namespace": "shop", "resourceVersion": "42"},
                "spec": {"template": {"spec": {"restartPolicy": "Never", "containers": [
                    {"name": "app", "image": "example/app:1"}]}}}
            }))
            .unwrap();
            if let Some(objects) = s.objects.get_mut("shop") {
                objects.jobs.push(job);
            }
            s.admission_refusals.insert(
                "Job/migrate".to_owned(),
                zeabur_core::problem::Status {
                    details: Some(Box::new(zeabur_core::problem::StatusDetails {
                        name: "migrate".to_owned(),
                        group: "batch".to_owned(),
                        kind: "Job".to_owned(),
                        causes: vec![zeabur_core::problem::StatusCause {
                            field: "spec.template".to_owned(),
                            reason: "FieldValueInvalid".to_owned(),
                            message: "field is immutable".to_owned(),
                        }],
                        retry_after_seconds: None,
                    })),
                    ..zeabur_core::problem::Status::new(
                        422,
                        "Invalid",
                        "Job.batch \"migrate\" is invalid: spec.template: Invalid value: \
                         field is immutable",
                    )
                },
            );
        });
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "env",
            "workload": {"kind": "Job", "name": "migrate"},
            "changes": [{"op": "set", "name": "MODE", "value": "maintenance"}]}]});
        let (status, problem) = post(app, "/api/v1/projects/shop/plan", &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["kind"], "invalid");
        assert_eq!(problem["fields"][0]["field"], "spec.template");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// Edits of several objects are one plan. When kube-apiserver refuses one of them, the answer
    /// names that edit and its field, so an editor can mark the line, and no object is written.
    #[tokio::test]
    async fn a_refused_edit_among_several_is_named_with_its_field() {
        let cluster = cluster();
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.deployments.push(deployment("worker", &json!({})));
        });
        let edit = |name: &str, field: &str| {
            json!({"op": "edit", "name": name, "specOnly": true,
                "resource": {"group": "apps", "version": "v1", "resource": "deployments",
                             "kind": "Deployment"},
                "yaml": format!("spec:\n  {field}: 3\n")})
        };
        let request = json!({"changes": [edit("web", "replicas"), edit("worker", "replica")]});

        let (status, problem) = post(app(&cluster), "/api/v1/projects/shop/plan", &request).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(
            problem["at"],
            json!({"change": 1, "field": "spec.replica"}),
            "{problem}"
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Shared {
        unknown_key: UnknownKey,
    }

    #[derive(serde::Deserialize)]
    struct UnknownKey {
        yaml: String,
        path: String,
    }

    /// The web interface's `yaml-check.test.ts` finds the same key on the same line.
    #[tokio::test]
    async fn an_unknown_key_of_a_new_object_is_named_by_its_path() {
        let Shared { unknown_key } =
            serde_json::from_str(include_str!("../../../../fixtures/yaml.json")).unwrap();
        let request = json!({"changes": [{"op": "create", "yaml": unknown_key.yaml}]});
        let cluster = cluster();
        let (status, problem) = post(app(&cluster), "/api/v1/projects/shop/plan", &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["at"]["field"], unknown_key.path, "{problem}");
        assert_eq!(problem["fields"][0]["field"], unknown_key.path, "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// Two people edit one ConfigMap. The second one's review keeps the first one's change, or is
    /// refused at the field that both changed.
    #[tokio::test]
    async fn an_edit_of_yaml_says_what_it_shuts_off_or_removes() {
        let cluster = cluster();
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let map = json!({"metadata": {"name": "flags", "namespace": "shop"},
                "data": {"A": "1", "B": "1"}});
            objects
                .config_maps
                .push(serde_json::from_value(map).unwrap());
            let ingress = json!({"metadata": {"name": "web", "namespace": "shop"},
                "spec": {"rules": [{"host": "a.test"}]}});
            objects
                .ingresses
                .push(serde_json::from_value(ingress).unwrap());
        });
        let reasons = async |group: &str, resource: &str, name: &str, object: Value| {
            let change = json!({"op": "edit", "name": name, "yaml": object.to_string(),
                "resource": {"group": group, "version": "v1", "resource": resource}});
            let request = json!({"changes": [change]});
            let (status, planned) =
                post(app(&cluster), "/api/v1/projects/shop/plan", &request).await;
            assert_eq!(status, StatusCode::OK, "{planned}");
            let reasons = planned["risk"]["reasons"].as_array().unwrap().clone();
            reasons
                .iter()
                .map(|r| r["reason"].clone())
                .collect::<Vec<_>>()
        };
        let scaled = |replicas: i32| {
            let mut web = serde_json::to_value(deployment("web", &json!({"app": "web"}))).unwrap();
            web["spec"]["replicas"] = json!(replicas);
            web
        };
        let flags = |data: Value| {
            json!({"apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "flags"},
                "data": data})
        };
        let ingress = |host: &str| {
            json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                "metadata": {"name": "web"}, "spec": {"rules": [{"host": host}]}})
        };

        assert_eq!(
            reasons("apps", "deployments", "web", scaled(4)).await,
            ["yamlEdit"]
        );
        assert_eq!(
            reasons("apps", "deployments", "web", scaled(0)).await,
            ["yamlEdit", "scaleToZero"]
        );
        assert_eq!(
            reasons(
                "",
                "configmaps",
                "flags",
                flags(json!({"A": "2", "B": "1"}))
            )
            .await,
            ["yamlEdit"]
        );
        assert_eq!(
            reasons("", "configmaps", "flags", flags(json!({"A": "1"}))).await,
            ["yamlEdit", "deletesKeys"]
        );
        assert_eq!(
            reasons("networking.k8s.io", "ingresses", "web", ingress("b.test")).await,
            ["yamlEdit", "removesDomain"]
        );
    }

    #[tokio::test]
    async fn an_edit_begun_before_another_change_keeps_that_change() {
        let cluster = cluster();
        cluster.update(|s| {
            let data = BTreeMap::from([
                ("A".to_owned(), "2".to_owned()),
                ("B".to_owned(), "1".to_owned()),
            ]);
            s.objects
                .get_mut("shop")
                .unwrap()
                .config_maps
                .push(ConfigMap {
                    metadata: ObjectMeta {
                        name: Some("flags".to_owned()),
                        namespace: Some("shop".to_owned()),
                        ..ObjectMeta::default()
                    },
                    data: Some(data),
                    ..ConfigMap::default()
                });
        });
        let yaml = |a: &str, b: &str| {
            format!(
                "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: flags\ndata:\n  A: '{a}'\n  B: '{b}'\n"
            )
        };
        let request = |yaml: String, base: String| {
            json!({"changes": [{"op": "edit", "name": "flags", "yaml": yaml, "base": base,
                "resource": {"group": "", "version": "v1", "resource": "configmaps", "kind": "ConfigMap"}}]})
        };
        let plan = "/api/v1/projects/shop/plan";

        let (status, planned) = post(
            app(&cluster),
            plan,
            &request(yaml("1", "5"), yaml("1", "1")),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(
            planned["objects"][0]["after"]["data"],
            json!({"A": "2", "B": "5"}),
            "{planned}"
        );

        let (status, problem) = post(
            app(&cluster),
            plan,
            &request(yaml("3", "1"), yaml("1", "1")),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(
            problem["at"],
            json!({"change": 0, "field": "data.A"}),
            "{problem}"
        );
    }

    /// Basic auth on an `HTTPRoute` is refused by Zeabur's planner, not by the cluster: the
    /// problem says so and carries the planner's code, and nothing reaches the cluster.
    #[tokio::test]
    async fn a_planner_refusal_does_not_say_the_cluster_refused_it() {
        let cluster = cluster();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().http_routes.push(
                serde_json::from_value(json!({
                    "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                    "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "5"},
                    "spec": {"parentRefs": [{"name": "public", "namespace": "gateway"}],
                        "hostnames": ["www.shop.example.test"],
                        "rules": [{"backendRefs": [{"name": "web", "port": 8080}]}]}
                }))
                .unwrap(),
            );
        });
        let request = json!({"changes": [{"op": "basicAuth",
            "route": {"kind": "HTTPRoute", "name": "web"},
            "user": {"username": "ops", "password": "correct horse"}}]});
        let (status, problem) = post(app(&cluster), "/api/v1/projects/shop/plan", &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["kind"], "refused", "{problem}");
        assert_eq!(problem["type"], "/problems/refused", "{problem}");
        assert_eq!(problem["code"], "feature_unsupported", "{problem}");
        assert_eq!(problem["summary"]["key"], "problem.summary.refused");
        for member in ["title", "fix"] {
            let text = problem[member].as_str().unwrap();
            assert!(!text.contains("cluster"), "{member}: {text}");
        }
        assert_eq!(cluster.inspect(|s| s.dry_runs), Some(0));
    }

    /// One key for every router, as on a server that reads it from a file, so a plan made
    /// through one applies through another.
    fn keyed(cluster: &MemoryCluster) -> Router {
        TestApi::new(cluster)
            .with_plan_key(zeabur_api::sealing::PlanKey::from_bytes([7; 32]))
            .router()
    }

    /// When the cluster refuses a write, the plan's answer is `forbidden` with kube-apiserver's
    /// answer and the refused request; nothing is written.
    #[tokio::test]
    async fn a_refused_write_names_the_refused_request() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_writes.insert("Deployment/web".to_owned());
        });
        let app = keyed(&cluster);
        let (status, problem) = post(app, "/api/v1/projects/shop/plan", &set_env("web")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(problem["type"], "/problems/forbidden");
        assert_eq!(problem["kubernetes"]["code"], 403);
        assert_eq!(problem["denied"]["verb"], "patch");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// When admission refuses a write the person's rights allow (a quota's `403`), the answer is
    /// `quota-exceeded` with the quota's limit and use read from its status.
    #[tokio::test]
    async fn a_write_over_a_quota_is_quota_exceeded_with_the_quotas_numbers() {
        let cluster = cluster();
        cluster.update(|s| {
            s.admission_refusals.insert(
                "Deployment/web".to_owned(),
                zeabur_core::problem::Status::new(
                    403,
                    "Forbidden",
                    "deployments.apps \"web\" is forbidden: exceeded quota: compute, requested: \
                     count/deployments.apps=1, used: count/deployments.apps=2, limited: \
                     count/deployments.apps=2",
                ),
            );
            s.resource_quotas.insert(
                "shop".to_owned(),
                vec![
                    serde_json::from_value(json!({
                        "metadata": {"name": "compute", "namespace": "shop"},
                        "spec": {"hard": {"count/deployments.apps": "2", "requests.cpu": "4"}},
                        "status": {"hard": {"count/deployments.apps": "2", "requests.cpu": "4"},
                                   "used": {"count/deployments.apps": "2", "requests.cpu": "3500m"}}
                    }))
                    .unwrap(),
                ],
            );
        });
        let app = keyed(&cluster);
        let (status, problem) = post(app, "/api/v1/projects/shop/plan", &set_env("web")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["kind"], "quota-exceeded");
        assert_eq!(problem["type"], "/problems/quota-exceeded");
        assert_eq!(
            problem["why"],
            json!({"key": "problem.why.quota-exceeded", "params": {
                "quota": "compute", "resource": "count/deployments.apps",
                "hard": "2", "used": "2"}})
        );
        assert_eq!(problem["summary"]["key"], "problem.summary.quota-exceeded");
        assert_eq!(problem["summary"]["params"]["name"], "web");
        assert_eq!(
            problem["evidence"],
            json!([
                {"apiVersion": "v1", "kind": "ResourceQuota", "namespace": "shop", "name": "compute",
                 "fieldPath": "status.hard.count/deployments.apps", "value": "2"},
                {"apiVersion": "v1", "kind": "ResourceQuota", "namespace": "shop", "name": "compute",
                 "fieldPath": "status.used.count/deployments.apps", "value": "2"}
            ])
        );
        // A fix written for the occasion, with its key for other languages.
        assert_eq!(
            problem["fixKey"],
            json!({"key": "problem.quotaExceeded.fix.scale",
                   "params": {"quota": "compute", "object": "web"}})
        );
        assert_eq!(problem["kubernetes"]["code"], 403);
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// When a webhook denies a write with `400` (it gave no status code), the answer is
    /// `policy-denied` quoting the webhook, not a malformed request; with a `403` from a webhook
    /// for a request the rights allow, the same.
    #[tokio::test]
    async fn a_webhooks_denial_is_policy_denied_in_the_webhooks_words() {
        let words = "images must come from registry.example.com";
        for code in [400, 403] {
            let cluster = cluster();
            cluster.update(|s| {
                let reason = if code == 400 {
                    "BadRequest"
                } else {
                    "Forbidden"
                };
                s.admission_refusals.insert(
                    "Deployment/web".to_owned(),
                    zeabur_core::problem::Status::new(
                        code,
                        reason,
                        format!(
                            "admission webhook \"images.example.com\" denied the request: {words}"
                        ),
                    ),
                );
            });
            let app = keyed(&cluster);
            let (status, problem) = post(app, "/api/v1/projects/shop/plan", &set_env("web")).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
            assert_eq!(problem["kind"], "policy-denied");
            assert_eq!(
                problem["why"],
                json!({"key": "problem.why.policy-denied",
                       "params": {"policy": "images.example.com", "message": words}})
            );
            assert_eq!(problem["kubernetes"]["code"], code);
            assert_eq!(problem["fixKey"]["key"], "problem.policyDenied.fix.change");
        }
    }

    fn delete(resource: &Value, name: &str, version: Option<&Value>) -> Value {
        let mut change = json!({"op": "delete", "resource": resource, "name": name});
        if let Some(version) = version {
            change["resourceVersion"] = version.clone();
        }
        json!({"changes": [change]})
    }

    fn deployments() -> Value {
        json!({"group": "apps", "version": "v1", "resource": "deployments"})
    }

    /// Given a ready-made policy just created, when its Undo plans the deletion at the
    /// `resourceVersion` the creation returned, then the plan says which service it no longer
    /// isolates, and the apply sends a `DELETE` whose preconditions are the policy's `uid` and
    /// that version, dry run first; the policy is gone.
    /// Given a policy that isolates web and admits only the project's pods, when a port of web is
    /// opened to the internet, then the plan warns that the policy keeps the port from answering.
    #[tokio::test]
    async fn a_public_port_behind_an_isolating_policy_is_warned_about() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "networking.k8s.io",
                "v1",
                "networkpolicies",
                "NetworkPolicy",
                true,
            ));
        });
        let app = app(&cluster);
        let objects = [
            json!({"apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                "metadata": {"name": "web-isolate"},
                "spec": {"podSelector": {"matchLabels": {"app": "web"}},
                    "ingress": [{"from": [{"podSelector": {}}]}]}}),
            json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": "web"},
                "spec": {"selector": {"app": "web"}, "ports": [{"port": 8080}]}}),
        ];
        for object in objects {
            let planned = plan(
                &app,
                &json!({"changes": [{"op": "create", "object": object}]}),
            )
            .await;
            let (status, applied) = post(
                app.clone(),
                "/api/v1/projects/shop/apply",
                &apply_body(
                    &json!({"changes": [{"op": "create", "object": object}]})["changes"],
                    &planned,
                ),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{applied}");
        }
        let planned = plan(
            &app,
            &json!({"changes": [{"op": "publicPort",
                "workload": {"kind": "Deployment", "name": "web"}, "service": "web", "port": 8080,
                "protocol": "TCP"}]}),
        )
        .await;
        assert_eq!(
            planned["warnings"],
            json!([
                {"type": "publicPort", "workload": {"kind": "Deployment", "name": "web"}, "port": 8080, "protocol": "TCP", "health": "warn"},
                {"type": "publicPortBlocked", "workload": {"kind": "Deployment", "name": "web"},
                    "port": 8080, "protocol": "TCP", "policies": ["web-isolate"]}
            ]),
            "{planned}"
        );
    }

    /// Given a port another service already opens, when the port is opened again, then the
    /// refusal says so in words a client puts in the reader's language, with what to do.
    #[tokio::test]
    async fn a_port_taken_by_another_service_is_refused_in_the_readers_words() {
        let app = app(&cluster());
        let objects = [
            json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": "web"},
                "spec": {"selector": {"app": "web"}, "ports": [{"port": 8080}]}}),
            json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": "other-public-8080",
                    "labels": {"app.kubernetes.io/name": "other", "zeabur.com/service": "other"}},
                "spec": {"type": "LoadBalancer", "selector": {"app": "other"},
                    "ports": [{"port": 8080}]}}),
        ];
        for object in objects {
            let planned = plan(
                &app,
                &json!({"changes": [{"op": "create", "object": object}]}),
            )
            .await;
            let (status, applied) = post(
                app.clone(),
                "/api/v1/projects/shop/apply",
                &apply_body(
                    &json!({"changes": [{"op": "create", "object": object}]})["changes"],
                    &planned,
                ),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{applied}");
        }
        let (status, problem) = post(
            app.clone(),
            "/api/v1/projects/shop/plan",
            &json!({"changes": [{"op": "publicPort",
                "workload": {"kind": "Deployment", "name": "web"}, "service": "web", "port": 8080,
                "protocol": "TCP"}]}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(
            problem["summary"],
            json!({"key": "problem.summary.publicPort.portTaken", "params": {"port": "8080"}})
        );
        assert_eq!(problem["fixKey"]["key"], "problem.publicPort.fix.portTaken");
    }

    #[tokio::test]
    async fn a_created_policy_is_undone_by_deleting_the_version_it_was_created_at() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "networking.k8s.io",
                "v1",
                "networkpolicies",
                "NetworkPolicy",
                true,
            ));
        });
        let app = app(&cluster);
        let policy = json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "zeabur-isolate-web"},
            "spec": {"podSelector": {"matchLabels": {"app": "web"}}, "policyTypes": ["Ingress"]}
        });
        let planned = plan(
            &app,
            &json!({"changes": [{"op": "create", "object": policy}]}),
        )
        .await;
        let (status, applied) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(
                &json!({"changes": [{"op": "create", "object": policy}]})["changes"],
                &planned,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let version = applied["applied"][0]["resourceVersion"].clone();

        let policies =
            json!({"group": "networking.k8s.io", "version": "v1", "resource": "networkpolicies"});
        let undo = delete(&policies, "zeabur-isolate-web", Some(&version));
        let planned = plan(&app, &undo).await;
        let object = &planned["objects"][0];
        assert_eq!(object["write"]["type"], "delete", "{planned}");
        assert_eq!(object["write"]["resourceVersion"], version);
        assert!(object.get("after").is_none(), "{object}");
        assert_eq!(
            planned["warnings"],
            json!([{"type": "networkPolicyRemoved", "policy": "zeabur-isolate-web",
                "ingressOpened": [{"kind": "Deployment", "name": "web"}],
                "egressOpened": [], "connectionsOpened": []}])
        );
        let (status, applied) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&undo["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let WriteBody::Delete(preconditions) = &writes[1].body else {
            panic!("an undo of a creation is a deletion: {writes:?}");
        };
        assert_eq!(
            preconditions.resource_version.as_deref(),
            version.as_str(),
            "{preconditions:?}"
        );
        assert!(preconditions.uid.is_some(), "{preconditions:?}");
        assert_eq!(cluster.inspect(|s| s.dynamic.len()), Some(0));

        // Undone again: the policy is gone.
        let (status, problem) = post(app, "/api/v1/projects/shop/plan", &undo).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
    }

    /// Given a deletion planned against a Deployment, when the Deployment changes before the
    /// apply, then the apply is refused with `409` and nothing is deleted; a deletion that names
    /// a version the object has moved past is refused when planned.
    #[tokio::test]
    async fn a_deletion_of_an_object_changed_after_the_plan_is_a_conflict() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, &delete(&deployments(), "web", None)).await;
        assert_eq!(planned["objects"][0]["write"]["resourceVersion"], "41");
        set_meta(&cluster, "web", 1, "50");
        let (status, problem) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&delete(&deployments(), "web", None)["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));

        let (status, problem) = post(
            app,
            "/api/v1/projects/shop/plan",
            &delete(&deployments(), "web", Some(&json!("41"))),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    }

    #[tokio::test]
    async fn a_refused_deletion_names_the_delete_that_was_refused() {
        let cluster = cluster();
        let app = app(&cluster);
        let planned = plan(&app, &delete(&deployments(), "web", None)).await;
        cluster.update(|s| {
            s.forbidden_writes.insert("Deployment/web".to_owned());
        });
        let (status, problem) = post(
            app.clone(),
            "/api/v1/projects/shop/apply",
            &apply_body(&delete(&deployments(), "web", None)["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            problem["denied"],
            json!({"verb": "delete", "group": "apps", "resource": "deployments",
                   "name": "web", "namespace": "shop"})
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    pub(crate) fn with_mongodb(cluster: &MemoryCluster, finalizers: &Value) {
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "psmdb.percona.com",
                "v1",
                "perconaservermongodbs",
                "PerconaServerMongoDB",
                true,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
                    "metadata": {"name": "mongo", "namespace": "shop", "uid": "u-mongo",
                        "resourceVersion": "9", "finalizers": finalizers},
                    "spec": {"replsets": [{"name": "rs0", "size": 2}],
                        "sharding": {"enabled": false}}
                }))
                .unwrap(),
            );
            let objects = s.objects.get_mut("shop").unwrap();
            objects.stateful_sets.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "mongo-rs0", "namespace": "shop", "uid": "u-mongo-rs0",
                        "ownerReferences": [{"apiVersion": "psmdb.percona.com/v1",
                            "kind": "PerconaServerMongoDB", "name": "mongo", "uid": "u-mongo",
                            "controller": true}]},
                    "spec": {"replicas": 2, "serviceName": "mongo-rs0",
                        "selector": {"matchLabels": {"app": "mongo-rs0"}},
                        "template": {"metadata": {"labels": {"app": "mongo-rs0"}},
                            "spec": {"containers": [{"name": "mongod", "image": "mongod:8"}]}},
                        "volumeClaimTemplates": [{"metadata": {"name": "mongod-data"},
                            "spec": {"accessModes": ["ReadWriteOnce"],
                                "resources": {"requests": {"storage": "1Gi"}}}}]}
                }))
                .unwrap(),
            );
            for (i, name) in [
                "mongod-data-mongo-rs0-0",
                "mongod-data-mongo-rs0-1",
                "mongod-data-mongo-rs0-00",
                "mongod-data-mongo-rs0-extra-0",
                "mongod-data-mongo2-rs0-0",
                "data",
            ]
            .into_iter()
            .enumerate()
            {
                // As the StatefulSet controller labels the claims it makes.
                let labels = matches!(i, 0 | 1).then(|| {
                    json!({"app.kubernetes.io/name": "percona-server-mongodb",
                        "app.kubernetes.io/part-of": "percona-server-mongodb",
                        "app.kubernetes.io/managed-by": "percona-server-mongodb-operator",
                        "app.kubernetes.io/instance": "mongo"})
                });
                objects.persistent_volume_claims.push(
                    serde_json::from_value(json!({
                        "apiVersion": "v1", "kind": "PersistentVolumeClaim",
                        "metadata": {"name": name, "namespace": "shop", "labels": labels,
                            "uid": format!("u-{name}"), "resourceVersion": format!("{}", 20 + i)},
                        "spec": {"accessModes": ["ReadWriteOnce"],
                            "resources": {"requests": {"storage": "1Gi"}}}
                    }))
                    .unwrap(),
                );
            }
        });
    }

    fn mongodbs() -> Value {
        json!({"group": "psmdb.percona.com", "version": "v1", "resource": "perconaservermongodbs"})
    }

    fn claims_left(cluster: &MemoryCluster) -> Vec<String> {
        cluster
            .inspect(|s| {
                s.objects["shop"]
                    .persistent_volume_claims
                    .iter()
                    .filter_map(|c| c.metadata.name.clone())
                    .collect()
            })
            .unwrap()
    }

    /// Given a MongoDB made before Zeabur set Percona's `percona.com/delete-psmdb-pvc`
    /// finalizer, when it is deleted, then the plan deletes its data claims after it, and the
    /// apply leaves no `mongod-data-mongo-*` claim and every other claim as it was.
    #[tokio::test]
    async fn a_mongodb_without_the_claims_finalizer_is_deleted_with_its_data_claims() {
        let cluster = cluster();
        with_mongodb(&cluster, &json!([]));
        let app = app(&cluster);
        let planned = plan(&app, &delete(&mongodbs(), "mongo", None)).await;
        let deleted: Vec<(&str, &str)> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                assert_eq!(o["write"]["type"], "delete", "{o}");
                (
                    o["target"]["kind"].as_str().unwrap(),
                    o["target"]["name"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            deleted,
            [
                ("PerconaServerMongoDB", "mongo"),
                ("PersistentVolumeClaim", "mongod-data-mongo-rs0-0"),
                ("PersistentVolumeClaim", "mongod-data-mongo-rs0-1"),
            ]
        );
        let lost: Vec<&Value> = planned["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w["type"] == "claimDataMayBeLost")
            .map(|w| &w["claim"])
            .collect();
        assert_eq!(
            lost,
            [
                &json!("mongod-data-mongo-rs0-0"),
                &json!("mongod-data-mongo-rs0-1")
            ]
        );

        assert!(
            !planned["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|warning| warning["object"]["name"] == "mongod-data-mongo-rs0-00")
        );

        let (status, applied) = post(
            app,
            "/api/v1/projects/shop/apply",
            &apply_body(&delete(&mongodbs(), "mongo", None)["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(
            claims_left(&cluster),
            [
                "mongod-data-mongo-rs0-00",
                "mongod-data-mongo-rs0-extra-0",
                "mongod-data-mongo2-rs0-0",
                "data"
            ]
        );
    }

    /// A claim of a third member, from before the MongoDB had two, stays and is offered.
    #[tokio::test]
    async fn a_claim_no_member_of_the_mongodb_uses_goes_only_when_chosen() {
        for selected in [false, true] {
            let cluster = cluster();
            with_mongodb(&cluster, &json!([]));
            cluster.update(|s| {
                let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
                let mut older = claims[0].clone();
                older.metadata.name = Some("mongod-data-mongo-rs0-2".to_owned());
                older.metadata.uid = Some("u-older".to_owned());
                claims.push(older);
            });
            let mut request = delete(&mongodbs(), "mongo", None);
            let older = json!({"kind": "PersistentVolumeClaim", "name": "mongod-data-mongo-rs0-2"});
            request["changes"][0]["owned"] = json!(true);
            if selected {
                request["changes"][0]["with"] = json!([older]);
            }
            let planned = crate::support::planned_and_applied(
                &app(&cluster),
                "shop",
                request["changes"].take(),
            )
            .await;
            let stays = json!({"type": "stays", "object": older, "reason": "notSelected"});
            assert_eq!(
                planned["warnings"].as_array().unwrap().contains(&stays),
                !selected,
                "{planned}"
            );
            assert!(
                cluster
                    .inspect(|s| s
                        .dynamic
                        .iter()
                        .all(|o| o.metadata.name.as_deref() != Some("mongo")))
                    .unwrap()
            );
            let mut kept = vec![
                "mongod-data-mongo-rs0-00",
                "mongod-data-mongo-rs0-extra-0",
                "mongod-data-mongo2-rs0-0",
                "data",
            ];
            if !selected {
                kept.push("mongod-data-mongo-rs0-2");
            }
            assert_eq!(claims_left(&cluster), kept);
        }
    }

    /// Given a MongoDB with the finalizer, when it is deleted, then the plan deletes only the
    /// MongoDB and says its data claims go with it: the operator deletes them.
    #[tokio::test]
    async fn a_mongodb_with_the_claims_finalizer_takes_its_data_claims_with_it() {
        let cluster = cluster();
        with_mongodb(&cluster, &json!(["percona.com/delete-psmdb-pvc"]));
        let app = app(&cluster);
        let planned = plan(&app, &delete(&mongodbs(), "mongo", None)).await;
        assert_eq!(planned["objects"].as_array().unwrap().len(), 1, "{planned}");
        assert_eq!(
            planned["warnings"],
            json!([{"type": "deletesDependents",
                "target": {"kind": "PerconaServerMongoDB", "name": "mongo"},
                "dependents": [
                    {"kind": "StatefulSet", "name": "mongo-rs0"},
                    {"kind": "PersistentVolumeClaim", "name": "mongod-data-mongo-rs0-0"},
                    {"kind": "PersistentVolumeClaim", "name": "mongod-data-mongo-rs0-1"}]}])
        );
    }

    #[tokio::test]
    async fn a_deletion_of_a_helm_object_is_refused_naming_helm() {
        let cluster = cluster();
        let app = app(&cluster);
        let (status, problem) = post(
            app,
            "/api/v1/projects/shop/plan",
            &delete(&deployments(), "chart", None),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["managedBy"], "Helm", "{problem}");
        assert_eq!(problem["kind"], "managed");
    }

    fn clusters() -> Value {
        json!({"group": "postgresql.cnpg.io", "version": "v1", "resource": "clusters"})
    }

    /// A CloudNativePG `Cluster` pg, with a backup schedule Zeabur made for it; MariaDB's
    /// `Backup`s are served but the person may not list them.
    pub(crate) fn with_postgres(cluster: &MemoryCluster) {
        cluster.update(|s| {
            for (group, version, resource, kind) in [
                ("postgresql.cnpg.io", "v1", "clusters", "Cluster"),
                (
                    "postgresql.cnpg.io",
                    "v1",
                    "scheduledbackups",
                    "ScheduledBackup",
                ),
                ("k8s.mariadb.com", "v1alpha1", "backups", "Backup"),
            ] {
                s.served.push(ServedResource::readable(
                    group, version, resource, kind, true,
                ));
            }
            s.forbidden_in_namespaces
                .insert("backups.k8s.mariadb.com".to_owned());
            for object in [
                json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                    "metadata": {"name": "pg", "namespace": "shop", "uid": "u-pg",
                        "resourceVersion": "9"},
                    "spec": {"instances": 2}}),
                json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
                    "metadata": {"name": "pg-daily", "namespace": "shop", "uid": "u-daily",
                        "resourceVersion": "10", "labels": {"zeabur.com/database": "pg"}},
                    "spec": {"schedule": "0 0 3 * * *", "cluster": {"name": "pg"}}}),
            ] {
                s.dynamic.push(serde_json::from_value(object).unwrap());
            }
        });
    }

    #[tokio::test]
    async fn a_config_map_cant_take_a_databases_schedule() {
        let cluster = cluster();
        with_postgres(&cluster);
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().config_maps.push(
                serde_json::from_value(json!({"metadata": {"name": "pg", "namespace": "shop",
                    "uid": "map", "resourceVersion": "2"}}))
                .unwrap(),
            );
        });
        let request = json!({"changes": [{"op": "delete", "name": "pg", "owned": true,
            "resource": {"group": "", "version": "v1", "resource": "configmaps"}}]});
        let (status, problem) = post(app(&cluster), "/api/v1/projects/shop/plan", &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(
            problem["summary"]["key"],
            "problem.summary.ownedUnsupported"
        );
        assert_eq!(problem["at"]["change"], 0);
    }

    /// Given a PostgreSQL database with a backup schedule Zeabur made for it, when it is deleted
    /// with what it made, then the plan deletes the schedule too, and names the resource it could
    /// not list with the label that finds what it holds.
    #[tokio::test]
    async fn deleting_a_database_takes_what_zeabur_made_for_it() {
        let cluster = cluster();
        with_postgres(&cluster);
        let app = app(&cluster);
        let mut request = delete(&clusters(), "pg", None);
        request["changes"][0]["owned"] = json!(true);
        let planned =
            crate::support::planned_and_applied(&app, "shop", request["changes"].take()).await;
        assert!(
            cluster
                .inspect(|s| s
                    .dynamic
                    .iter()
                    .all(|o| !matches!(o.metadata.name.as_deref(), Some("pg" | "pg-daily"))))
                .unwrap()
        );
        let deleted: Vec<&Value> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| &o["target"]["name"])
            .collect();
        assert_eq!(deleted, [&json!("pg"), &json!("pg-daily")], "{planned}");
        let warnings = planned["warnings"].as_array().unwrap();
        assert!(
            warnings.contains(&json!({"type": "madeUnlisted",
                "label": "zeabur.com/database=pg",
                "resources": ["backups.k8s.mariadb.com"]})),
            "{planned}"
        );
    }

    /// Given an object store with the service account and the administrator key Zeabur made for it,
    /// and a database of the same name with a Secret of its own, when the store is deleted with
    /// what it made, then the database's Secret stays.
    #[tokio::test]
    async fn deleting_a_store_takes_its_account_and_key_and_not_those_of_a_database() {
        let cluster = cluster();
        cluster.update(|s| {
            for (group, version, resource, kind) in [
                ("seaweed.seaweedfs.com", "v1", "seaweeds", "Seaweed"),
                ("", "v1", "secrets", "Secret"),
                ("", "v1", "serviceaccounts", "ServiceAccount"),
            ] {
                s.served.push(ServedResource::readable(
                    group, version, resource, kind, true,
                ));
            }
            let store = json!({"zeabur.com/object-storage": "files"});
            let database = json!({"zeabur.com/database": "files"});
            for (api, kind, name, labels) in [
                ("seaweed.seaweedfs.com/v1", "Seaweed", "files", &store),
                ("v1", "ServiceAccount", "files-seaweedfs", &store),
                ("v1", "Secret", "files-secrets", &store),
                ("v1", "Secret", "files-app", &database),
            ] {
                let object = json!({"apiVersion": api, "kind": kind, "metadata": {"name": name,
                    "namespace": "shop", "uid": format!("u-{name}"), "resourceVersion": "9",
                    "labels": labels}});
                s.dynamic.push(serde_json::from_value(object).unwrap());
            }
        });
        let stores = json!({"group": "seaweed.seaweedfs.com", "version": "v1",
            "resource": "seaweeds"});
        let mut request = delete(&stores, "files", None);
        request["changes"][0]["owned"] = json!(true);
        let planned = plan(&app(&cluster), &request).await;
        let mut deleted: Vec<&str> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["target"]["name"].as_str().unwrap())
            .collect();
        deleted.sort_unstable();
        assert_eq!(
            deleted,
            ["files", "files-seaweedfs", "files-secrets"],
            "{planned}"
        );

        // Another store starts its gateway with the same key.
        cluster.update(|s| {
            let other = json!({"apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Seaweed",
                "metadata": {"name": "photos", "namespace": "shop", "uid": "u-photos",
                             "resourceVersion": "9"},
                "spec": {"s3": {"env": [{"name": "AWS_ACCESS_KEY_ID", "valueFrom": {
                    "secretKeyRef": {"name": "files-secrets", "key": "accessKey"}}}]}}});
            s.dynamic.push(serde_json::from_value(other).unwrap());
        });
        let planned =
            crate::support::planned_and_applied(&app(&cluster), "shop", request["changes"].take())
                .await;
        let left = cluster
            .inspect(|s| {
                s.dynamic
                    .iter()
                    .filter_map(|o| o.metadata.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(left, ["files-secrets", "files-app", "photos"]);
        assert!(
            planned["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!({"type": "stays",
                "object": {"kind": "Secret", "name": "files-secrets"},
                "reason": "usedByDatabase", "database": "photos"})),
            "{planned}"
        );
        assert!(
            planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|o| o["target"]["name"] != "files-secrets"),
            "{planned}"
        );
    }

    /// Given a PostgreSQL database, when it is restarted, then the plan sets the restart
    /// annotation on its `Cluster`; a MariaDB, whose operator does not restart on it, is refused.
    #[tokio::test]
    async fn a_database_restarts_only_where_its_operator_restarts_on_the_annotation() {
        let cluster = cluster();
        with_postgres(&cluster);
        let app = app(&cluster);
        let restart = |resource: Value, name: &str| json!({"changes": [{"op": "restartRoot", "resource": resource, "name": name}]});
        let planned = plan(&app, &restart(clusters(), "pg")).await;
        let object = &planned["objects"][0];
        assert_eq!(object["target"]["kind"], "Cluster", "{planned}");
        assert_eq!(
            object["changes"][0]["path"],
            "metadata.annotations.kubectl.kubernetes.io/restartedAt"
        );
        let mariadbs = json!({"group": "k8s.mariadb.com", "version": "v1alpha1",
            "resource": "mariadbs"});
        let (status, problem) = post(
            app,
            "/api/v1/projects/shop/plan",
            &restart(mariadbs, "maria"),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    }

    /// Given a PostgreSQL database, when it is named, then only the display-name annotation of its
    /// `Cluster` changes and the list shows the name; one Argo CD manages is refused, and so is an
    /// object that is neither a database nor an object store.
    #[tokio::test]
    async fn a_database_is_named_on_its_own_object() {
        let cluster = cluster();
        with_postgres(&cluster);
        let app = app(&cluster);
        let rename = |resource: Value, name: &str, to: &str| json!([{"op": "setRootDisplayName", "resource": resource, "name": name, "displayName": to}]);
        let named = async || {
            let (_, list) = send(&app, "GET", "/api/v1/projects/shop/databases", None).await;
            let pg = list["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["name"] == "pg")
                .cloned();
            pg.unwrap()["displayName"].clone()
        };
        let planned =
            crate::support::planned_and_applied(&app, "shop", rename(clusters(), "pg", " Orders "))
                .await;
        let changes = &planned["objects"][0]["changes"];
        assert_eq!(changes.as_array().unwrap().len(), 1, "{planned}");
        assert_eq!(
            changes[0]["path"],
            "metadata.annotations.zeabur.com/display-name"
        );
        assert_eq!(named().await, "Orders");
        crate::support::planned_and_applied(&app, "shop", rename(clusters(), "pg", "")).await;
        assert_eq!(named().await, Value::Null);

        let refused = async |resource: Value, name: &str| {
            let body = json!({"changes": rename(resource, name, "Orders")});
            post(app.clone(), "/api/v1/projects/shop/plan", &body)
                .await
                .0
        };
        assert_eq!(
            refused(deployments(), "web").await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        cluster.update(|s| {
            for object in &mut s.dynamic {
                object.metadata.labels = Some(BTreeMap::from([(
                    "argocd.argoproj.io/instance".to_owned(),
                    "shop".to_owned(),
                )]));
            }
        });
        assert_eq!(refused(clusters(), "pg").await, StatusCode::CONFLICT);
    }

    /// web and worker, each with a uid; web alone reads the ConfigMap flags.
    pub(crate) fn with_flags(cluster: &MemoryCluster) {
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let mut worker = deployment("worker", &json!({"app": "worker"}));
            worker.metadata.uid = Some("u-worker".to_owned());
            objects.deployments.push(worker);
            let web = objects
                .deployments
                .iter_mut()
                .find(|d| d.metadata.name.as_deref() == Some("web"))
                .unwrap();
            web.metadata.uid = Some("u-web".to_owned());
            reads_flags(web);
            objects.config_maps.push(
                serde_json::from_value(json!({"apiVersion": "v1", "kind": "ConfigMap",
                    "metadata": {"name": "flags", "namespace": "shop", "uid": "u-flags",
                        "resourceVersion": "7"},
                    "data": {"beta": "on"}}))
                .unwrap(),
            );
        });
    }

    fn reads_flags(deployment: &mut Deployment) {
        let spec = deployment
            .spec
            .as_mut()
            .and_then(|s| s.template.spec.as_mut())
            .unwrap();
        spec.containers[0].env_from = Some(vec![
            serde_json::from_value(json!({"configMapRef": {"name": "flags"}})).unwrap(),
        ]);
    }

    fn edit_worker(cluster: &MemoryCluster, edit: impl FnOnce(&mut Deployment)) {
        cluster.update(|s| {
            let worker = s
                .objects
                .get_mut("shop")
                .and_then(|o| {
                    o.deployments
                        .iter_mut()
                        .find(|d| d.metadata.name.as_deref() == Some("worker"))
                })
                .unwrap();
            edit(worker);
            worker.metadata.resource_version = Some("60".to_owned());
        });
    }

    /// The deletion of web with flags, the only ConfigMap it reads.
    pub(crate) fn delete_web_with_flags() -> Value {
        json!({"changes": [{"op": "delete", "resource": deployments(), "name": "web",
            "owned": true, "with": [{"kind": "ConfigMap", "name": "flags"}]}]})
    }

    fn deleted_names(cluster: &MemoryCluster) -> Vec<String> {
        cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .filter(|w| matches!(w.body, WriteBody::Delete(_)))
                    .map(|w| w.target.name.clone())
                    .collect()
            })
            .unwrap()
    }

    /// Given web deleted with flags, the ConfigMap only it reads, when nothing else changes or
    /// another service changes in a way that does not touch flags before the apply, then the
    /// apply deletes both.
    #[tokio::test]
    async fn a_reviewed_dependent_deletion_applies_while_it_still_holds() {
        for edit_first in [false, true] {
            let cluster = cluster();
            with_flags(&cluster);
            let app = app(&cluster);
            let request = delete_web_with_flags();
            let planned = plan(&app, &request).await;
            if edit_first {
                edit_worker(&cluster, |worker| {
                    worker.spec.as_mut().unwrap().replicas = Some(3);
                });
            }
            let (status, applied) = post(
                app.clone(),
                "/api/v1/projects/shop/apply",
                &apply_body(&request["changes"], &planned),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{applied}");
            assert_eq!(deleted_names(&cluster), ["web", "flags"]);
        }
    }

    /// Given web deleted with flags, the ConfigMap only it reads, when worker starts reading
    /// flags before the apply, then the apply is refused with `409` and deletes nothing: the
    /// reviewed plan would delete a ConfigMap another service now needs.
    #[tokio::test]
    async fn a_dependent_deletion_another_service_started_using_is_refused() {
        let cluster = cluster();
        with_flags(&cluster);
        let app = app(&cluster);
        let request = delete_web_with_flags();
        let planned = plan(&app, &request).await;
        edit_worker(&cluster, reads_flags);
        let (status, problem) = post(
            app,
            "/api/v1/projects/shop/apply",
            &apply_body(&request["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(deleted_names(&cluster), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_build_secret_shared_after_review_is_kept() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "builds",
                "Build",
                true,
            ));
            s.dynamic.push(serde_json::from_value(json!({
                "apiVersion":"builder.zeabur.com/v1alpha1", "kind":"Build",
                "metadata":{"name":"web","namespace":"shop","uid":"u-web","resourceVersion":"4"},
                "spec":{"builderRef":"dockerfile","output":{"image":"example/app"},
                    "source":{"type":"git","git":{"url":"git@github.com:acme/web.git",
                        "credentialsRef":{"name":"web-git"}}}}
            })).unwrap());
            let objects = s.objects.get_mut("shop").unwrap();
            objects.secrets.push(zeabur_kube::SecretSummary {
                secret: serde_json::from_value(json!({
                    "metadata":{"name":"web-git","namespace":"shop","uid":"u-git","resourceVersion":"5"}
                })).unwrap(),
                key_count: 1,
            });
        });
        let app = app(&cluster);
        let changes = json!([{"op":"removeBuild","workload":{"kind":"Deployment","name":"web"}}]);
        let planned = plan(&app, &json!({"changes":changes})).await;
        assert!(planned_names(&planned).contains(&"web-git"), "{planned}");
        cluster.update(|s| {
            let mut other = s.dynamic[0].clone();
            other.metadata.name = Some("worker".into());
            other.metadata.uid = Some("u-worker".into());
            s.dynamic.push(other);
        });
        let (status, problem) = post(
            app,
            "/api/v1/projects/shop/apply",
            &apply_body(&changes, &planned),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(deleted_names(&cluster), Vec::<String>::new());
    }

    /// Given web deleted with flags, when the person may no longer list pods before the apply,
    /// then the apply is refused and deletes nothing: a pod they cannot see may read flags.
    #[tokio::test]
    async fn a_dependent_deletion_is_refused_when_its_users_cannot_be_listed() {
        let cluster = cluster();
        with_flags(&cluster);
        let app = app(&cluster);
        let request = delete_web_with_flags();
        let planned = plan(&app, &request).await;
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("pods".to_owned());
        });
        let (status, problem) = post(
            app,
            "/api/v1/projects/shop/apply",
            &apply_body(&request["changes"], &planned),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(deleted_names(&cluster), Vec::<String>::new());
    }

    /// `request` planned again after an apply of `planned` stopped: `done` names the objects whose
    /// write kube-apiserver confirmed.
    fn resumed(request: &Value, planned: &Value, done: &[&str]) -> Value {
        let resume: Vec<Value> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                json!({"target": o["target"], "uid": o["uid"],
                    "deletes": o["write"]["type"] == "delete",
                    "done": done.iter().any(|name| o["target"]["name"] == *name)})
            })
            .collect();
        json!({"changes": request["changes"], "resume": resume})
    }

    fn planned_names(planned: &Value) -> Vec<&str> {
        planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["target"]["name"].as_str().unwrap())
            .collect()
    }

    fn drop_mongo(cluster: &MemoryCluster) {
        cluster.update(|s| {
            s.dynamic
                .retain(|o| o.metadata.name.as_deref() != Some("mongo"));
        });
    }

    /// Given a database whose deletion got no answer and did not reach the cluster, when what is
    /// left is planned, then the database and its claims are deleted once each.
    #[tokio::test]
    async fn a_deletion_that_did_not_arrive_is_planned_again_as_it_was() {
        let cluster = cluster();
        with_mongodb(&cluster, &json!([]));
        let app = app(&cluster);
        let request = delete(&mongodbs(), "mongo", None);
        let planned = plan(&app, &request).await;
        let again = plan(&app, &resumed(&request, &planned, &[])).await;
        assert_eq!(planned_names(&again), planned_names(&planned));
    }

    /// Given a database that is gone with one of its claims, when what is left is planned and
    /// applied, then only its other claim is deleted: the plan that stopped says which it is.
    #[tokio::test]
    async fn the_claims_of_a_database_that_is_gone_are_still_deleted() {
        let cluster = cluster();
        with_mongodb(&cluster, &json!([]));
        let app = app(&cluster);
        let request = delete(&mongodbs(), "mongo", None);
        let planned = plan(&app, &request).await;
        drop_mongo(&cluster);
        let first = "mongod-data-mongo-rs0-0";
        // The claim stays until its finalizer is done, and is not asked for again.
        let left = resumed(&request, &planned, &["mongo", first]);
        let again = plan(&app, &left).await;
        assert_eq!(planned_names(&again), ["mongod-data-mongo-rs0-1"]);

        let mut body = apply_body(&request["changes"], &again);
        body["resume"] = left["resume"].clone();
        let (status, applied) = post(app, "/api/v1/projects/shop/apply", &body).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(deleted_names(&cluster), ["mongod-data-mongo-rs0-1"]);
    }

    /// Given a claim made again under the same name after the review, when what is left is
    /// planned, then the new claim is left alone.
    #[tokio::test]
    async fn an_object_made_again_is_not_deleted_for_the_one_reviewed() {
        let cluster = cluster();
        with_mongodb(&cluster, &json!([]));
        let app = app(&cluster);
        let request = delete(&mongodbs(), "mongo", None);
        let planned = plan(&app, &request).await;
        drop_mongo(&cluster);
        cluster.update(|s| {
            let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
            claims[0].metadata.uid = Some("u-later".to_owned());
        });
        let again = plan(&app, &resumed(&request, &planned, &["mongo"])).await;
        assert_eq!(planned_names(&again), ["mongod-data-mongo-rs0-1"]);
    }

    /// Given web gone and flags, the ConfigMap it was to be deleted with, still there, when what
    /// is left is planned and applied, then flags is deleted; when worker reads flags by then,
    /// flags stays and the plan names worker.
    #[tokio::test]
    async fn what_a_deleted_service_used_is_deleted_only_while_nothing_else_uses_it() {
        for shared in [false, true] {
            let cluster = cluster();
            with_flags(&cluster);
            let app = app(&cluster);
            let request = delete_web_with_flags();
            let planned = plan(&app, &request).await;
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                objects
                    .deployments
                    .retain(|d| d.metadata.name.as_deref() != Some("web"));
            });
            if shared {
                edit_worker(&cluster, reads_flags);
            }
            let left = resumed(&request, &planned, &["web"]);
            let again = plan(&app, &left).await;
            if shared {
                assert_eq!(planned_names(&again), Vec::<&str>::new());
                assert_eq!(
                    again["warnings"],
                    json!([{"type": "stays", "reason": "shared",
                        "object": {"kind": "ConfigMap", "name": "flags"},
                        "workloads": [{"kind": "Deployment", "name": "worker"}]}])
                );
                continue;
            }
            let mut body = apply_body(&request["changes"], &again);
            body["resume"] = left["resume"].clone();
            let (status, applied) = post(app, "/api/v1/projects/shop/apply", &body).await;
            assert_eq!(status, StatusCode::OK, "{applied}");
            assert_eq!(deleted_names(&cluster), ["flags"]);
        }
    }

    /// Given web gone and its HTTPRoute still there, when what is left is planned, then the route
    /// is deleted, but stays once it also leads to a Service of worker.
    #[tokio::test]
    async fn a_route_that_leads_to_another_service_by_now_is_not_deleted() {
        let route = |services: &[&str]| {
            let backends: Vec<Value> = services
                .iter()
                .map(|name| json!({"name": name, "port": 80}))
                .collect();
            serde_json::from_value(json!({
                "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                "metadata": {"name": "site", "namespace": "shop", "uid": "u-site",
                    "resourceVersion": "5"},
                "spec": {"hostnames": ["shop.example.test"], "rules": [{"backendRefs": backends}]}
            }))
            .unwrap()
        };
        let service = |name: &str| {
            serde_json::from_value(json!({"metadata": {"name": name, "namespace": "shop",
                    "uid": format!("u-{name}-service"), "resourceVersion": "7"},
                "spec": {"selector": {"app": name}, "ports": [{"port": 80}]}}))
            .unwrap()
        };
        for shared in [false, true] {
            let cluster = cluster();
            with_flags(&cluster);
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                objects.services = vec![service("web"), service("worker")];
                objects.http_routes = vec![route(&["web"])];
            });
            let app = app(&cluster);
            let request = json!({"changes": [{"op": "delete", "resource": deployments(),
                "name": "web", "owned": true, "with": [
                    {"kind": "HTTPRoute", "name": "site"}, {"kind": "Service", "name": "web"}]}]});
            let planned = plan(&app, &request).await;
            assert!(planned_names(&planned).contains(&"site"), "{planned}");
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                objects
                    .deployments
                    .retain(|d| d.metadata.name.as_deref() != Some("web"));
                if shared {
                    objects.http_routes = vec![route(&["web", "worker"])];
                }
            });
            // The Service has the name of the Deployment: only the Deployment is done.
            let mut left = resumed(&request, &planned, &["web"]);
            for object in left["resume"].as_array_mut().unwrap() {
                object["done"] = json!(object["target"]["kind"] == "Deployment");
            }
            let again = plan(&app, &left).await;
            assert_eq!(planned_names(&again).contains(&"site"), !shared, "{again}");
        }
    }

    /// Given an apply that changed the image of web and stopped before it scaled worker, when what
    /// is left is planned, then only worker is: web already has the image. A container of worker
    /// that is gone is an error, never a change left out.
    #[tokio::test]
    async fn a_change_is_left_out_only_when_it_is_made() {
        let cluster = cluster();
        with_flags(&cluster);
        let app = app(&cluster);
        let image = |name: &str, container: &str| {
            json!({"op": "image", "workload": {"kind": "Deployment", "name": name},
                "container": container, "image": "ghcr.io/acme/shop:next"})
        };
        let scale = json!({"op": "scale", "workload": {"kind": "Deployment", "name": "worker"},
            "replicas": 3});
        let container = |cluster: &MemoryCluster, name: &str| {
            cluster
                .inspect(|s| {
                    let deployments = &s.objects["shop"].deployments;
                    let found = deployments
                        .iter()
                        .find(|d| d.metadata.name.as_deref() == Some(name))
                        .unwrap();
                    let template = &found.spec.as_ref().unwrap().template;
                    template.spec.as_ref().unwrap().containers[0].name.clone()
                })
                .unwrap()
        };
        let (web, worker) = (container(&cluster, "web"), container(&cluster, "worker"));
        let request = json!({"changes": [image("web", &web), scale, image("worker", &worker)]});
        let planned = plan(&app, &request).await;
        cluster.update(|s| {
            for d in &mut s.objects.get_mut("shop").unwrap().deployments {
                let spec = d.spec.as_mut().unwrap().template.spec.as_mut().unwrap();
                if d.metadata.name.as_deref() == Some("web") {
                    spec.containers[0].image = Some("ghcr.io/acme/shop:next".to_owned());
                }
            }
        });
        let left = resumed(&request, &planned, &["web"]);
        let again = plan(&app, &left).await;
        assert_eq!(planned_names(&again), ["worker"], "{again}");

        cluster.update(|s| {
            for d in &mut s.objects.get_mut("shop").unwrap().deployments {
                let spec = d.spec.as_mut().unwrap().template.spec.as_mut().unwrap();
                if d.metadata.name.as_deref() == Some("worker") {
                    spec.containers[0].name = "renamed".to_owned();
                }
            }
        });
        let (status, problem) = post(app, "/api/v1/projects/shop/plan", &left).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
    }

    #[tokio::test]
    async fn a_shared_route_stays_even_when_resuming_a_deletion() {
        let cluster = cluster();
        let route = |weight| {
            serde_json::from_value(json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
            "metadata": {"name": "site", "namespace": "shop", "uid": "r", "resourceVersion": "5",
                "labels": {"zeabur.com/service": "web"}},
            "spec": {"rules": [{"backendRefs": [{"name": "frontend", "port": 80},
                {"name": "payments", "namespace": "billing", "port": 80, "weight": weight}]}]}
        })).unwrap()
        };
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.deployments[0].metadata.uid = Some("d".to_owned());
            objects.services.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "frontend", "namespace": "shop", "uid": "s",
                        "resourceVersion": "3", "labels": {"zeabur.com/service": "web"}},
                    "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
                }))
                .unwrap(),
            );
            objects.http_routes = vec![route(0)];
        });
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "delete", "resource": deployments(),
            "name": "web", "owned": true}]});
        let original = plan(&app, &request).await;
        assert!(planned_names(&original).contains(&"site"), "{original}");
        let mut keep = request.clone();
        keep["changes"][0]["with"] = json!([{"kind": "HTTPRoute", "name": "site"}]);
        let kept = plan(&app, &keep).await;
        assert_eq!(planned_names(&kept), ["web"]);
        cluster.update(|s| s.objects.get_mut("shop").unwrap().http_routes = vec![route(1)]);
        let shared = plan(&app, &request).await;
        cluster.update(|s| {
            s.objects
                .get_mut("shop")
                .unwrap()
                .deployments
                .retain(|d| d.metadata.name.as_deref() != Some("web"));
        });
        assert!(shared["warnings"].as_array().unwrap().iter().any(|w| {
            w["type"] == "deletesOwned"
                && w["objects"]
                    .as_array()
                    .unwrap()
                    .contains(&json!({"kind": "Service", "name": "frontend"}))
        }));
        let remaining = plan(&app, &resumed(&request, &original, &["web"])).await;
        for review in [shared, remaining] {
            let names = planned_names(&review);
            assert!(
                names.contains(&"frontend") && !names.contains(&"site"),
                "{review}"
            );
            assert!(
                review["warnings"].as_array().unwrap().contains(&json!({
                    "type": "stays", "object": {"kind": "HTTPRoute", "name": "site"},
                    "reason": "routesElsewhere"
                })),
                "{review}"
            );
        }
    }

    /// Given a service and its Ingress gone and their certificate still there, when what is left is
    /// planned, then the certificate stays while another Ingress serves it, though that one leads
    /// to no workload.
    #[tokio::test]
    async fn a_certificate_another_ingress_serves_is_not_deleted_with_what_is_left() {
        let ingress = |name: &str, service: &str| {
            serde_json::from_value(json!({
                "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                    "resourceVersion": "7"},
                "spec": {"tls": [{"hosts": ["shop.example.com"], "secretName": "shop-tls"}],
                    "rules": [{"host": "shop.example.com", "http": {"paths": [{"path": "/",
                        "pathType": "Prefix",
                        "backend": {"service": {"name": service, "port": {"number": 80}}}}]}}]}
            }))
            .unwrap()
        };
        for served in [false, true] {
            let cluster = cluster();
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                let web = objects
                    .deployments
                    .iter_mut()
                    .find(|d| d.metadata.name.as_deref() == Some("web"))
                    .unwrap();
                web.metadata.uid = Some("u-web".to_owned());
                objects.services.push(
                    serde_json::from_value(json!({"metadata": {"name": "web", "namespace": "shop",
                            "uid": "u-web-service", "resourceVersion": "3"},
                        "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}}))
                    .unwrap(),
                );
                objects.ingresses = vec![ingress("site", "web")];
                objects.secrets.push(zeabur_kube::SecretSummary {
                    secret: serde_json::from_value(json!({"type": "kubernetes.io/tls",
                        "metadata": {"name": "shop-tls", "namespace": "shop", "uid": "u-tls", "resourceVersion": "7"}}))
                    .unwrap(),
                    key_count: 2,
                });
            });
            let app = app(&cluster);
            let mut request = json!({"changes": [{"op": "delete", "resource": deployments(),
                "name": "web", "owned": true, "with": [
                    {"kind": "Ingress", "name": "site"}, {"kind": "Secret", "name": "shop-tls"}]}]});
            let kept = plan(&app, &request).await;
            assert_eq!(planned_names(&kept), ["web"]);
            request["changes"][0]["with"]
                .as_array_mut()
                .unwrap()
                .push(json!({"kind": "Service", "name": "web"}));
            let planned = plan(&app, &request).await;
            assert!(planned_names(&planned).contains(&"shop-tls"), "{planned}");
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                objects
                    .deployments
                    .retain(|d| d.metadata.name.as_deref() != Some("web"));
                objects.ingresses.clear();
                objects.services.clear();
                if served {
                    objects.ingresses.push(ingress("elsewhere", "external"));
                }
            });
            let again = plan(&app, &resumed(&request, &planned, &["web", "site"])).await;
            assert_eq!(
                planned_names(&again).contains(&"shop-tls"),
                !served,
                "{again}"
            );
            if served {
                assert_eq!(again["warnings"][0]["reason"], "usedByRoute", "{again}");
                assert_eq!(again["warnings"][0]["owner"]["name"], "elsewhere");
            }
        }
    }

    /// Given web gone with a pod of it still there, when what is left is planned, then flags is
    /// deleted while the pod's ReplicaSet leads to web, and stays when that cannot be read.
    #[tokio::test]
    async fn only_a_pod_known_to_be_of_the_deleted_service_does_not_keep_what_it_used() {
        for read in [true, false] {
            let cluster = cluster();
            with_flags(&cluster);
            let app = app(&cluster);
            let request = delete_web_with_flags();
            let planned = plan(&app, &request).await;
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                objects
                    .deployments
                    .retain(|d| d.metadata.name.as_deref() != Some("web"));
                objects.pods.push(
                    serde_json::from_value(json!({"metadata": {"name": "web-5d8f-a",
                            "namespace": "shop",
                            "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                                "name": "web-5d8f", "uid": "u-web-5d8f", "controller": true}]},
                        "spec": {"containers": [{"name": "app",
                            "envFrom": [{"configMapRef": {"name": "flags"}}]}]}}))
                    .unwrap(),
                );
            });
            if read {
                let set = json!({"metadata": {"name": "web-5d8f", "namespace": "shop",
                    "uid": "u-web-5d8f", "ownerReferences": [{"apiVersion": "apps/v1",
                        "kind": "Deployment", "name": "web", "uid": "u-web",
                        "controller": true}]}});
                cluster.update(|s| {
                    s.replica_sets.insert(
                        "shop".to_owned(),
                        vec![serde_json::from_value(set).unwrap()],
                    );
                });
            }
            let again = plan(&app, &resumed(&request, &planned, &["web"])).await;
            if read {
                assert_eq!(planned_names(&again), ["flags"]);
            } else {
                assert_eq!(planned_names(&again), Vec::<&str>::new());
                assert_eq!(again["warnings"][0]["pods"], json!(["web-5d8f-a"]));
            }
        }
    }

    /// Given a domain renamed while its maintenance page is still to be deleted, when what is left
    /// is planned, then the page is deleted. When the rename itself is not known to be done, the
    /// plan is refused: the new name is taken.
    #[tokio::test]
    async fn what_a_renamed_domain_leaves_behind_is_still_deleted() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "traefik.io",
                "v1alpha1",
                "middlewares",
                "Middleware",
                true,
            ));
            let objects = s.objects.get_mut("shop").unwrap();
            objects.services.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "error-pages", "namespace": "shop",
                        "labels": {"zeabur.com/page-server": "true"}},
                    "spec": {"ports": [{"name": "pages", "port": 8080},
                        {"name": "maintenance", "port": 8081}]}
                }))
                .unwrap(),
            );
            objects.ingresses.clear();
            objects.ingresses.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "site", "namespace": "shop", "uid": "u-site"},
                    "spec": {"ingressClassName": "traefik", "rules": [{"host": "old.example.com",
                        "http": {"paths": [{"path": "/", "pathType": "Prefix",
                            "backend": {"service": {"name": "web", "port": {"number": 80}}}}]}}]}
                }))
                .unwrap(),
            );
        });
        let app = app(&cluster);
        let route = json!({"kind": "Ingress", "name": "site"});
        crate::support::planned_and_applied(
            &app,
            "shop",
            json!([{"op": "maintenance", "route": route, "hostname": "old.example.com",
                "enabled": true}]),
        )
        .await;
        let request = json!({"changes": [{"op": "renameDomain", "route": route,
            "from": "old.example.com", "to": "new.example.com"}]});
        let planned = plan(&app, &request).await;
        let page: Vec<&str> = planned_names(&planned)
            .into_iter()
            .filter(|name| *name != "site")
            .collect();
        assert_eq!(page.len(), 1, "{planned}");
        cluster.update(|s| {
            let ingresses = &mut s.objects.get_mut("shop").unwrap().ingresses;
            let site = ingresses
                .iter_mut()
                .find(|i| i.metadata.name.as_deref() == Some("site"))
                .unwrap();
            let rules = site.spec.as_mut().and_then(|s| s.rules.as_mut()).unwrap();
            rules[0].host = Some("new.example.com".to_owned());
        });
        let again = plan(&app, &resumed(&request, &planned, &["site"])).await;
        assert_eq!(planned_names(&again), page);

        let unknown = resumed(&request, &planned, &[]);
        let (status, problem) = post(app, "/api/v1/projects/shop/plan", &unknown).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("new.example.com")
        );
    }

    /// Given web changed as asked and worker's change not sent, when what is left is planned, then
    /// the plan has only the change that is not done.
    #[tokio::test]
    async fn a_confirmed_change_is_not_planned_again() {
        let cluster = cluster();
        with_flags(&cluster);
        let app = app(&cluster);
        let request = json!({"changes": [
            set_env("web")["changes"][0], set_env("worker")["changes"][0]]});
        let planned = plan(&app, &request).await;
        let again = plan(&app, &resumed(&request, &planned, &["web"])).await;
        assert_eq!(planned_names(&again), ["worker"]);
    }

    fn config_maps(names: &[&str]) -> Value {
        let creations: Vec<Value> = names
            .iter()
            .map(|name| {
                json!({"op": "create", "object": {"apiVersion": "v1", "kind": "ConfigMap",
                    "metadata": {"name": name}, "data": {"a": "b"}}})
            })
            .collect();
        json!({"changes": creations})
    }

    /// Given the first of two creations confirmed, when what is left is planned, then only the
    /// second is created; when the first is gone since, both are.
    #[tokio::test]
    async fn a_confirmed_creation_is_planned_again_only_when_its_object_is_gone() {
        let cluster = cluster();
        let app = app(&cluster);
        let request = config_maps(&["first", "second"]);
        let planned = plan(&app, &request).await;
        let left = resumed(&request, &planned, &["first"]);
        assert_eq!(
            planned_names(&plan(&app, &left).await),
            ["first", "second"],
            "nothing of the name first is there"
        );
        crate::support::planned_and_applied(
            &app,
            "shop",
            config_maps(&["first"])["changes"].clone(),
        )
        .await;
        assert_eq!(planned_names(&plan(&app, &left).await), ["second"]);
    }

    /// Given a creation whose answer was lost and that reached the cluster, when what is left is
    /// planned, then the refusal names the object that is there.
    #[tokio::test]
    async fn a_creation_that_did_arrive_is_named_by_the_refusal_of_the_new_plan() {
        let cluster = cluster();
        let app = app(&cluster);
        let request = config_maps(&["first", "second"]);
        let planned = plan(&app, &request).await;
        crate::support::planned_and_applied(
            &app,
            "shop",
            config_maps(&["first"])["changes"].clone(),
        )
        .await;
        let left = resumed(&request, &planned, &[]);
        let (status, problem) = post(app, "/api/v1/projects/shop/plan", &left).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["kind"], "already-exists");
        assert_eq!(problem["failed"]["object"]["name"], "first");
    }
    /// Given an apply that is at its second write when the browser closes, then the request ends
    /// and the second and the third write are still made.
    #[tokio::test]
    async fn an_apply_goes_on_when_its_request_ends() {
        let cluster = cluster();
        let gate = Arc::new(Semaphore::new(0));
        let recorded = zeabur_kube::recording::Recording::new(cluster.clone())
            .holding_writes_of("second", &gate);
        let app = app(&recorded);
        let changes: Vec<Value> = ["first", "second", "third"]
            .iter()
            .map(|name| {
                json!({"op": "create", "object": {"apiVersion": "v1", "kind": "ConfigMap",
                    "metadata": {"name": name}}})
            })
            .collect();
        let request = json!({"changes": changes});
        let planned = plan(&app, &request).await;
        let body = apply_body(&request["changes"], &planned);
        let request =
            tokio::spawn(async move { post(app, "/api/v1/projects/shop/apply", &body).await });
        let written = async |count| {
            while cluster.inspect(|s| s.writes.len()).unwrap() < count {
                tokio::task::yield_now().await;
            }
        };
        let patience = Duration::from_secs(10);
        tokio::time::timeout(patience, written(1)).await.unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        gate.add_permits(1);
        tokio::time::timeout(patience, written(3))
            .await
            .expect("the writes after the request ended are made");
    }

    /// A `ValidatingAdmissionPolicy` without a `reason` answers `422`, as an invalid object does,
    /// and names the object; a webhook that sets that code names nothing.
    #[tokio::test]
    async fn a_policys_422_to_a_patch_is_a_policys_refusal() {
        let policy = "deployments.apps \"web\" is forbidden: ValidatingAdmissionPolicy \
                      'names.example.com' with binding 'names' denied request: use a plain name";
        let webhook =
            "admission webhook \"names.example.com\" denied the request: use a plain name";
        let answer = |message| zeabur_core::problem::Status::new(422, "Invalid", message);
        let named = zeabur_core::problem::StatusDetails {
            name: "web".to_owned(),
            ..zeabur_core::problem::StatusDetails::default()
        };
        for refusal in [answer(policy).with_details(named), answer(webhook)] {
            let cluster = cluster();
            let app = app(&cluster);
            let request = json!({"changes": [rename("web", "Shop")]});
            let planned = plan(&app, &request).await;
            cluster.update(|s| {
                s.admission_refusals
                    .insert("Deployment/web".to_owned(), refusal);
            });
            let body = apply_body(&request["changes"], &planned);
            let (_, problem) = post(app, "/api/v1/projects/shop/apply", &body).await;
            assert_eq!(problem["kind"], "policy-denied", "{problem}");
            assert_eq!(
                problem["why"],
                json!({"key": "problem.why.policy-denied",
                    "params": {"message": "use a plain name", "policy": "names.example.com"}})
            );
        }
    }
}
