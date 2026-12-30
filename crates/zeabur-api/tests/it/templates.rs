//! Templates of Zeabur Catalog against an in-memory cluster: the list says which components a
//! template needs and whether the cluster serves them, and a `template` change is planned as the
//! objects of the template in the project.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use axum::http::StatusCode;
    use futures_util::future::BoxFuture;
    use serde_json::{Value, json};
    use zeabur_api::cluster::catalog::{Fetch, Fetched};
    use zeabur_api::settings::{DomainSettings, Settings};
    use zeabur_core::problem::{Status, StatusCause, StatusDetails};
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{
        Cluster as _, ClusterExt as _, Identity, NamespaceObjects, ObjectTarget, Preconditions,
        ServedResource, WriteBody, WriteRequest,
    };

    use crate::common::{apply_body, send};
    use crate::support::{FixtureCatalog, TestApi, fixture_templates, resume_of};

    pub(crate) fn cluster() -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
                ..Identity::default()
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

    pub(crate) fn serve_cloudnative_pg(cluster: &MemoryCluster) {
        cluster.update(|s| {
            s.served.push(ServedResource {
                verbs: ["create", "get", "list"].map(str::to_owned).to_vec(),
                ..ServedResource::readable("postgresql.cnpg.io", "v1", "clusters", "Cluster", true)
            });
        });
    }

    pub(crate) fn settings() -> Settings {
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

    /// What the browser sends for Miniflux: the template alone, as Zeabur makes its generated
    /// input.
    pub(crate) fn miniflux() -> Value {
        json!({"changes": [
            {"op": "template", "template": "miniflux", "revision": revision("miniflux"),
                "domain": "rss.example.com"},
        ]})
    }

    pub(crate) fn recording() -> Value {
        let mut request = miniflux();
        request["changes"][0]["recordRelease"] = json!(true);
        request["changes"][0]["edits"]["apps/v1/Deployment/miniflux"] =
            json!(r#"[{"op":"replace","path":"/spec/replicas","value":3}]"#);
        request
    }

    pub(crate) fn next_release(n: u32) -> Value {
        let mut request = upgrade(&[]);
        request["changes"][0]["releaseRevision"] = json!(n);
        request
    }

    #[tokio::test]
    async fn a_release_accepts_a_secret_from_yaml() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let request = json!({"changes": [
            {"op": "create", "yaml": "apiVersion: v1\nkind: Secret\nmetadata: {name: login}"},
            recording().pointer("/changes/0").unwrap()
        ]});
        plan_and_apply(&app, &request).await;
    }

    #[tokio::test]
    async fn release_install_upgrade_and_rollback_keep_patches_and_generated_credentials() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &recording()).await;
        assert_eq!(replicas(&cluster).await, json!(3));
        let saved = cluster.inspect(|s| s.secret_values.clone()).unwrap();
        assert_eq!(
            saved
                .keys()
                .filter(|name| name.contains("zb.release."))
                .count(),
            1
        );
        let hosts = || {
            cluster
                .inspect(|s| {
                    s.objects["shop"]
                        .ingresses
                        .iter()
                        .flat_map(|i| i.spec.as_ref().unwrap().rules.iter().flatten())
                        .filter_map(|rule| rule.host.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap()
        };
        assert_eq!(hosts(), ["rss.example.com"]);
        let mut second = next_release(1);
        second["changes"][0]["domain"] = json!("new.example.com");
        plan_and_apply(&app, &second).await;
        assert_eq!(hosts(), ["new.example.com"]);
        assert_eq!(replicas(&cluster).await, json!(3));
        let (status, _) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&second)).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let mut rollback = next_release(2);
        rollback["changes"][0]["restoreRevision"] = json!(1);
        plan_and_apply(&app, &rollback).await;
        assert_eq!(hosts(), ["rss.example.com"]);
        assert_eq!(replicas(&cluster).await, json!(3));
        let reads = cluster.inspect(|s| s.secret_reads).unwrap();
        let (status, installed) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(installed["items"][0]["releaseRevision"], 3, "{installed}");
        assert_eq!(installed["items"][0]["releaseHistory"], json!([2, 1]));
        assert_eq!(installed["items"][0]["domain"], "rss.example.com");
        assert_eq!(cluster.inspect(|s| s.secret_reads).unwrap(), reads);
        let after = cluster.inspect(|s| s.secret_values.clone()).unwrap();
        for (name, values) in saved {
            assert_eq!(after.get(&name), Some(&values));
        }
        assert_eq!(
            after
                .keys()
                .filter(|name| name.contains("zb.release."))
                .count(),
            3
        );
    }

    /// The name a person gives the deploy is the person's own field: no body of the catalogue and
    /// no saved release holds it, so an upgrade leaves it as it is.
    #[tokio::test]
    async fn the_name_of_a_deploy_is_zeaburs_own_field_and_an_upgrade_keeps_it() {
        for mut request in [miniflux(), recording()] {
            let cluster = cluster();
            serve_cloudnative_pg(&cluster);
            let app = TestApi::new(&cluster).with_settings(settings()).router();
            request["changes"][0]["displayName"] = json!(" 新聞 ");
            let planned = plan_and_apply(&app, &request).await;
            // An apply that names no field manager is Zeabur's own.
            let naming: Vec<(&Value, &Value, Option<&Value>)> = planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|o| o["write"].to_string().contains("新聞"))
                .map(|o| {
                    let write = &o["write"];
                    (
                        &o["target"]["name"],
                        &write["type"],
                        write.get("fieldManager"),
                    )
                })
                .collect();
            assert_eq!(naming, [(&json!("miniflux"), &json!("apply"), None)]);
            assert_eq!(display_name(&cluster).await, json!("新聞"));
            let recorded = cluster
                .inspect(|s| format!("{:?}", s.secret_values))
                .unwrap();
            assert!(!recorded.contains("display-name"), "{recorded}");

            let release = request["changes"][0]["recordRelease"] == json!(true);
            let mut next = if release {
                next_release(1)
            } else {
                upgrade(&[])
            };
            next["changes"][0]["domain"] = json!("new.example.com");
            let upgraded = plan_and_apply(&app, &next).await;
            assert!(
                upgraded["objects"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|o| !o["write"].to_string().contains("display-name")),
                "{upgraded}"
            );
            assert_eq!(display_name(&cluster).await, json!("新聞"));
        }
    }

    #[tokio::test]
    async fn a_name_that_is_too_long_or_names_no_service_is_refused() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let mut long = miniflux();
        long["changes"][0]["displayName"] = json!("n".repeat(65));
        let mut nameless = mysql("template", "db");
        nameless["changes"][0]["displayName"] = json!("Orders");
        for (request, want) in [
            (long, StatusCode::BAD_REQUEST),
            (nameless, StatusCode::UNPROCESSABLE_ENTITY),
        ] {
            let (status, problem) =
                send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
            assert_eq!(status, want, "{problem}");
            assert_eq!(problem["at"]["change"], 0, "{problem}");
        }
    }

    #[tokio::test]
    async fn an_install_says_its_main_service_and_first_sign_in() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &miniflux()).await;
        let (_, installed) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
        let miniflux = &installed["items"][0];
        assert_eq!(
            miniflux["main"],
            json!({"kind": "Deployment", "name": "miniflux"}),
            "{miniflux}"
        );
        assert_eq!(
            miniflux["signIn"],
            json!({"password": {"name": "miniflux-secrets", "key": "admin-password"}}),
            "{miniflux}"
        );
    }

    /// The apply of `request` as planned now, with its answer.
    async fn try_apply(app: &axum::Router, request: &Value) -> (StatusCode, Value) {
        let (status, planned) =
            send(app, "POST", "/api/v1/projects/shop/plan", Some(request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let body = apply_body(&request["changes"], &planned);
        send(app, "POST", "/api/v1/projects/shop/apply", Some(&body)).await
    }

    pub(crate) fn refuse_writes_of(cluster: &MemoryCluster, what: &str) {
        cluster.update(|s| {
            s.write_refusals.insert(
                what.to_owned(),
                Status::new(500, "InternalError", "etcd is slow"),
            );
        });
    }

    #[tokio::test]
    async fn an_upgrade_that_stops_partway_is_the_version_the_next_one_starts_from() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &recording()).await;
        refuse_writes_of(&cluster, "Deployment/miniflux");
        let mut second = next_release(1);
        second["changes"][0]["domain"] = json!("new.example.com");
        let (status, problem) = try_apply(&app, &second).await;
        assert!(status.is_server_error(), "{problem}");
        assert_eq!(problem["failed"]["object"]["kind"], "Deployment");
        assert_eq!(problem["failed"]["dryRun"], false);
        cluster.update(|s| s.write_refusals.clear());

        let (_, installed) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
        assert_eq!(installed["items"][0]["releaseRevision"], 2, "{installed}");
        let mut third = next_release(2);
        third["changes"][0]["domain"] = json!("new.example.com");
        plan_and_apply(&app, &third).await;
        assert_eq!(replicas(&cluster).await, json!(3));
    }

    #[tokio::test]
    async fn a_first_install_that_stops_after_its_record_can_be_sent_again() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let request = recording();
        let (_, planned) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        let target = &planned["objects"][2]["target"];
        let first = format!(
            "{}/{}",
            target["kind"].as_str().unwrap(),
            target["name"].as_str().unwrap()
        );
        refuse_writes_of(&cluster, &first);
        let (status, problem) = try_apply(&app, &request).await;
        assert!(status.is_server_error(), "{problem}");
        assert_eq!(problem["failed"]["step"], 2, "{problem}");
        cluster.update(|s| s.write_refusals.clear());
        plan_and_apply(&app, &request).await;
    }

    /// What is left of `request`, planned as `planned`, after an apply that answered `problem`.
    fn left_of(request: &Value, planned: &Value, problem: &Value) -> Value {
        let resume = resume_of(planned, problem, &[]);
        json!({"changes": request["changes"], "resume": resume})
    }

    #[tokio::test]
    async fn the_main_workload_supplies_the_deployed_revision() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &recording()).await;
        let mut helper = running(&cluster).await;
        helper["metadata"]["name"] = json!("a-helper");
        helper["metadata"]["uid"] = json!("helper");
        helper["metadata"]["annotations"]["templates.zeabur.com/release"] = json!("2");
        let helper = serde_json::from_value(helper).unwrap();
        cluster.update(|s| s.objects.get_mut("shop").unwrap().deployments.push(helper));
        let (_, installed) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
        assert_eq!(installed["items"][0]["workloadRevision"], 1, "{installed}");
    }

    fn release_index() -> String {
        zeabur_release::Identity {
            project: "shop".to_owned(),
            template: "miniflux".to_owned(),
            instance: "miniflux".to_owned(),
        }
        .name()
    }

    #[tokio::test]
    async fn a_policy_refusing_the_release_index_is_named() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &recording()).await;
        let target = zeabur_kube::ResourceRef::new("", "v1", "configmaps", "ConfigMap")
            .target("shop", &release_index());
        cluster.update(|s| {
            s.target_admission_refusals.insert(
                target,
                Status::new(
                    422,
                    "Invalid",
                    "admission webhook \"names.example.com\" denied the request: use a plain name",
                ),
            );
        });
        let (_, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&next_release(1)),
        )
        .await;
        assert_eq!(problem["kind"], "policy-denied", "{problem}");
        assert_eq!(problem["why"]["params"]["policy"], "names.example.com");
        assert_eq!(problem["why"]["params"]["message"], "use a plain name");

        let secret = zeabur_kube::ResourceRef::new("", "v1", "secrets", "Secret")
            .target("shop", &format!("{}.v2", release_index()));
        cluster.update(|s| {
            s.target_admission_refusals.clear();
            s.target_admission_refusals.insert(
                secret,
                Status::new(
                    422,
                    "Invalid",
                    "admission webhook \"names.example.com\" denied the request: private-content",
                ),
            );
        });
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&next_release(1)),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(!problem.to_string().contains("private-content"));
    }

    #[tokio::test]
    async fn a_lost_index_answer_can_finish_only_the_recorded_upgrade() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &recording()).await;
        cluster.update(|s| s.writes.clear());
        let lost = zeabur_kube::recording::Recording::new(cluster.clone())
            .losing_answers_to(&release_index());
        let interrupted = TestApi::new(&lost).with_settings(settings()).router();
        let mut request = next_release(1);
        request["changes"][0]["domain"] = json!("new.example.com");
        let (plan, apply) = ("/api/v1/projects/shop/plan", "/api/v1/projects/shop/apply");
        let (_, planned) = send(&interrupted, "POST", plan, Some(&request)).await;
        let body = apply_body(&request["changes"], &planned);
        let (_, problem) = send(&interrupted, "POST", apply, Some(&body)).await;
        assert_eq!(problem["unknown"]["name"], release_index(), "{problem}");
        let left = left_of(&request, &planned, &problem);
        let mut different = left.clone();
        different["changes"][0]["domain"] = json!("other.example.com");
        let (status, _) = send(&app, "POST", plan, Some(&different)).await;
        assert_eq!(status, StatusCode::CONFLICT);

        let (status, again) = send(&app, "POST", plan, Some(&left)).await;
        assert_eq!(status, StatusCode::OK, "{again}");
        let targets = planned["objects"].as_array().unwrap();
        let remaining = again["objects"].as_array().unwrap();
        assert!(
            remaining
                .iter()
                .map(|o| &o["target"])
                .eq(targets[2..].iter().map(|o| &o["target"])),
            "{again}"
        );
        let mut body = apply_body(&request["changes"], &again);
        body["resume"] = left["resume"].clone();
        let (status, applied) = send(&app, "POST", apply, Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let written = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .map(|w| json!([w.target.kind, w.target.name]))
                    .collect::<Vec<_>>()
            })
            .unwrap();
        let expected: Vec<_> = targets
            .iter()
            .map(|o| json!([o["target"]["kind"], o["target"]["name"]]))
            .collect();
        assert_eq!(written, expected);
        let (_, installed) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
        assert_eq!(installed["items"][0]["workloadRevision"], 2);
        assert_eq!(installed["items"][0]["domain"], "new.example.com");
    }

    /// Given an install, an upgrade and a rollback that each stop after their record, when what is
    /// left is planned and applied, then it is of the version that was recorded.
    #[tokio::test]
    async fn what_is_left_of_a_recorded_version_is_of_that_version() {
        let mut second = next_release(1);
        second["changes"][0]["domain"] = json!("new.example.com");
        let mut rollback = next_release(2);
        rollback["changes"][0]["restoreRevision"] = json!(1);
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        for (number, request) in [(1, recording()), (2, second), (3, rollback)] {
            let path = "/api/v1/projects/shop/plan";
            let (_, planned) = send(&app, "POST", path, Some(&request)).await;
            refuse_writes_of(&cluster, "Deployment/miniflux");
            let (_, problem) = try_apply(&app, &request).await;
            assert_eq!(problem["failed"]["object"]["kind"], "Deployment");
            cluster.update(|s| s.write_refusals.clear());

            if number > 1 {
                let (_, stopped) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
                assert_eq!(stopped["items"][0]["releaseRevision"], number);
                assert_eq!(stopped["items"][0]["workloadRevision"], number - 1);
                assert_eq!(
                    stopped["items"][0]
                        .get("releaseHistory")
                        .cloned()
                        .unwrap_or(json!([])),
                    if number == 2 { json!([]) } else { json!([1]) }
                );
            }
            let left = left_of(&request, &planned, &problem);
            let (status, again) = send(&app, "POST", path, Some(&left)).await;
            assert_eq!(status, StatusCode::OK, "{again}");
            let mut body = apply_body(&request["changes"], &again);
            body["resume"] = left["resume"].clone();
            let apply = "/api/v1/projects/shop/apply";
            let (status, applied) = send(&app, "POST", apply, Some(&body)).await;
            assert_eq!(status, StatusCode::OK, "{applied}");

            let (_, installed) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
            assert_eq!(installed["items"][0]["releaseRevision"], number);
            assert_eq!(installed["items"][0]["workloadRevision"], number);
            let mark = &again["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["target"]["kind"] == "Deployment")
                .unwrap()["write"]["body"]["metadata"]["annotations"]["templates.zeabur.com/release"];
            assert_eq!(*mark, json!(number.to_string()));
            assert_eq!(replicas(&cluster).await, json!(3));
        }
    }

    /// Given an install with a name and an edit whose service is written, but not the person's own
    /// fields of it, when what is left is planned, stops again and is planned again, then the
    /// service has them and an upgrade keeps the edit.
    #[tokio::test]
    async fn what_is_left_of_an_install_has_the_name_and_the_edits() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (plan, apply) = ("/api/v1/projects/shop/plan", "/api/v1/projects/shop/apply");
        let mut request = recording();
        request["changes"][0]["displayName"] = json!("News");
        let (_, mut planned) = send(&app, "POST", plan, Some(&request)).await;
        let mut resume = Vec::new();
        for stops_at in ["Cluster/miniflux-db", "Deployment/miniflux"] {
            refuse_writes_of(&cluster, stops_at);
            let mut body = apply_body(&request["changes"], &planned);
            body["resume"] = json!(resume);
            let (status, problem) = send(&app, "POST", apply, Some(&body)).await;
            assert!(status.is_server_error(), "{problem}");
            assert_eq!(problem["failed"]["dryRun"], false, "{problem}");
            cluster.update(|s| s.write_refusals.clear());
            resume = resume_of(&planned, &problem, &resume);
            let left = json!({"changes": request["changes"], "resume": resume});
            let (status, again) = send(&app, "POST", plan, Some(&left)).await;
            assert_eq!(status, StatusCode::OK, "{again}");
            planned = again;
        }
        let named = json!([{"path": "metadata.annotations.zeabur.com/display-name",
            "after": "News"}]);
        assert_eq!(planned["objects"][0]["changes"], named, "{planned}");
        let mut body = apply_body(&request["changes"], &planned);
        body["resume"] = json!(resume);
        let (status, applied) = send(&app, "POST", apply, Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(display_name(&cluster).await, json!("News"));

        let mut next = next_release(1);
        next["changes"][0]["domain"] = json!("new.example.com");
        plan_and_apply(&app, &next).await;
        assert_eq!(replicas(&cluster).await, json!(3));
        assert_eq!(display_name(&cluster).await, json!("News"));
    }

    #[tokio::test]
    async fn of_two_upgrades_planned_from_one_version_the_second_writes_nothing() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &recording()).await;
        let mut request = next_release(1);
        request["changes"][0]["domain"] = json!("new.example.com");
        let (_, late) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        plan_and_apply(&app, &request).await;
        let before = cluster.inspect(|s| s.writes.len()).unwrap();
        let body = apply_body(&request["changes"], &late);
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/shop/apply", Some(&body)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["failed"]["step"], 0);
        assert_eq!(cluster.inspect(|s| s.writes.len()).unwrap(), before);
    }

    #[tokio::test]
    async fn release_requires_access_to_the_selected_secret() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &recording()).await;
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&next_release(1)),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(replicas(&cluster).await, json!(3));
    }

    #[tokio::test]
    async fn a_corrupt_release_record_is_refused() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &recording()).await;
        cluster.update(|s| {
            let (_, v) = s
                .secret_values
                .iter_mut()
                .find(|(k, _)| k.contains("zb.release."))
                .unwrap();
            v.insert("release".to_owned(), b"corrupt".to_vec());
        });
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&next_release(1)),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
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

    /// What the browser sends for Hermes Agent with a new Secret for its provider's API key: a
    /// create of the Secret, then the template with the Secret's name.
    fn hermes_agent(secret: &str) -> Value {
        json!({"changes": [
            {"op": "create", "object": {"apiVersion": "v1", "kind": "Secret",
                "metadata": {"name": secret,
                    "labels": {"app.kubernetes.io/instance": "hermes-agent"}},
                "type": "Opaque", "stringData": {"api-key": "sk-typed-value"}}},
            {"op": "template", "template": "hermes-agent",
                "revision": revision("hermes-agent"), "domain": "hermes.example.com",
                "inputs": {"providerSecret": secret, "model": "openrouter/auto",
                    "adminDomain": "admin.hermes.example.com"}},
        ]})
    }

    #[tokio::test]
    async fn a_new_secret_is_written_with_the_typed_values_and_the_input_keeps_only_its_name() {
        let cluster = cluster();
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let request = hermes_agent("hermes-agent-provider");
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let shown = serde_json::to_string(&json!({
            "diff": planned["diff"],
            "objects": planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .map(|o| json!({"before": o["before"], "after": o["after"]}))
                .collect::<Vec<_>>(),
        }))
        .unwrap();
        assert!(!shown.contains("sk-typed-value"), "{shown}");
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let value = cluster
            .inspect(|s| s.secret_values.get("shop/hermes-agent-provider").cloned())
            .unwrap()
            .unwrap();
        assert_eq!(
            value
                .get("api-key")
                .map(|v| String::from_utf8_lossy(v).into_owned()),
            Some("sk-typed-value".to_owned())
        );
        let (status, deployed) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
        assert_eq!(status, StatusCode::OK, "{deployed}");
        let hermes = deployed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["template"] == "hermes-agent")
            .unwrap();
        assert_eq!(hermes["inputs"]["providerSecret"], "hermes-agent-provider");
        let annotations = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .filter_map(|w| {
                        let WriteBody::CreateAs { object, .. } = &w.body else {
                            return None;
                        };
                        Some(object["metadata"]["annotations"].to_string())
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_ne!(annotations, Vec::<String>::new());
        assert!(
            annotations.iter().all(|a| !a.contains("sk-typed-value")),
            "{annotations:?}"
        );
    }

    #[tokio::test]
    async fn a_new_secret_cannot_take_the_name_of_one_the_project_holds() {
        let cluster = cluster();
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let request = hermes_agent("hermes-agent-provider");
        let (_, planned) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let again = json!({"changes": [request["changes"][0].clone()]});
        let (status, body) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&again)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["at"]["change"], 0, "{body}");
        assert!(
            body["detail"]
                .as_str()
                .unwrap()
                .contains("hermes-agent-provider"),
            "{body}"
        );
        assert!(!body.to_string().contains("sk-typed-value"), "{body}");
    }

    #[tokio::test]
    async fn a_template_from_a_stale_form_is_refused() {
        let mut stale = miniflux();
        stale["changes"][0]["revision"] = json!("old");
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, body) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&stale)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["at"]["change"], 0, "{body}");
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }

    /// The plan shows a stand-in for each generated value, and each apply makes a new one.
    #[tokio::test]
    async fn the_apply_makes_the_generated_values_the_plan_left_to_it() {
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
        let secret = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["target"]["name"] == "miniflux-secrets")
            .unwrap();
        assert_eq!(
            secret["fills"],
            json!([{"type": "random",
                    "values": {"admin-password": {"bytes": 32, "encoding": "base64url"}}}]),
            "{secret}"
        );
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&miniflux()["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let password = cluster
            .inspect(|s| {
                s.writes.iter().find_map(|w| {
                    let WriteBody::CreateAs { object: body, .. } = &w.body else {
                        return None;
                    };
                    if body["metadata"]["name"] != "miniflux-secrets" {
                        return None;
                    }
                    body["stringData"]["admin-password"]
                        .as_str()
                        .map(str::to_owned)
                })
            })
            .unwrap()
            .unwrap();
        assert_ne!(password, zeabur_plan::FILLED_AT_APPLY);
        assert!(password.len() >= 16, "{password}");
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
        // The database and the domain start too.
        let preview = &planned["preview"];
        assert_eq!(preview["databases"][0]["name"], "miniflux-db", "{preview}");
        assert_eq!(preview["domains"], json!(["rss.example.com"]), "{preview}");
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&miniflux()["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let created: Vec<Value> = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .filter_map(|w| match &w.body {
                        // A template's objects are applied as its own field manager; a generated
                        // Secret is created as it.
                        WriteBody::ApplyAs {
                            object,
                            field_manager: "zeabur-catalog",
                            force: false,
                        } if object["kind"] != "Secret" => Some(object.clone()),
                        WriteBody::CreateAs {
                            object,
                            field_manager: "zeabur-catalog",
                        } => Some(object.clone()),
                        WriteBody::Create(_)
                        | WriteBody::CreateAs { .. }
                        | WriteBody::JsonPatch(_)
                        | WriteBody::MergePatch(_)
                        | WriteBody::Apply(_)
                        | WriteBody::ApplyAs { .. }
                        | WriteBody::EphemeralContainers(_)
                        | WriteBody::Delete(_) => None,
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
            Some(&apply_body(&miniflux()["changes"], &planned)),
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

    /// `SearXNG` and `SillyTavern` give their generated Secret the same name. The second one is
    /// refused at the review, by the name of that Secret, and the first keeps its values.
    #[tokio::test]
    async fn a_template_whose_secret_another_template_made_is_refused_before_a_write() {
        let cluster = cluster();
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let deploy = |template: &str| {
            json!({"op": "template", "template": template, "revision": revision(template),
                "domain": format!("{template}.example.com")})
        };
        let (first, second) = (deploy("searxng"), deploy("sillytavern"));
        let both = json!({"changes": [first.clone(), second.clone()]});
        let (status, problem) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&both)).await;
        assert!(status.is_client_error(), "{problem}");
        assert!(problem.to_string().contains("app-secrets"), "{problem}");

        plan_and_apply(&app, &json!({"changes": [first]})).await;
        let state = || cluster.inspect(|s| (s.writes.len(), s.secret_values.clone()));
        let before = state();
        let second = json!({"changes": [second]});
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&second)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(
            problem["summary"]["params"]["objects"], "Secret app-secrets",
            "{problem}"
        );
        // Without that Secret the first template loses its password.
        let fix = problem["fix"].as_str().unwrap();
        assert!(fix.contains("another project"), "{problem}");
        assert!(!fix.contains("elete"), "{problem}");
        assert_eq!(state(), before);
    }

    /// A template's objects are created: an apply of the same reviewed install again is refused
    /// and keeps the generated values.
    #[tokio::test]
    async fn applying_an_install_again_is_refused_and_keeps_the_objects() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let planned = plan_and_apply(&app, &miniflux()).await;
        let secrets = || cluster.inspect(|s| s.secret_values.clone()).unwrap();
        let generated = secrets();
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&miniflux()["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(secrets(), generated);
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
        let request = json!({"changes": [{"op": "template", "template": "wordpress",
            "revision": revision("wordpress"), "domain": "blog.example.com",
            "inputs": {"adminEmail": "nope"}}]});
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

    /// Apply writes what the person reviewed: another replica whose catalogue renders the
    /// template otherwise writes the reviewed objects all the same.
    /// An install creates: it does not merge into an object made after the review.
    #[tokio::test]
    async fn an_install_leaves_an_object_made_after_the_review_as_it_is() {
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
        let theirs = json!({"apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "miniflux", "namespace": "shop", "uid": "theirs"}});
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects
                .deployments
                .push(serde_json::from_value(theirs).unwrap());
        });
        let (status, again) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&miniflux()),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{again}");
        assert_eq!(again["kind"], "already-exists", "{again}");
        let (status, refused) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&miniflux()["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(refused["kind"], "already-exists", "{refused}");
        assert_eq!(refused["failed"]["object"]["name"], "miniflux", "{refused}");
        let uid = cluster
            .find_object(&deployment("miniflux").resource(), Some("shop"), "miniflux")
            .await
            .unwrap()
            .and_then(|object| object.metadata.uid);
        assert_eq!(uid.as_deref(), Some("theirs"));
    }

    #[tokio::test]
    async fn a_plan_applies_its_reviewed_writes_on_a_replica_with_another_catalogue() {
        let cases = [
            (
                "changed",
                json!({"changes": [{"op": "template", "template": "ollama",
                    "revision": revision("ollama")}]}),
            ),
            ("unchanged", miniflux()),
        ];
        for (name, request) in cases {
            let cluster = cluster();
            serve_cloudnative_pg(&cluster);
            let replica = |catalog: FixtureCatalog| {
                TestApi::new(&cluster)
                    .with_settings(settings())
                    .with_plan_key(zeabur_api::sealing::PlanKey::from_bytes([7; 32]))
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
                Some(&apply_body(&request["changes"], &planned)),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{name}: {applied}");
            let written = applied["applied"].as_array().unwrap().len();
            assert_eq!(
                written,
                planned["objects"].as_array().unwrap().len(),
                "{name}"
            );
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

    /// What the browser sends for Mattermost, which runs on amd64 nodes only.
    fn mattermost() -> Value {
        json!({"changes": [
            {"op": "template", "template": "mattermost", "revision": revision("mattermost"),
                "domain": "chat.example.com", "inputs": {"adminEmail": "admin@example.com"}},
        ]})
    }

    fn node(name: &str, arch: &str) -> zeabur_kube::k8s_openapi::api::core::v1::Node {
        serde_json::from_value(json!({"metadata": {"name": name,
            "labels": {"kubernetes.io/arch": arch}}}))
        .unwrap()
    }

    /// Given a Zeabur Catalog that was never read, when its templates are asked for, then the
    /// answer says so, not that there are none.
    #[tokio::test]
    async fn a_catalog_that_was_not_read_is_not_a_catalog_without_templates() {
        /// Without internet.
        struct Offline;
        impl Fetch for Offline {
            fn get(&self, _: String, _: Option<String>) -> BoxFuture<'_, Result<Fetched, String>> {
                Box::pin(async { Err("connection refused".to_owned()) })
            }
        }
        let app = TestApi::new(&cluster())
            .with_catalog(Arc::new(Offline))
            .router();
        let preview = json!({"template": "ghost", "revision": "1", "inputs": {}});
        for (method, path, body) in [
            ("GET", "/api/v1/cluster/templates", None),
            ("GET", "/api/v1/cluster/templates/ghost", None),
            ("GET", "/api/v1/cluster/templates/ghost/readme", None),
            (
                "POST",
                "/api/v1/projects/shop/templates/preview",
                Some(&preview),
            ),
        ] {
            let (status, answer) = send(&app, method, path, body).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {answer}");
            assert!(
                answer.to_string().contains("connection refused"),
                "{answer}"
            );
        }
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
            .find(|w| w["type"] == "someNodes")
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
                .any(|w| w["type"] == "someNodes"),
            "{planned}"
        );
    }

    fn deployment(name: &str) -> ObjectTarget {
        ObjectTarget {
            api_version: "apps/v1".to_owned(),
            kind: "Deployment".to_owned(),
            plural: "deployments".to_owned(),
            namespace: "shop".to_owned(),
            name: name.to_owned(),
        }
    }

    async fn running(cluster: &MemoryCluster) -> Value {
        let target = deployment("miniflux");
        let found = cluster
            .find_object(&target.resource(), target.namespace(), &target.name)
            .await
            .unwrap()
            .unwrap();
        serde_json::to_value(found).unwrap()
    }

    async fn replicas(cluster: &MemoryCluster) -> Value {
        running(cluster).await["spec"]["replicas"].clone()
    }

    async fn display_name(cluster: &MemoryCluster) -> Value {
        running(cluster).await["metadata"]["annotations"]["zeabur.com/display-name"].clone()
    }

    /// An upgrade checks the nodes' architectures as a deploy does: a template whose nodes are
    /// gone is refused instead of replacing pods that run.
    #[tokio::test]
    async fn an_upgrade_for_other_architectures_is_refused() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        cluster.update(|s| s.nodes = vec![node("vps-2", "amd64")]);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &mattermost()).await;
        cluster.update(|s| s.nodes = vec![node("vps-1", "arm64")]);
        let mut request = mattermost();
        request["changes"][0]["op"] = json!("upgradeTemplate");
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("runs on amd64 nodes only"),
            "{problem}"
        );
    }

    /// Miniflux's upgrade, taking over `take` of its Deployment.
    pub(crate) fn upgrade(take: &[&str]) -> Value {
        let mut change = json!({"op": "upgradeTemplate", "template": "miniflux",
            "revision": revision("miniflux"), "domain": "rss.example.com"});
        if !take.is_empty() {
            change["take"] = json!([{"kind": "Deployment", "name": "miniflux", "fields": take}]);
        }
        json!({"changes": [change]})
    }

    async fn plan_and_apply(app: &axum::Router, request: &Value) -> Value {
        let (status, planned) =
            send(app, "POST", "/api/v1/projects/shop/plan", Some(request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, applied) = send(
            app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        planned
    }

    /// MySQL named `name`, as the form sends it.
    fn mysql(op: &str, name: &str) -> Value {
        json!({"changes": [{"op": op, "template": "mysql", "revision": revision("mysql"),
            "inputs": {"name": name}}]})
    }

    /// Two installs of one template with different names are two installs: each is listed with
    /// its own inputs, and the upgrade of one plans only its objects.
    #[tokio::test]
    async fn each_named_install_of_a_template_is_listed_and_upgraded_on_its_own() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource {
                verbs: ["create", "get", "list", "patch"]
                    .map(str::to_owned)
                    .to_vec(),
                ..ServedResource::readable(
                    "moco.cybozu.com",
                    "v1beta2",
                    "mysqlclusters",
                    "MySQLCluster",
                    true,
                )
            });
        });
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &mysql("template", "a")).await;
        plan_and_apply(&app, &mysql("template", "b")).await;

        let (status, deployed) = send(&app, "GET", "/api/v1/projects/shop/templates", None).await;
        assert_eq!(status, StatusCode::OK, "{deployed}");
        let installs: Vec<(&Value, &Value)> = deployed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| (&i["instance"], &i["inputs"]["name"]))
            .collect();
        assert_eq!(
            installs,
            [(&json!("a"), &json!("a")), (&json!("b"), &json!("b"))],
            "{deployed}"
        );

        let (status, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&mysql("upgradeTemplate", "b")),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let names: Vec<&str> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["target"]["name"].as_str().unwrap())
            .collect();
        assert!(!names.is_empty(), "{planned}");
        assert!(
            names.iter().all(|n| *n == "b" || n.starts_with("b-")),
            "{names:?}"
        );
    }

    /// An upgrade gives a generated key the Secret lacks a value once: a second apply of the
    /// same reviewed upgrade is refused and keeps the value.
    #[tokio::test]
    async fn an_upgrade_fills_a_missing_generated_key_once() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &miniflux()).await;
        let secret = ObjectTarget {
            api_version: "v1".to_owned(),
            kind: "Secret".to_owned(),
            plural: "secrets".to_owned(),
            namespace: "shop".to_owned(),
            name: "miniflux-secrets".to_owned(),
        };
        cluster
            .write(&WriteRequest {
                target: secret,
                body: WriteBody::MergePatch(json!({"data": {"admin-password": null}})),
                dry_run: false,
            })
            .await
            .unwrap();
        let password = || {
            cluster
                .inspect(|s| {
                    s.secret_values
                        .get("shop/miniflux-secrets")
                        .and_then(|v| v.get("admin-password"))
                        .cloned()
                })
                .unwrap()
        };
        assert_eq!(password(), None);
        let request = upgrade(&[]);
        let planned = plan_and_apply(&app, &request).await;
        let filled = password();
        assert!(filled.is_some());
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(password(), filled);
    }

    /// A generated Secret that was deleted is created again once: a second apply of the same
    /// upgrade is refused and keeps the values the first one made.
    #[tokio::test]
    async fn an_upgrade_creates_a_deleted_generated_secret_once() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &miniflux()).await;
        cluster
            .write(&WriteRequest {
                target: ObjectTarget {
                    api_version: "v1".to_owned(),
                    kind: "Secret".to_owned(),
                    plural: "secrets".to_owned(),
                    namespace: "shop".to_owned(),
                    name: "miniflux-secrets".to_owned(),
                },
                body: WriteBody::Delete(Preconditions::default()),
                dry_run: false,
            })
            .await
            .unwrap();
        let values = || {
            cluster
                .inspect(|s| s.secret_values.get("shop/miniflux-secrets").cloned())
                .unwrap()
        };
        assert_eq!(values(), None);
        let request = upgrade(&[]);
        let planned = plan_and_apply(&app, &request).await;
        let created = values();
        assert!(created.is_some());
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(values(), created);
    }

    /// A field the person changed after the install is theirs: the upgrade names it, keeps it,
    /// and gives it the template's value only when the person takes it.
    #[tokio::test]
    async fn an_upgrade_keeps_a_field_the_person_changed_and_names_it() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &miniflux()).await;
        let scaled = json!({"apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "miniflux", "namespace": "shop"}, "spec": {"replicas": 3}});
        cluster
            .write(&WriteRequest {
                target: deployment("miniflux"),
                body: WriteBody::ApplyAs {
                    field_manager: "kubectl",
                    object: scaled,
                    force: true,
                },
                dry_run: false,
            })
            .await
            .unwrap();

        let planned = plan_and_apply(&app, &upgrade(&[])).await;
        let object = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["target"]["kind"] == "Deployment")
            .unwrap();
        assert_eq!(
            object["conflicts"],
            json!([{"field": ".spec.replicas", "manager": "kubectl", "now": "3\n",
                "zeabur": "1\n", "controller": false}]),
            "{object}"
        );
        assert!(
            object["write"]["body"]["spec"].get("replicas").is_none(),
            "{object}"
        );
        assert_eq!(replicas(&cluster).await, json!(3));

        let planned = plan_and_apply(&app, &upgrade(&[".spec.replicas"])).await;
        let object = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["target"]["kind"] == "Deployment")
            .unwrap();
        assert_eq!(object["write"]["take"], object["conflicts"], "{object}");
        assert_eq!(replicas(&cluster).await, json!(1));
    }

    /// An upgrade whose dry run kube-apiserver refuses as invalid, as when the template's
    /// `value` comes back next to the `valueFrom` the person set, asks the person to change the
    /// object by hand.
    #[tokio::test]
    async fn an_upgrade_the_cluster_refuses_as_invalid_asks_for_a_change_by_hand() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &miniflux()).await;
        cluster.update(|s| {
            s.admission_refusals.insert(
                "Deployment/miniflux".to_owned(),
                Status::new(
                    422,
                    "Invalid",
                    "Deployment.apps \"miniflux\" is invalid: \
                     spec.template.spec.containers[0].env[2].valueFrom: Invalid value: \"\": \
                     may not be specified when `value` is not empty",
                )
                .with_details(StatusDetails {
                    name: "miniflux".to_owned(),
                    kind: "Deployment".to_owned(),
                    causes: vec![StatusCause {
                        field: "spec.template.spec.containers[0].env[2].valueFrom".to_owned(),
                        reason: "FieldValueInvalid".to_owned(),
                        message: "may not be specified when `value` is not empty".to_owned(),
                    }],
                    ..StatusDetails::default()
                }),
            );
        });

        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&upgrade(&[])),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(
            problem["fixKey"]["key"], "problem.invalid.fix.templateUpgrade",
            "{problem}"
        );
    }

    /// An upgrade that takes a field takes every field another manager has of the object, so it is
    /// refused once the object changed after its plan.
    #[tokio::test]
    async fn an_upgrade_that_takes_a_field_is_refused_once_the_object_changed() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        plan_and_apply(&app, &miniflux()).await;
        let change = |manager: &'static str, spec: Value, annotations: Value| WriteRequest {
            target: deployment("miniflux"),
            body: WriteBody::ApplyAs {
                field_manager: manager,
                object: json!({"apiVersion": "apps/v1", "kind": "Deployment",
                    "metadata": {"name": "miniflux", "namespace": "shop",
                        "annotations": annotations},
                    "spec": spec}),
                force: true,
            },
            dry_run: false,
        };
        cluster
            .write(&change("kubectl", json!({"replicas": 3}), json!({})))
            .await
            .unwrap();
        let request = upgrade(&[".spec.replicas"]);
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let documentation = "org.opencontainers.image.documentation";
        let late = json!({documentation: "https://example.com/"});
        cluster
            .write(&change("helm", json!({}), late))
            .await
            .unwrap();
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["failed"]["object"]["name"], "miniflux", "{problem}");
        assert_eq!(replicas(&cluster).await, json!(3));
    }

    #[tokio::test]
    async fn upgrades_do_not_restore_removed_template_defaults() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let mut request = miniflux();
        let (status, preview) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/templates/preview",
            Some(&request["changes"][0]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{preview}");
        let key = "apps/v1/Deployment/miniflux";
        let mut object: Value =
            serde_saphyr::from_str(preview["objects"][key].as_str().unwrap()).unwrap();
        assert!(
            object["spec"]
                .as_object_mut()
                .unwrap()
                .remove("replicas")
                .is_some()
        );
        request["changes"][0]["edits"][key] = json!(serde_saphyr::to_string(&object).unwrap());
        plan_and_apply(&app, &request).await;
        for _ in 0..2 {
            let planned = plan_and_apply(&app, &upgrade(&[])).await;
            let deployment = planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["target"]["kind"] == "Deployment")
                .unwrap();
            let body = &deployment["write"]["body"];
            assert!(body["spec"].get("replicas").is_none(), "{body}");
            assert!(
                body["metadata"]["annotations"]["templates.zeabur.com/removed-fields"].is_string()
            );
        }
    }

    #[tokio::test]
    async fn template_json_patch_is_checked_before_writes() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let mut request = miniflux();
        let key = "apps/v1/Deployment/miniflux";
        for patch in [
            json!([{"op":"replace","path":"/metadata/name","value":"another"}]),
            json!([{"op":"test","path":"/metadata/name","value":"another"}]),
            json!([{"op":"remove","path":"/spec/absent"}]),
        ] {
            request["changes"][0]["edits"][key] = json!(patch.to_string());
            let (status, _) =
                send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        }
        request["changes"][0]["edits"][key] =
            json!(r#"[{"op":"replace","path":"/spec/replicas","value":3}]"#);
        plan_and_apply(&app, &request).await;
        assert_eq!(replicas(&cluster).await, json!(3));
    }

    #[tokio::test]
    async fn edited_template_keeps_the_persons_fields_and_checks_identity() {
        let cluster = cluster();
        serve_cloudnative_pg(&cluster);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let mut request = miniflux();
        let (status, preview) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/templates/preview",
            Some(&request["changes"][0]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{preview}");
        let key = "apps/v1/Deployment/miniflux";
        let mut object: Value =
            serde_saphyr::from_str(preview["objects"][key].as_str().unwrap()).unwrap();
        object["spec"]["replicas"] = json!(3);
        request["changes"][0]["edits"][key] = json!(serde_saphyr::to_string(&object).unwrap());
        let planned = plan_and_apply(&app, &request).await;
        assert_eq!(replicas(&cluster).await, json!(3));
        assert!(
            planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["write"]["body"]["spec"] == json!({"replicas":3})),
            "{planned}"
        );
        object["metadata"]["name"] = json!("other");
        request["changes"][0]["edits"][key] = json!(serde_saphyr::to_string(&object).unwrap());
        let (status, _) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn wordpress_edits_both_storage_classes_and_shows_admission_errors() {
        let cluster = cluster();
        cluster.update(|s| {
            for (kind, plural) in [
                ("MariaDB", "mariadbs"),
                ("Database", "databases"),
                ("User", "users"),
                ("Grant", "grants"),
            ] {
                s.served.push(ServedResource {
                    verbs: ["get", "create", "list", "patch"]
                        .map(str::to_owned)
                        .to_vec(),
                    ..ServedResource::readable("k8s.mariadb.com", "v1alpha1", plural, kind, true)
                });
            }
        });
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let mut form = json!({"op":"template","template":"wordpress","revision":revision("wordpress"),"domain":"blog.example.com","inputs":{"adminEmail":"admin@example.com"}});
        let (status, preview) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/templates/preview",
            Some(&form),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{preview}");
        for (key, path) in [
            ("v1/PersistentVolumeClaim/wordpress-data", "/spec"),
            ("k8s.mariadb.com/v1alpha1/MariaDB/mariadb", "/spec/storage"),
        ] {
            let mut object: Value =
                serde_saphyr::from_str(preview["objects"][key].as_str().unwrap()).unwrap();
            object.pointer_mut(path).unwrap()["storageClassName"] = json!("local-path");
            form["edits"][key] = json!(serde_saphyr::to_string(&object).unwrap());
        }
        let request = json!({"changes":[form]});
        cluster.update(|s| {
            s.admission_refusals.insert(
                "MariaDB/mariadb".to_owned(),
                Status::new(422, "Invalid", "This storage class is not allowed"),
            );
        });
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem
                .to_string()
                .contains("This storage class is not allowed"),
            "{problem}"
        );
        cluster.update(|s| s.admission_refusals.clear());
        let plan = plan_and_apply(&app, &request).await;
        for (kind, path) in [
            ("PersistentVolumeClaim", "/after/spec/storageClassName"),
            ("MariaDB", "/after/spec/storage/storageClassName"),
        ] {
            let object = plan["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["target"]["kind"] == kind)
                .unwrap();
            assert_eq!(object.pointer(path), Some(&json!("local-path")));
        }
    }
}
