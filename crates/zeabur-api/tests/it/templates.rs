//! Templates of Zeabur Catalog against an in-memory cluster: the list says which components a
//! template needs and whether the cluster serves them, and a
//! `template` change is planned as the objects of the template in the project.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::settings::{DomainSettings, Settings};
    use zeabur_kube::k8s_openapi::api::batch::v1::{JobCondition, JobStatus};
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource, WriteBody};

    use crate::common::send;
    use crate::support::{FixtureCatalog, TestApi, fixture_templates};

    fn cluster() -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
            },
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn serve_cloudnative_pg(cluster: &MemoryCluster) {
        cluster.update(|s| {
            s.served.push(ServedResource {
                verbs: ["create", "get", "list"].map(str::to_owned).to_vec(),
                ..ServedResource::readable("postgresql.cnpg.io", "v1", "clusters", "Cluster", true)
            });
        });
    }

    fn settings() -> Settings {
        Settings {
            domains: DomainSettings {
                suffixes: Vec::new(),
                cluster_issuer: Some("letsencrypt".to_owned()),
            },
            ..Settings::default()
        }
    }

    fn revision(template: &str) -> String {
        fixture_templates().template(template).unwrap().revision
    }

    /// What the browser sends for Miniflux: the Secret of its generated input, then the template.
    fn miniflux() -> Value {
        let password = "a".repeat(43);
        json!({"changes": [
            {"op": "create", "object": {"apiVersion": "v1", "kind": "Secret",
                "metadata": {"name": "miniflux-secrets"}, "type": "Opaque",
                "stringData": {"admin-password": password}}},
            {"op": "template", "template": "miniflux", "revision": revision("miniflux"),
                "domain": "rss.example.com"},
        ]})
    }

    fn requirement<'a>(list: &'a Value, template: &str, component: &str) -> &'a Value {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == template)
            .and_then(|t| {
                t["requires"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["component"] == component)
            })
            .unwrap()
    }

    #[tokio::test]
    async fn a_template_from_a_stale_form_or_without_its_generated_secret_is_refused() {
        let mut stale = miniflux();
        stale["changes"][1]["revision"] = json!("old");
        let mut renamed = miniflux();
        renamed["changes"][0]["object"]["metadata"]["name"] = json!("old-secrets");
        let cases = [
            ("stale", stale, StatusCode::CONFLICT),
            ("renamed", renamed, StatusCode::UNPROCESSABLE_ENTITY),
        ];
        for (name, request, want) in cases {
            let cluster = cluster();
            serve_cloudnative_pg(&cluster);
            let app = TestApi::new(&cluster).with_settings(settings()).router();
            let (status, body) =
                send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
            assert_eq!(status, want, "{name}: {body}");
            assert_eq!(body["at"]["change"], 1, "{name}: {body}");
            assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap(), "{name}");
        }
    }

    #[tokio::test]
    async fn a_template_is_planned_and_applied_as_its_objects_in_the_project() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&miniflux()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert!(!planned.to_string().contains(&"a".repeat(43)), "{planned}");
        // The database and the domain start too.
        let preview = &planned["preview"];
        assert_eq!(preview["databases"][0]["name"], "miniflux-db", "{preview}");
        assert_eq!(preview["domains"], json!(["rss.example.com"]), "{preview}");
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&json!({"token": planned["token"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let created: Vec<Value> = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .filter_map(|w| {
                        if let WriteBody::Create(body) = &w.body {
                            Some(body.clone())
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap();
        let named = |kind: &str, name: &str| {
            created
                .iter()
                .find(|o| o["kind"] == kind && o["metadata"]["name"] == name)
                .unwrap_or_else(|| panic!("no {kind} {name} in {created:?}"))
        };
        for (kind, name) in [
            ("Secret", "miniflux-secrets"),
            ("Deployment", "miniflux"),
            ("Service", "miniflux"),
            ("Ingress", "miniflux"),
            ("Cluster", "miniflux-db"),
        ] {
            assert_eq!(
                named(kind, name)["metadata"]["namespace"],
                "shop",
                "{kind} {name}"
            );
        }
        for object in created.iter().filter(|o| o["kind"] != "Secret") {
            assert_eq!(
                object["metadata"]["labels"]["app.kubernetes.io/instance"], "miniflux",
                "{object}"
            );
        }
        let ingress = named("Ingress", "miniflux");
        assert_eq!(ingress["spec"]["rules"][0]["host"], "rss.example.com");
        assert_eq!(
            ingress["metadata"]["annotations"]["cert-manager.io/cluster-issuer"],
            "letsencrypt"
        );
    }

    #[tokio::test]
    async fn deploying_a_template_again_names_every_object_that_exists() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (_, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&miniflux()),
        )
        .await;
        let (status, _) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&json!({"token": planned["token"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&miniflux()),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "problem.summary.already-exists");
        let objects = problem["summary"]["params"]["objects"].as_str().unwrap();
        for object in [
            "Secret miniflux-secrets",
            "Deployment miniflux",
            "Cluster miniflux-db",
        ] {
            assert!(objects.contains(object), "{problem}");
        }
    }

    #[tokio::test]
    async fn a_missing_component_is_reported_and_its_objects_are_not_planned() {
        let cluster = cluster();
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, list) = send(&app, "GET", "/api/v1/cluster/templates", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let listed = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == "miniflux");
        assert_eq!(listed.unwrap()["revision"], revision("miniflux"), "{list}");
        let cnpg = requirement(&list, "miniflux", "cloudnative-pg");
        assert_eq!(cnpg["state"], "missing");
        assert_eq!(cnpg["name"], "CloudNativePG");
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&miniflux()),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("postgresql.cnpg.io"),
            "{problem}"
        );
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());

        serve_cloudnative_pg(&cluster);
        let (_, list) = send(&app, "GET", "/api/v1/cluster/templates", None).await;
        assert_eq!(
            requirement(&list, "miniflux", "cloudnative-pg")["state"],
            "installed"
        );
    }

    #[tokio::test]
    async fn a_template_input_that_fails_its_pattern_points_at_the_input() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let secrets = fixture_templates()
            .template("wordpress")
            .unwrap()
            .inputs
            .into_iter()
            .filter(|i| i.generate.is_some())
            .filter_map(|i| i.secret)
            .map(|s| {
                json!({"op": "create", "object": {"apiVersion": "v1", "kind": "Secret",
                    "metadata": {"name": s.name}, "stringData": {s.key: "a"}}})
            });
        let template = json!({"op": "template", "template": "wordpress",
            "revision": revision("wordpress"), "domain": "blog.example.com",
            "inputs": {"adminEmail": "nope"}});
        let changes: Vec<Value> = secrets.chain([template]).collect();
        let request = json!({ "changes": changes });
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["at"]["field"], "inputs.adminEmail", "{problem}");
    }

    /// Zeabur Catalog's API after Ollama changed: another version, under another digest.
    fn newer_ollama(name: &str, bytes: Vec<u8>) -> Vec<u8> {
        let text = String::from_utf8(bytes).unwrap();
        let text = match name {
            "catalog.json" | "templates/ollama.json" => text.replace(
                "h1:ovtpEdAcRTZb26pEf9AWs3jtjpyfSf+COsgjsLUMBPo=",
                "h1:newer",
            ),
            _ => text,
        };
        let text = if name == "templates/ollama.json" {
            text.replacen(r#""version": ""#, r#""version": "0.0.1-"#, 1)
        } else {
            text
        };
        text.into_bytes()
    }

    #[tokio::test]
    async fn a_plan_applies_on_another_catalogue_only_if_its_templates_render_the_same() {
        let cases = [
            (
                "changed",
                json!({"changes": [{"op": "template", "template": "ollama",
                    "revision": revision("ollama")}]}),
                StatusCode::CONFLICT,
            ),
            ("unchanged", miniflux(), StatusCode::OK),
        ];
        for (name, request, want) in cases {
            let cluster = cluster();
            serve_cloudnative_pg(&cluster);
            let replica = |catalog: FixtureCatalog| {
                TestApi::new(&cluster)
                    .with_settings(settings())
                    .with_plan_key(zeabur_api::plan_token::PlanKey::from_bytes([7; 32]))
                    .with_catalog(Arc::new(catalog))
                    .router()
            };
            let current = replica(FixtureCatalog::default());
            let fetched = replica(FixtureCatalog(newer_ollama));
            let (status, planned) = send(
                &current,
                "POST",
                "/api/v1/projects/shop/plan",
                Some(&request),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{name}: {planned}");
            let (status, applied) = send(
                &fetched,
                "POST",
                "/api/v1/projects/shop/apply",
                Some(&json!({"token": planned["token"]})),
            )
            .await;
            assert_eq!(status, want, "{name}: {applied}");
            let written = cluster.inspect(|s| !s.writes.is_empty()).unwrap();
            assert_eq!(written, want == StatusCode::OK, "{name}");
        }
    }

    /// Zeabur Catalog's API before v0.6.3: template files without `readmes`.
    fn without_readmes(name: &str, bytes: Vec<u8>) -> Vec<u8> {
        let json = std::path::Path::new(name).extension() == Some("json".as_ref());
        if !(name.starts_with("templates/") && json) {
            return bytes;
        }
        let mut file: Value = serde_json::from_slice(&bytes).unwrap();
        file.as_object_mut().unwrap().remove("readmes");
        serde_json::to_vec(&file).unwrap()
    }

    #[tokio::test]
    async fn a_readme_comes_as_a_tree_in_the_language_asked_for() {
        let cluster = cluster();
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let path = "/api/v1/cluster/templates/ghost/readme";
        let (status, body) = send(&app, "GET", &format!("{path}?language=zh-TW"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["language"], "zh-TW", "{body}");
        assert_eq!(body["blocks"][0]["type"], "heading", "{body}");
        let (status, body) = send(&app, "GET", path, None).await;
        assert_eq!((status, &body["language"]), (StatusCode::OK, &json!("en")));

        let refused = [
            (format!("{path}?language=fr"), StatusCode::BAD_REQUEST),
            (
                "/api/v1/cluster/templates/nothing/readme".to_owned(),
                StatusCode::NOT_FOUND,
            ),
        ];
        for (uri, want) in refused {
            let (status, body) = send(&app, "GET", &uri, None).await;
            assert_eq!(status, want, "{uri}: {body}");
        }

        let older = TestApi::new(&cluster)
            .with_settings(settings())
            .with_catalog(Arc::new(FixtureCatalog(without_readmes)))
            .router();
        let (status, body) = send(&older, "GET", path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    /// What the browser sends for Mattermost, whose setup Job holds its Ingress back.
    fn mattermost() -> Value {
        json!({"changes": [
            {"op": "create", "object": {"apiVersion": "v1", "kind": "Secret",
                "metadata": {"name": "mattermost-secrets"}, "type": "Opaque",
                "stringData": {"admin-password": "a".repeat(43)}}},
            {"op": "template", "template": "mattermost", "revision": revision("mattermost"),
                "domain": "chat.example.com", "inputs": {"adminEmail": "admin@example.com"}},
        ]})
    }

    fn open_gates() -> Value {
        json!({"changes": [{"op": "openGates", "job": "mattermost-setup"}]})
    }

    /// Plans and applies `request`, and gives the objects the apply created.
    async fn deploy(app: &axum::Router, cluster: &MemoryCluster, request: &Value) -> Vec<Value> {
        let before = cluster.inspect(|s| s.writes.len()).unwrap();
        let (status, planned) =
            send(app, "POST", "/api/v1/projects/shop/plan", Some(request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let token = json!({"token": planned["token"]});
        let (status, applied) =
            send(app, "POST", "/api/v1/projects/shop/apply", Some(&token)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        cluster
            .inspect(|s| {
                s.writes[before..]
                    .iter()
                    .filter_map(|w| {
                        if let WriteBody::Create(body) = &w.body {
                            Some(body.clone())
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap()
    }

    /// Sets the condition `kind` of the Job `mattermost-setup` to `True`.
    fn job_is(cluster: &MemoryCluster, kind: &str) {
        cluster.update(|s| {
            let jobs = &mut s.objects.get_mut("shop").unwrap().jobs;
            let job = jobs
                .iter_mut()
                .find(|j| j.metadata.name.as_deref() == Some("mattermost-setup"))
                .unwrap();
            job.status = Some(JobStatus {
                conditions: Some(vec![JobCondition {
                    type_: kind.to_owned(),
                    status: "True".to_owned(),
                    ..JobCondition::default()
                }]),
                ..JobStatus::default()
            });
        });
    }

    async fn setups(app: &axum::Router) -> Value {
        let (status, project) = send(app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(status, StatusCode::OK, "{project}");
        project["setups"].clone()
    }

    #[tokio::test]
    async fn a_setup_job_holds_its_gates_until_it_is_complete() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();

        let created = deploy(&app, &cluster, &mattermost()).await;
        assert!(
            !created.iter().any(|o| o["kind"] == "Ingress"),
            "the deploy creates no gate: {created:?}"
        );
        let job = created
            .iter()
            .find(|o| o["kind"] == "Job" && o["metadata"]["name"] == "mattermost-setup")
            .unwrap();
        let held: Value = serde_json::from_str(
            job["metadata"]["annotations"]["zeabur.com/setup-gates"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(held["template"], "mattermost");
        assert_eq!(held["objects"][0]["kind"], "Ingress");
        let closed = json!([{"kind": "Ingress", "name": "mattermost"}]);
        assert_eq!(
            setups(&app).await,
            json!([{"template": "mattermost", "job": "mattermost-setup", "state": "running",
                "closed": closed}])
        );

        // While the Job runs, and after it fails, the gates stay closed.
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&open_gates()),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"].as_str().unwrap().contains("not complete"),
            "{problem}"
        );
        job_is(&cluster, "Failed");
        assert_eq!(setups(&app).await[0]["state"], "failed");
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&open_gates()),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"].as_str().unwrap().contains("failed"),
            "{problem}"
        );

        // A deploy again does not open them either.
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&mattermost()),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            !problem.to_string().contains("Ingress mattermost"),
            "{problem}"
        );

        job_is(&cluster, "Complete");
        assert_eq!(setups(&app).await[0]["state"], "complete");
        let created = deploy(&app, &cluster, &open_gates()).await;
        assert_eq!(created.len(), 1, "{created:?}");
        assert_eq!(created[0]["kind"], "Ingress");
        assert_eq!(created[0]["spec"]["rules"][0]["host"], "chat.example.com");
        assert_eq!(setups(&app).await, json!([]));
    }

    #[tokio::test]
    async fn a_job_cannot_open_objects_that_are_not_its_templates_gates() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        deploy(&app, &cluster, &mattermost()).await;
        job_is(&cluster, "Complete");
        cluster.update(|s| {
            let jobs = &mut s.objects.get_mut("shop").unwrap().jobs;
            let annotations = jobs[0].metadata.annotations.get_or_insert_default();
            annotations.insert(
                "zeabur.com/setup-gates".to_owned(),
                json!({"template": "mattermost", "objects": [{"apiVersion": "rbac.authorization.k8s.io/v1",
                    "kind": "RoleBinding", "metadata": {"name": "mattermost"}}]})
                .to_string(),
            );
        });
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&open_gates()),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem["detail"].as_str().unwrap().contains("not a gate"),
            "{problem}"
        );
    }

    fn node(name: &str, arch: &str) -> zeabur_kube::k8s_openapi::api::core::v1::Node {
        serde_json::from_value(json!({"metadata": {"name": name,
            "labels": {"kubernetes.io/arch": arch}}}))
        .unwrap()
    }

    #[tokio::test]
    async fn a_template_for_other_architectures_is_refused_and_for_some_is_a_warning() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        cluster.update(|s| s.nodes = vec![node("vps-1", "arm64")]);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&mattermost()),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("runs on amd64 nodes only"),
            "{problem}"
        );

        cluster.update(|s| s.nodes.push(node("vps-2", "amd64")));
        let (status, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&mattermost()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let warnings = planned["warnings"].as_array().unwrap();
        let warning = warnings
            .iter()
            .find(|w| w["code"] == "someNodes")
            .unwrap_or_else(|| panic!("{warnings:?}"));
        assert_eq!(warning["template"], "mattermost");
        assert_eq!(warning["others"], json!(["arm64"]));
        assert_eq!(warning["selected"], true, "{warning}");

        cluster.update(|s| s.nodes = vec![node("vps-2", "amd64")]);
        let (status, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&mattermost()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert!(
            !planned["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["code"] == "someNodes"),
            "{planned}"
        );
    }
}
