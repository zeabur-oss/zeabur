//! The cluster's GitHub App against a fake GitHub on 127.0.0.1: an administrator makes it from
//! the manifest flow and no answer shows its private key, the flow belongs to whoever started it,
//! a grant writes Builder's grants and what each project may build, and a person who may not
//! read `builder-system` is told which read was refused.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use aws_lc_rs::encoding::AsDer as _;
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
    use axum::extract::{Path, State as Shared};
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use serde_json::{Value, json};
    use zeabur_api::Settings;
    use zeabur_api::settings::GitHubSettings;
    use zeabur_api::used::Used;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Secret};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{
        Cluster as _, Identity, NamespaceObjects, ResourceRef, WriteBody, WriteRequest,
    };
    use zeabur_telemetry::Feature;

    use crate::common::send;
    use crate::support::{TestApi, recorder, taken};

    const BASE: &str = "/api/v1/cluster/github-app";
    const CLIENT_ID: &str = "Iv23liexample";
    const WEBHOOK_SECRET: &str = "very-secret-webhook-secret";
    const INSTALLATION: i64 = 4242;

    struct Fake {
        pem: String,
        public: Vec<u8>,
        incomplete: AtomicBool,
        converted: AtomicBool,
        uninstalled: AtomicBool,
    }

    fn signed_by_the_app(fake: &Fake, headers: &HeaderMap) -> bool {
        let jwt = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or_default();
        let Some((input, signature)) = jwt.rsplit_once('.') else {
            return false;
        };
        let claims = input.split('.').nth(1).unwrap_or_default();
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap_or_default())
                .unwrap_or_default();
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &fake.public)
            .verify(
                input.as_bytes(),
                &URL_SAFE_NO_PAD.decode(signature).unwrap_or_default(),
            )
            .is_ok()
            && claims["iss"] == CLIENT_ID
    }

    fn installation() -> Value {
        json!({"id": INSTALLATION, "account": {"login": "acme", "type": "Organization"},
               "repository_selection": "selected",
               "html_url": "https://github.com/organizations/acme/settings/installations/4242"})
    }

    async fn list_installations(
        Shared(fake): Shared<Arc<Fake>>,
        headers: HeaderMap,
    ) -> (StatusCode, Json<Value>) {
        if !signed_by_the_app(&fake, &headers) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"message": "Bad JWT"})),
            );
        }
        if fake.uninstalled.load(Ordering::SeqCst) {
            return (StatusCode::OK, Json(json!([])));
        }
        (StatusCode::OK, Json(json!([installation()])))
    }

    /// GitHub's REST API as far as Zeabur uses it, at `http://127.0.0.1:<port>`.
    async fn github() -> (String, Arc<Fake>) {
        let key = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = STANDARD.encode(key.as_der().unwrap().as_ref());
        let fake = Arc::new(Fake {
            pem: format!("-----BEGIN PRIVATE KEY-----\n{der}\n-----END PRIVATE KEY-----\n"),
            public: key.public_key().as_ref().to_vec(),
            incomplete: AtomicBool::new(false),
            converted: AtomicBool::new(false),
            uninstalled: AtomicBool::new(false),
        });
        let router = Router::new()
            .route(
                "/app-manifests/{code}/conversions",
                post(
                    async |Shared(fake): Shared<Arc<Fake>>, Path(code): Path<String>| {
                        if code != "good-code" || fake.converted.swap(true, Ordering::SeqCst) {
                            return (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"})));
                        }
                        (
                            StatusCode::CREATED,
                            Json(
                                json!({"id": 99, "slug": "zeabur-shop", "client_id": CLIENT_ID,
                                "pem": fake.pem, "webhook_secret": WEBHOOK_SECRET,
                                "html_url": "https://github.com/apps/zeabur-shop",
                                "owner": {"login": "acme", "type": "Organization"}}),
                            ),
                        )
                    },
                ),
            )
            .route("/app/installations", get(list_installations))
            .route(
                "/app/installations/{id}",
                get(
                    async |Shared(fake): Shared<Arc<Fake>>, headers: HeaderMap| {
                        if !signed_by_the_app(&fake, &headers) {
                            return (
                                StatusCode::UNAUTHORIZED,
                                Json(json!({"message": "Bad JWT"})),
                            );
                        }
                        if fake.uninstalled.load(Ordering::SeqCst) {
                            return (StatusCode::NOT_FOUND, Json(json!({"message":"Not Found"})));
                        }
                        (StatusCode::OK, Json(installation()))
                    },
                ),
            )
            .route(
                "/app/installations/{id}/access_tokens",
                post(
                    async |Shared(fake): Shared<Arc<Fake>>,
                           headers: HeaderMap,
                           Json(body): Json<Value>| {
                        if !signed_by_the_app(&fake, &headers)
                            || body != json!({"permissions": {"metadata": "read"}})
                        {
                            return (StatusCode::FORBIDDEN, Json(json!({"message": "No"})));
                        }
                        (
                            StatusCode::CREATED,
                            Json(json!({"token": "ghs_metadata_only"})),
                        )
                    },
                ),
            )
            .route(
                "/installation/repositories",
                get(async |Shared(fake): Shared<Arc<Fake>>, headers: HeaderMap| {
                    if fake.incomplete.load(Ordering::SeqCst) {
                        let repositories = (0..100).map(|i| json!({"full_name":format!("acme/app-{i}"),"default_branch":"main","private":true})).collect::<Vec<_>>();
                        return (StatusCode::OK,Json(json!({"total_count":1001,"repositories":repositories})));
                    }
                    if headers.get("authorization").and_then(|v| v.to_str().ok())
                        != Some("Bearer ghs_metadata_only")
                    {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"message": "No"})));
                    }
                    (
                        StatusCode::OK,
                        Json(json!({"total_count": 2, "repositories": [
                            {"full_name": "acme/web", "default_branch": "main", "private": true},
                            {"full_name": "acme/api", "default_branch": "trunk", "private": true},
                        ]})),
                    )
                }),
            )
            .with_state(Arc::clone(&fake));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await });
        (format!("http://{address}"), fake)
    }

    fn namespace(name: &str) -> Namespace {
        serde_json::from_value(json!({"metadata": {"name": name, "uid": uid(name)}})).unwrap()
    }

    fn uid(name: &str) -> String {
        format!("uid-of-{name}")
    }

    /// The states of the installation's grant, by project.
    fn grants(found: &Value) -> Value {
        let grants = found["installations"][0]["grants"].as_array().unwrap();
        grants
            .iter()
            .map(|g| {
                (
                    g["namespace"].as_str().unwrap().to_owned(),
                    g["state"].clone(),
                )
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    async fn plan(app: &Router, namespaces: Value) -> (StatusCode, Value) {
        let body = json!({"installationId": INSTALLATION, "namespaces": namespaces});
        send(app, "POST", &format!("{BASE}/plan"), Some(&body)).await
    }

    /// Builder's grants, as someone left them.
    fn granted(cluster: &MemoryCluster, value: &str) {
        let grants = json!({"metadata": {"name": "github-app-installations",
            "namespace": "builder-system", "resourceVersion": "7"}, "data": {"4242": value}});
        cluster.update(|s| {
            let builder = s.objects.get_mut("builder-system").unwrap();
            builder.config_maps = vec![serde_json::from_value(grants).unwrap()];
        });
    }

    /// What the last write to Builder's grants puts in them.
    fn written(cluster: &MemoryCluster) -> Value {
        let body = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .rev()
                    .find(|w| w.target.name == "github-app-installations")
                    .map(|w| w.body.clone())
            })
            .flatten()
            .unwrap();
        let WriteBody::JsonPatch(operations) = body else {
            panic!("{body:?}")
        };
        operations.as_array().unwrap().last().unwrap()["value"].clone()
    }

    fn cluster() -> MemoryCluster {
        let names = ["builder-system", "shop", "blog"];
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec!["admins".to_owned()],
                ..Identity::default()
            },
            namespaces: names.iter().map(|n| namespace(n)).collect(),
            objects: names
                .iter()
                .map(|n| {
                    (
                        (*n).to_owned(),
                        NamespaceObjects {
                            namespace: (*n).to_owned(),
                            ..NamespaceObjects::default()
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
            ..State::default()
        })
    }

    async fn setup() -> (MemoryCluster, Router, Arc<Fake>) {
        setup_with(None).await
    }

    async fn setup_with(used: Option<Used>) -> (MemoryCluster, Router, Arc<Fake>) {
        let (api, fake) = github().await;
        let cluster = cluster();
        let settings = Settings {
            github: GitHubSettings {
                web_url: "https://github.com".to_owned(),
                api_url: api,
            },
            ..Settings::default()
        };
        let mut app = TestApi::new(&cluster).with_settings(settings);
        if let Some(used) = used {
            app = app.with_used(used);
        }
        (cluster, app.router(), fake)
    }

    async fn start(app: &Router) -> String {
        let request = json!({"name": "Zeabur shop", "redirectUrl":
            "https://zeabur.example.com/settings/github-app"});
        let (status, started) =
            send(app, "POST", &format!("{BASE}/manifest"), Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{started}");
        let form = started["formUrl"].as_str().unwrap().to_owned();
        assert!(
            form.starts_with("/cluster/github-app/continue?state="),
            "{form}"
        );
        form.split_once("state=").unwrap().1.to_owned()
    }

    async fn apply(app: &Router, planned: &Value) -> Value {
        let (status, done) = send(
            app,
            "POST",
            &format!("{BASE}/apply"),
            Some(&json!({"writes": planned["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{done}");
        done
    }

    async fn made(app: &Router, fake: &Fake) {
        let state = start(app).await;
        let state = form_urlencoded::parse(format!("s={state}").as_bytes())
            .next()
            .unwrap()
            .1
            .into_owned();
        let body = json!({"code": "good-code", "state": state});
        let (status, planned) = send(app, "POST", &format!("{BASE}/conversion"), Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let key_line = fake.pem.lines().nth(1).unwrap();
        assert!(!planned.to_string().contains(key_line), "{planned}");
        assert!(!planned.to_string().contains(WEBHOOK_SECRET), "{planned}");
        assert!(planned["expiresAt"].is_string(), "{planned}");
        apply(app, &planned).await;
    }

    #[tokio::test]
    async fn an_apply_refuses_a_secret_the_app_is_not_kept_in() {
        let (cluster, app, fake) = setup().await;
        made(&app, &fake).await;
        let (status, planned) = send(
            &app,
            "POST",
            &format!("{BASE}/plan"),
            Some(&json!({"installationId": INSTALLATION, "namespaces": ["shop"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert!(planned.get("expiresAt").is_none(), "{planned}");
        let mut writes = planned["writes"].clone();
        writes[0]["target"]["namespace"] = json!("shop");
        writes[0]["target"]["name"] = json!("github-app");
        writes[0]["target"]["kind"] = json!("Secret");
        writes[0]["target"]["plural"] = json!("secrets");
        let before = cluster.inspect(|s| s.writes.len());
        let (status, refused) = send(
            &app,
            "POST",
            &format!("{BASE}/apply"),
            Some(&json!({"writes": writes})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), before);
    }

    #[tokio::test]
    async fn an_admin_makes_the_app_and_no_answer_shows_its_key() {
        let (cluster, app, fake) = setup().await;
        made(&app, &fake).await;
        let values = cluster
            .inspect(|s| s.secret_values["builder-system/github-app"].clone())
            .unwrap();
        assert_eq!(values["client-id"], CLIENT_ID.as_bytes());
        assert_eq!(values["private-key"], fake.pem.as_bytes());
        assert_eq!(values["webhook-secret"], WEBHOOK_SECRET.as_bytes());

        let (status, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert!(!found.to_string().contains(fake.pem.lines().nth(1).unwrap()));
        assert_eq!(
            found["app"]["installUrl"],
            "https://github.com/apps/zeabur-shop/installations/new"
        );
        assert_eq!(found["installations"][0]["account"], "acme", "{found}");
        assert_eq!(found["canChange"], json!({"allowed": true}));
    }

    #[tokio::test]
    async fn making_the_app_again_replaces_its_secret() {
        let (cluster, app, fake) = setup().await;
        let old = json!({"apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": "github-app", "namespace": "builder-system"},
            "stringData": {"app-id": "1", "private-key": "old", "api-url": "https://old.example"}});
        cluster
            .write(&WriteRequest {
                target: ResourceRef::of::<Secret>().target("builder-system", "github-app"),
                body: WriteBody::Create(old),
                dry_run: false,
            })
            .await
            .unwrap();
        made(&app, &fake).await;
        let values = cluster
            .inspect(|s| s.secret_values["builder-system/github-app"].clone())
            .unwrap();
        assert_eq!(values["private-key"], fake.pem.as_bytes());
        assert_ne!(values["api-url"], b"https://old.example");
    }

    #[tokio::test]
    async fn the_form_sends_the_manifest_to_github() {
        let (_cluster, app, _fake) = setup().await;
        let state = start(&app).await;
        let (status, form) = send(&app, "GET", &format!("{BASE}/form?state={state}"), None).await;
        assert_eq!(status, StatusCode::OK, "{form}");
        let action = form["action"].as_str().unwrap();
        assert!(
            action.starts_with("https://github.com/settings/apps/new?state="),
            "{action}"
        );
        let manifest: Value = serde_json::from_str(form["manifest"].as_str().unwrap()).unwrap();
        assert_eq!(
            manifest["default_permissions"]["statuses"], "write",
            "{manifest}"
        );

        let (status, _) = send(&app, "GET", &format!("{BASE}/form?state=ghs1.forged"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn the_flow_belongs_to_whoever_started_it() {
        let (cluster, app, fake) = setup().await;
        let state = start(&app).await;
        let state = form_urlencoded::parse(format!("s={state}").as_bytes())
            .next()
            .unwrap()
            .1
            .into_owned();
        cluster.update(|s| s.identity.username = "mallory".to_owned());
        let body = json!({"code": "good-code", "state": state});
        let (status, refused) =
            send(&app, "POST", &format!("{BASE}/conversion"), Some(&body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert!(
            !fake.converted.load(Ordering::SeqCst),
            "the code is not spent"
        );
    }

    #[tokio::test]
    async fn a_forged_state_does_not_spend_the_code() {
        let (_cluster, app, fake) = setup().await;
        let body = json!({"code": "good-code", "state": "ghs1.forged"});
        let (status, refused) =
            send(&app, "POST", &format!("{BASE}/conversion"), Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert!(
            refused["detail"].as_str().unwrap().contains("Start again"),
            "{refused}"
        );
        assert!(
            !fake.converted.load(Ordering::SeqCst),
            "the code is not spent"
        );
    }

    #[tokio::test]
    async fn an_incomplete_repository_list_cannot_replace_a_grant() {
        let (_, app, fake) = setup().await;
        made(&app, &fake).await;
        fake.incomplete.store(true, Ordering::SeqCst);
        let body = json!({"installationId":INSTALLATION,"namespaces":["shop"]});
        let (status, result) = send(&app, "POST", &format!("{BASE}/plan"), Some(&body)).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(result.get("writes").is_none());
    }

    #[tokio::test]
    async fn a_grant_writes_builders_grants_and_what_each_project_may_build() {
        let (cluster, app, fake) = setup().await;
        made(&app, &fake).await;
        let (status, planned) = plan(&app, json!(["shop"])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        apply(&app, &planned).await;

        let (status, project) = send(&app, "GET", "/api/v1/projects/shop/github-app", None).await;
        assert_eq!(status, StatusCode::OK, "{project}");
        let installation = &project["installations"][0];
        assert_eq!(installation["account"], "acme");
        assert_eq!(
            installation["repositories"][0],
            json!({"fullName": "acme/api", "defaultBranch": "trunk", "private": true})
        );
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(grants(&found), json!({"shop": "granted"}));

        let (status, planned) = plan(&app, json!(["blog"])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert!(
            planned["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!("removesNamespaces")),
            "{planned}"
        );
        apply(&app, &planned).await;
        let (_, shop) = send(&app, "GET", "/api/v1/projects/shop/github-app", None).await;
        assert_eq!(shop["installations"], json!([]), "{shop}");
        let (_, blog) = send(&app, "GET", "/api/v1/projects/blog/github-app", None).await;
        assert_eq!(blog["installations"][0]["id"], INSTALLATION);
        assert_eq!(
            written(&cluster),
            json!({"4242": format!("blog/{}", uid("blog"))})
        );
    }

    #[tokio::test]
    async fn saving_the_same_projects_once_writes_their_uids() {
        let (cluster, app, fake) = setup().await;
        made(&app, &fake).await;
        granted(&cluster, "blog, shop, closed");
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(
            grants(&found),
            json!({"blog": "unsaved", "closed": "gone", "shop": "unsaved"})
        );

        let (status, planned) = plan(&app, json!(["blog", "shop"])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(planned["warnings"], json!([]), "{planned}");
        apply(&app, &planned).await;
        assert_eq!(
            written(&cluster),
            json!({"4242": format!("blog/{}, shop/{}", uid("blog"), uid("shop"))})
        );
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(
            grants(&found),
            json!({"blog": "granted", "shop": "granted"})
        );
    }

    #[tokio::test]
    async fn a_project_made_again_or_gone_is_not_granted_and_leaves_with_the_next_save() {
        let (cluster, app, fake) = setup().await;
        made(&app, &fake).await;
        granted(
            &cluster,
            &format!("shop/{}, blog/uid-before, closed/uid-closed", uid("shop")),
        );
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(
            grants(&found),
            json!({"blog": "recreated", "closed": "gone", "shop": "granted"})
        );

        let (status, planned) = plan(&app, json!(["shop"])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let places: Vec<_> = planned["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["target"]["namespace"].as_str().unwrap())
            .collect();
        assert_eq!(places, ["builder-system", "shop"], "{planned}");
        apply(&app, &planned).await;
        assert_eq!(
            written(&cluster),
            json!({"4242": format!("shop/{}", uid("shop"))})
        );

        let (status, refused) = plan(&app, json!(["closed", "shop"])).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert_eq!(
            refused["summary"]["key"], "problem.summary.githubGrantGone",
            "{refused}"
        );
    }

    #[tokio::test]
    async fn an_older_builder_is_updated_before_a_grant_is_saved() {
        let (cluster, app, fake) = setup().await;
        made(&app, &fake).await;
        granted(&cluster, "shop");
        let install = |labels: Value| {
            let deployment = json!({"metadata": {"name": "zeabur-builder",
                "namespace": "builder-system", "labels": labels}});
            cluster.update(|s| {
                s.objects
                    .entry("builder-system".to_owned())
                    .or_default()
                    .deployments = vec![serde_json::from_value(deployment).unwrap()];
            });
        };
        // A chart before 0.4.0 sets no version.
        install(json!({"app.kubernetes.io/name": "zeabur-builder"}));
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(
            found["builderUpdate"],
            json!({"needed": "0.4.0"}),
            "{found}"
        );
        assert_eq!(grants(&found), json!({"shop": "granted"}));
        let (status, refused) = plan(&app, json!(["shop"])).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(
            plan(&app, json!([])).await.0,
            StatusCode::OK,
            "taking it from every project works with any version"
        );

        install(json!({"app.kubernetes.io/version": "0.4.0"}));
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(found["builderUpdate"], Value::Null, "{found}");
        assert_eq!(grants(&found), json!({"shop": "unsaved"}));
        assert_eq!(plan(&app, json!(["shop"])).await.0, StatusCode::OK);

        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("deployments.apps".to_owned());
        });
        let (status, refused) = plan(&app, json!(["shop"])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["denied"]["resource"], "deployments", "{refused}");
        assert_eq!(plan(&app, json!([])).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn an_uninstalled_app_can_lose_projects_but_cannot_gain_them() {
        let (_, app, fake) = setup().await;
        made(&app, &fake).await;
        let plan = async |namespaces: Value| plan(&app, namespaces).await;
        let (_, initial) = plan(json!(["shop", "blog"])).await;
        apply(&app, &initial).await;
        fake.uninstalled.store(true, Ordering::SeqCst);
        let (_, found) = send(&app, "GET", BASE, None).await;
        let missing = &found["installations"][0];
        assert_eq!(missing["id"], INSTALLATION);
        assert_eq!(missing["missing"], true);
        assert_eq!(
            grants(&found),
            json!({"blog": "granted", "shop": "granted"})
        );

        let (status, partial) = plan(json!(["shop"])).await;
        assert_eq!(status, StatusCode::OK, "{partial}");
        apply(&app, &partial).await;
        let (_, blog) = send(&app, "GET", "/api/v1/projects/blog/github-app", None).await;
        assert_eq!(blog["installations"], json!([]));
        let (_, shop) = send(&app, "GET", "/api/v1/projects/shop/github-app", None).await;
        assert_eq!(shop["installations"][0]["id"], INSTALLATION);
        assert_ne!(plan(json!(["blog", "shop"])).await.0, StatusCode::OK);

        let (status, revoke) = plan(json!([])).await;
        assert_eq!(status, StatusCode::OK, "{revoke}");
        apply(&app, &revoke).await;
        let (_, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(found["installations"], json!([]));
        let (_, shop) = send(&app, "GET", "/api/v1/projects/shop/github-app", None).await;
        assert_eq!(shop["installations"], json!([]));
    }

    #[tokio::test]
    async fn someone_who_may_not_write_builder_system_cannot_start_the_flow() {
        let (cluster, app, _fake) = setup().await;
        cluster.update(|s| {
            s.forbidden_namespaces.insert("builder-system".to_owned());
        });
        let request = json!({"name": "Zeabur shop", "redirectUrl":
            "https://zeabur.example.com/settings/github-app"});
        let (status, refused) =
            send(&app, "POST", &format!("{BASE}/manifest"), Some(&request)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert!(refused.get("formUrl").is_none(), "{refused}");
    }

    /// Given a cluster without Zeabur Builder, when someone starts or ends making the App, then
    /// they are told so before GitHub makes it, and before GitHub's code is spent.
    #[tokio::test]
    async fn without_builder_the_app_is_not_made_and_its_code_not_spent() {
        let (cluster, app, fake) = setup().await;
        let state = form_urlencoded::parse(format!("s={}", start(&app).await).as_bytes())
            .next()
            .unwrap()
            .1
            .into_owned();
        cluster.update(|s| {
            s.namespaces
                .retain(|n| n.metadata.name.as_deref() == Some("shop"));
        });
        let request = json!({"name": "Zeabur shop", "redirectUrl":
            "https://zeabur.example.com/settings/github-app"});
        let code = json!({"code": "good-code", "state": state});
        for (path, body) in [("manifest", request), ("conversion", code)] {
            let (status, refused) =
                send(&app, "POST", &format!("{BASE}/{path}"), Some(&body)).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
            assert!(
                refused["detail"]
                    .as_str()
                    .unwrap()
                    .contains("Zeabur Builder")
            );
        }
        assert!(
            !fake.converted.load(Ordering::SeqCst),
            "the code is not spent"
        );
    }

    #[tokio::test]
    async fn someone_who_may_not_read_builder_system_is_told_which_read() {
        let (cluster, app, fake) = setup().await;
        made(&app, &fake).await;
        cluster.update(|s| {
            s.forbidden_namespaces.insert("builder-system".to_owned());
        });
        let (status, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{found}");
        assert!(found.get("app").is_none(), "{found}");
        let body = json!({"installationId": INSTALLATION, "namespaces": ["shop"]});
        let (status, refused) = send(&app, "POST", &format!("{BASE}/plan"), Some(&body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["denied"]["resource"], "secrets", "{refused}");
        assert_eq!(
            refused["denied"]["namespace"], "builder-system",
            "{refused}"
        );
    }

    #[tokio::test]
    async fn an_http_api_url_in_the_secret_is_refused_as_builder_does() {
        let (cluster, app, fake) = setup().await;
        made(&app, &fake).await;
        cluster.update(|s| {
            s.secret_values
                .get_mut("builder-system/github-app")
                .unwrap()
                .insert(
                    "api-url".to_owned(),
                    b"http://ghe.example.com/api/v3".to_vec(),
                );
        });
        let (status, found) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let problem = &found["installationsProblem"];
        assert_eq!(
            problem["detail"], "`api-url` must be an https URL",
            "{found}"
        );
        assert_eq!(
            problem["summary"]["key"], "problem.summary.githubApiUrl",
            "{found}"
        );
        let body = json!({"installationId": INSTALLATION, "namespaces": ["shop"]});
        let (status, refused) = send(&app, "POST", &format!("{BASE}/plan"), Some(&body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert_eq!(refused["detail"], "`api-url` must be an https URL");
        assert_eq!(refused["summary"]["key"], "problem.summary.githubApiUrl");
    }

    #[tokio::test]
    async fn making_the_app_is_sent_and_a_refused_grant_is_not() {
        let (used, seen) = recorder();
        let (cluster, app, fake) = setup_with(Some(used)).await;
        made(&app, &fake).await;
        assert_eq!(taken(&seen), [Feature::GithubAppConnected]);
        let (status, planned) = send(
            &app,
            "POST",
            &format!("{BASE}/plan"),
            Some(&json!({"installationId": INSTALLATION, "namespaces": ["shop"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        cluster.update(|s| {
            s.forbidden_namespaces.insert("builder-system".to_owned());
        });
        let (status, _) = send(
            &app,
            "POST",
            &format!("{BASE}/apply"),
            Some(&json!({"writes": planned["writes"]})),
        )
        .await;
        assert_ne!(status, StatusCode::OK);
        assert_eq!(taken(&seen), [Feature::GithubAppConnected]);
    }
}
