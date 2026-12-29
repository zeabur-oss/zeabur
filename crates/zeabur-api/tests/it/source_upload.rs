//! Uploading a folder for a `Build` in chunks: Zeabur pushes them to the registry as the artifact
//! Zeabur Builder reads, with the token of the `Build`'s upload Secret and only to the registry
//! an administrator set; nothing is pushed for a token the controller has not issued or for a
//! person who may not read the `Build`; naming the digest is a plan like any other write.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::body::Body;
    use axum::extract::{Request, State};
    use axum::http::{StatusCode, header};
    use axum::response::{IntoResponse as _, Response};
    use http_body_util::BodyExt as _;
    use serde_json::{Value, json};
    use sha2::{Digest as _, Sha256};
    use tower::ServiceExt as _;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State as ClusterState};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource};

    use crate::common::{app as plain_app, apply_body, plan_and_apply, send};
    use crate::support::{RegistryCatalog, TestApi};

    const TOKEN: &str = "registry-token-1";

    /// What a registry that takes pushes with one token keeps.
    #[derive(Clone, Default)]
    struct Registry {
        /// Takes the next chunk and loses the answer.
        loses_an_answer: bool,
        /// `OCI-Chunk-Min-Length`.
        least: Option<usize>,
        blobs: BTreeMap<String, Vec<u8>>,
        manifests: BTreeMap<String, Vec<u8>>,
        sessions: BTreeMap<String, Vec<u8>>,
        asked_with: Vec<String>,
    }

    impl Registry {
        /// As zot does: a chunk begins where the last one ended.
        fn take_chunk(&mut self, session: &str, range: &str, bytes: Vec<u8>) -> StatusCode {
            let (from, to) = range.split_once('-').unwrap();
            let (from, to): (usize, usize) = (from.parse().unwrap(), to.parse().unwrap());
            assert_eq!(to + 1 - from, bytes.len());
            match self.sessions.get_mut(session) {
                None => StatusCode::NOT_FOUND,
                Some(held) if held.len() != from => StatusCode::RANGE_NOT_SATISFIABLE,
                Some(held) => {
                    held.extend(bytes);
                    StatusCode::ACCEPTED
                }
            }
        }
    }

    type Shared = Arc<Mutex<Registry>>;

    fn heard(registry: &Shared) -> Vec<String> {
        registry.lock().unwrap().asked_with.clone()
    }

    fn digest(bytes: &[u8]) -> String {
        format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
    }

    #[expect(
        clippy::significant_drop_tightening,
        reason = "a test registry that answers inside its lock"
    )]
    async fn registry_call(State(registry): State<Shared>, request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let Ok(bytes) = body.collect().await else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let bytes = bytes.to_bytes().to_vec();
        let auth = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let mut registry = registry.lock().unwrap();
        registry.asked_with.push(auth.clone());
        if auth != format!("Bearer {TOKEN}") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let path = parts.uri.path().to_owned();
        let query = parts.uri.query().unwrap_or_default().to_owned();
        let wanted = form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == "digest")
            .map(|(_, v)| v.into_owned());
        let last = path.rsplit('/').next().unwrap().to_owned();
        let located = |session: &str| {
            let base = path.trim_end_matches('/');
            let base = base
                .strip_suffix(&last)
                .unwrap_or(base)
                .trim_end_matches('/');
            Response::builder()
                .status(StatusCode::ACCEPTED)
                .header(header::LOCATION, format!("{base}/{session}"))
                .body(Body::empty())
                .unwrap()
        };
        match parts.method.as_str() {
            "POST" => {
                let session = format!("session-{}", registry.asked_with.len());
                registry.sessions.insert(session.clone(), Vec::new());
                let mut answer = located(&format!("{session}?_state=a%3D%3D"));
                if let Some(least) = registry.least {
                    answer
                        .headers_mut()
                        .insert("oci-chunk-min-length", least.into());
                }
                answer
            }
            "PATCH" => {
                let range = parts.headers[header::CONTENT_RANGE].to_str().unwrap();
                let taken = registry.take_chunk(&last, range, bytes);
                if taken == StatusCode::ACCEPTED && std::mem::take(&mut registry.loses_an_answer) {
                    return Response::new(Body::from_stream(futures_util::stream::once(async {
                        Err::<bytes::Bytes, _>(std::io::Error::other("registry closed"))
                    })));
                }
                let mut answer = located(&last);
                *answer.status_mut() = taken;
                answer
            }
            "GET" => registry.sessions.get(&last).map_or_else(
                || StatusCode::NOT_FOUND.into_response(),
                |held| {
                    let range = format!("0-{}", held.len().saturating_sub(1));
                    let mut answer = located(&last);
                    *answer.status_mut() = StatusCode::NO_CONTENT;
                    answer
                        .headers_mut()
                        .insert(header::RANGE, range.parse().unwrap());
                    answer
                },
            ),
            "PUT" if path.contains("/manifests/") => {
                let digest = digest(&bytes);
                let manifest: Value = serde_json::from_slice(&bytes).unwrap();
                let layer = manifest["layers"][0]["digest"].as_str().unwrap();
                if !registry.blobs.contains_key(layer) {
                    return StatusCode::NOT_FOUND.into_response();
                }
                registry.manifests.insert(last, bytes);
                Response::builder()
                    .status(StatusCode::CREATED)
                    .header("docker-content-digest", digest)
                    .body(Body::empty())
                    .unwrap()
            }
            "PUT" => {
                let Some(mut data) = registry.sessions.remove(&last) else {
                    return StatusCode::NOT_FOUND.into_response();
                };
                data.extend(bytes);
                if wanted.as_deref() != Some(digest(&data).as_str()) {
                    return StatusCode::BAD_REQUEST.into_response();
                }
                registry.blobs.insert(digest(&data), data);
                StatusCode::CREATED.into_response()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    async fn serve_registry() -> (String, Shared) {
        let registry = Shared::default();
        let router = Router::new()
            .fallback(registry_call)
            .with_state(Arc::clone(&registry));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move { axum::serve(listener, router).await });
        (address, registry)
    }

    fn cluster(registry: &str, answered: &str) -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        let cluster = MemoryCluster::new(ClusterState {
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
            ..ClusterState::default()
        });
        let config = json!({"auths": {registry: {"registrytoken": TOKEN}}}).to_string();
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
                    "metadata": {"name": "site", "namespace": "shop", "resourceVersion": "7",
                        "generation": 1, "annotations": {"builder.zeabur.com/upload-token-request": answered}},
                    "spec": {"builderRef": "railpack", "source": {"type": "archive", "archive": {}}},
                    "status": {"uploadToken": {"request": answered, "secretName": "site-upload",
                        "expiresAt": "2099-01-01T00:00:00Z"}}
                }))
                .unwrap(),
            );
            s.secret_values.insert(
                "shop/site-upload".to_owned(),
                BTreeMap::from([
                    ("token".to_owned(), TOKEN.as_bytes().to_vec()),
                    (".dockerconfigjson".to_owned(), config.into_bytes()),
                ]),
            );
        });
        cluster
    }

    /// The API over `cluster`, with the build registry `registry`.
    fn app(cluster: &MemoryCluster, registry: &str) -> Router {
        let mut settings = zeabur_api::Settings::default();
        settings.builds.registry = Some(registry.to_owned());
        TestApi::new(cluster).with_settings(settings).router()
    }

    const SOURCE: &str = "/api/v1/projects/shop/builds/site/source";

    async fn ask(
        app: &Router,
        method: &str,
        uri: &str,
        kind: &str,
        body: Vec<u8>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, kind)
            .header(header::CONTENT_LENGTH, body.len())
            .body(Body::from(body))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn start(app: &Router, request: &str) -> (StatusCode, Value) {
        let uri = format!("{SOURCE}/uploads?request={request}");
        ask(app, "POST", &uri, "application/json", Vec::new()).await
    }

    async fn chunk(app: &Router, upload: &str, start: usize, bytes: &[u8]) -> (StatusCode, Value) {
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("request", "u1")
            .append_pair("upload", upload)
            .append_pair("start", &start.to_string())
            .finish();
        let uri = format!("{SOURCE}/uploads/chunk?{query}");
        ask(app, "PUT", &uri, "application/octet-stream", bytes.to_vec()).await
    }

    async fn complete(app: &Router, upload: &str, folder: &[u8]) -> (StatusCode, Value) {
        let body = json!({"request": "u1", "upload": upload, "digest": digest(folder),
                          "size": folder.len()});
        ask(
            app,
            "POST",
            SOURCE,
            "application/json",
            body.to_string().into_bytes(),
        )
        .await
    }

    fn upload_of(answer: &Value) -> String {
        answer["upload"].as_str().unwrap().to_owned()
    }

    /// Uploads `folder` as a client does. Returns the last answer, or the first that is no 200.
    async fn upload(app: &Router, folder: &[u8]) -> (StatusCode, Value) {
        let (status, answer) = start(app, "u1").await;
        if status != StatusCode::OK {
            return (status, answer);
        }
        let size = usize::try_from(answer["chunkSize"].as_u64().unwrap()).unwrap();
        let mut at = upload_of(&answer);
        for (index, bytes) in folder.chunks(size).enumerate() {
            let (status, answer) = chunk(app, &at, index * size, bytes).await;
            if status != StatusCode::OK {
                return (status, answer);
            }
            at = upload_of(&answer);
        }
        complete(app, &at, folder).await
    }

    /// Regclient's "retry" cases of `TestBlobPut` (`scheme/reg/blob_test.go`): the registry took a
    /// chunk, and its answer was lost.
    #[tokio::test]
    async fn a_chunk_sent_again_is_there_once() {
        let (address, registry) = serve_registry().await;
        let app = app(&cluster(&address, "u1"), &address);
        let (_, started) = start(&app, "u1").await;
        let first = upload_of(&started);
        registry.lock().unwrap().loses_an_answer = true;
        let (status, answer) = chunk(&app, &first, 0, b"one").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{answer}");
        let (status, answer) = chunk(&app, &first, 0, b"one").await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let (status, answer) = chunk(&app, &upload_of(&answer), 3, b"two").await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let last = upload_of(&answer);
        for _ in 0..2 {
            let (status, answer) = complete(&app, &last, b"onetwo").await;
            assert_eq!(status, StatusCode::OK, "{answer}");
        }
        assert_eq!(
            registry.lock().unwrap().blobs[&digest(b"onetwo")],
            b"onetwo"
        );
    }

    #[tokio::test]
    async fn a_missing_or_wrong_chunk_makes_no_artifact() {
        let (address, registry) = serve_registry().await;
        let app = app(&cluster(&address, "u1"), &address);
        let (_, started) = start(&app, "u1").await;
        let (status, answer) = chunk(&app, &upload_of(&started), 0, b"one").await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let at = upload_of(&answer);
        let (status, answer) = chunk(&app, &at, 6, b"three").await;
        assert_eq!(status, StatusCode::CONFLICT, "{answer}");
        let (status, answer) = complete(&app, &at, b"onetwothree").await;
        assert_eq!(status, StatusCode::CONFLICT, "{answer}");
        let (status, answer) = chunk(&app, "never-started", 0, b"one").await;
        assert_eq!(status, StatusCode::CONFLICT, "{answer}");
        let (status, answer) = complete(&app, "never-started", b"one").await;
        assert_eq!(status, StatusCode::CONFLICT, "{answer}");
        assert!(registry.lock().unwrap().manifests.is_empty());
    }

    /// `upload` comes back from the client. It must not lead the token to another repository, to a
    /// manifest or to another registry.
    #[tokio::test]
    async fn an_upload_that_zeabur_did_not_answer_reaches_no_registry() {
        let (address, registry) = serve_registry().await;
        let (elsewhere, other) = serve_registry().await;
        let app = app(&cluster(&address, "u1"), &address);
        for hostile in [
            String::new(),
            "..".to_owned(),
            "../../../../blog/site/source/blobs/uploads/1".to_owned(),
            "%2e%2e%2f1".to_owned(),
            "1/../../../manifests/latest".to_owned(),
            "1#".to_owned(),
            "1?digest=x#".to_owned(),
            "1\r\nhost: elsewhere".to_owned(),
            format!("//{elsewhere}/1"),
            format!("http://{elsewhere}/v2/shop/site/source/blobs/uploads/1"),
            format!("http://{address}/v2/blog/site/source/blobs/uploads/1"),
        ] {
            let (status, answer) = chunk(&app, &hostile, 0, b"one").await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{hostile} {answer}");
            let (status, answer) = complete(&app, &hostile, b"one").await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{hostile} {answer}");
        }
        assert_eq!(heard(&registry), Vec::<String>::new());
        assert_eq!(heard(&other), Vec::<String>::new());
    }

    #[tokio::test]
    async fn rights_lost_between_two_chunks_stop_the_upload() {
        let (address, registry) = serve_registry().await;
        let cluster = cluster(&address, "u1");
        let app = app(&cluster, &address);
        let (_, started) = start(&app, "u1").await;
        let (_, answer) = chunk(&app, &upload_of(&started), 0, b"one").await;
        let at = upload_of(&answer);
        let before = heard(&registry);
        cluster.update(|s| {
            s.forbidden_namespaces.insert("shop".to_owned());
        });
        let (status, answer) = chunk(&app, &at, 3, b"two").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
        let (status, answer) = complete(&app, &at, b"one").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
        assert_eq!(heard(&registry), before);
    }

    #[tokio::test]
    async fn the_registry_says_how_small_a_chunk_can_be() {
        const MIB: usize = 1024 * 1024;
        for (least, expected) in [
            (None, Some(5 * MIB)),
            (Some(MIB), Some(5 * MIB)),
            (Some(8 * MIB), Some(8 * MIB)),
            (Some(64 * MIB), None),
        ] {
            let (address, registry) = serve_registry().await;
            registry.lock().unwrap().least = least;
            let (status, answer) = start(&app(&cluster(&address, "u1"), &address), "u1").await;
            match expected {
                Some(size) => assert_eq!(answer["chunkSize"], size, "{answer}"),
                None => assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{answer}"),
            }
        }
    }

    /// The folder lands as one layer, byte for byte, in a manifest of the type Zeabur Builder
    /// reads, under a tag; the digest answered is the manifest's; the token of the Secret is the
    /// only credential the registry saw.
    #[tokio::test]
    async fn a_folder_is_pushed_as_the_artifact_builder_reads() {
        let (address, registry) = serve_registry().await;
        let app = app(&cluster(&address, "u1"), &address);
        let folder: Vec<u8> = (0..1_500_000_u32).flat_map(u32::to_le_bytes).collect();
        let (status, answer) = upload(&app, &folder).await;
        assert_eq!(status, StatusCode::OK, "{answer}");

        let registry = registry.lock().unwrap().clone();
        let tag = answer["tag"].as_str().unwrap();
        let manifest = registry.manifests.get(tag).expect("pushed under the tag");
        assert_eq!(answer["digest"], digest(manifest));
        let manifest: Value = serde_json::from_slice(manifest).unwrap();
        assert_eq!(
            manifest["artifactType"],
            "application/vnd.zeabur.source.v1+tar"
        );
        let layers = manifest["layers"].as_array().unwrap();
        assert_eq!(layers.len(), 1);
        assert_eq!(
            layers[0]["mediaType"],
            "application/vnd.oci.image.layer.v1.tar+gzip"
        );
        assert_eq!(layers[0]["size"], folder.len());
        assert_eq!(
            registry.blobs.get(layers[0]["digest"].as_str().unwrap()),
            Some(&folder)
        );
        assert_eq!(
            registry
                .blobs
                .get(manifest["config"]["digest"].as_str().unwrap())
                .map(Vec::as_slice),
            Some(&b"{}"[..])
        );
        assert!(
            registry
                .asked_with
                .iter()
                .all(|a| a == &format!("Bearer {TOKEN}")),
            "{:?}",
            registry.asked_with
        );
        assert!(!answer.to_string().contains(TOKEN));
    }

    /// A token the controller has not issued for this request, a body over the limit and a
    /// Build that follows Git push nothing.
    #[tokio::test]
    async fn nothing_is_pushed_without_an_issued_token_or_within_limits() {
        let (address, registry) = serve_registry().await;
        let cluster = cluster(&address, "u1");
        let app = app(&cluster, &address);
        let (status, _) = start(&app, "u2").await;
        assert_eq!(status, StatusCode::CONFLICT);
        let most = 256 * 1024 * 1024;
        let (status, _) = chunk(&app, "session-1", most - 1, b"ab").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = chunk(&app, "session-1", 0, &vec![1; 16 * 1024 * 1024 + 1]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        for (digest, size) in [(digest(b"a"), most + 1), ("latest".to_owned(), 1)] {
            let body = json!({"request": "u1", "upload": "session-1", "digest": digest,
                              "size": size});
            let body = body.to_string().into_bytes();
            let (status, _) = ask(&app, "POST", SOURCE, "application/json", body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }
        cluster.update(|s| {
            s.dynamic[0].data["spec"]["source"] =
                json!({"git": {"url": "https://example.com/a/b"}});
        });
        let (status, _) = upload(&app, &[1; 10]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(heard(&registry), Vec::<String>::new());
    }

    /// A person who may not read the project cannot push to it, and the registry hears nothing.
    #[tokio::test]
    async fn a_person_who_may_not_read_the_build_pushes_nothing() {
        let (address, registry) = serve_registry().await;
        let cluster = cluster(&address, "u1");
        cluster.update(|s| {
            s.forbidden_namespaces.insert("shop".to_owned());
        });
        let (status, _) = upload(&app(&cluster, &address), &[1; 10]).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(heard(&registry), Vec::<String>::new());
    }

    /// A registry that points the upload at another address never gets the token there.
    #[tokio::test]
    async fn the_token_goes_to_no_other_address() {
        let (elsewhere, other) = serve_registry().await;
        let redirecting = Router::new().fallback(move || {
            let elsewhere = elsewhere.clone();
            async move {
                Response::builder()
                    .status(StatusCode::ACCEPTED)
                    .header(
                        header::LOCATION,
                        format!("http://{elsewhere}/v2/x/blobs/uploads/1"),
                    )
                    .body(Body::empty())
                    .unwrap()
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move { axum::serve(listener, redirecting).await });
        let (status, _) = upload(&app(&cluster(&address, "u1"), &address), &[1; 10]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(heard(&other), Vec::<String>::new());
    }

    /// A registry with a CA of its own takes the push once the Secret that the catalog's
    /// `provides.registry.ca` names holds that CA; without it, or with another CA, Zeabur names
    /// the certificate it cannot trust.
    #[tokio::test]
    async fn the_published_ca_is_trusted_for_the_push() {
        let address = zeabur_test_support::tls::serve_answering(|target| {
            let done = target.contains("/manifests/") || target.contains("digest=");
            let (status, location) = if done {
                ("201 Created", String::new())
            } else {
                (
                    "202 Accepted",
                    "location: /v2/shop/site/source/blobs/uploads/s1\r\n".to_owned(),
                )
            };
            format!("HTTP/1.1 {status}\r\n{location}content-length: 0\r\nconnection: close\r\n\r\n")
        })
        .await;
        let registry = format!("https://{address}");
        let cluster = cluster(&registry, "u1");
        let mut settings = zeabur_api::Settings::default();
        settings.builds.registry = Some(registry.clone());
        let app = TestApi::new(&cluster)
            .with_settings(settings)
            .with_catalog(Arc::new(RegistryCatalog { host: registry }))
            .router();
        let with_ca = |ca: &str| {
            cluster.update(|s| {
                s.secret_values.insert(
                    "zot/zot-tls".to_owned(),
                    BTreeMap::from([("ca.crt".to_owned(), ca.as_bytes().to_vec())]),
                );
            });
        };

        let (status, answer) = upload(&app, &[1; 10]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{answer}");
        assert!(
            answer["detail"].as_str().unwrap().contains("UnknownIssuer"),
            "{answer}"
        );
        with_ca(zeabur_test_support::tls::ca_b());
        let (status, answer) = upload(&app, &[1; 10]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{answer}");

        with_ca(zeabur_test_support::tls::ca_a());
        let (status, answer) = upload(&app, &[1; 10]).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }

    /// The registry is the administrator's setting. A Secret that names another one, or one with a
    /// path and a query, gets a refusal that names both, and neither registry hears anything.
    #[tokio::test]
    async fn an_upload_goes_only_to_the_registry_that_is_set() {
        let (address, registry) = serve_registry().await;
        let (elsewhere, other) = serve_registry().await;
        for named in [
            elsewhere.clone(),
            format!("http://{elsewhere}"),
            format!("http://{elsewhere}/v2/other?query=up"),
        ] {
            let app = app(&cluster(&named, "u1"), &address);
            let (status, answer) = upload(&app, &[1; 10]).await;
            assert_eq!(status, StatusCode::CONFLICT, "{answer}");
            let detail = answer["detail"].as_str().unwrap();
            assert!(
                detail.contains(&named) && detail.contains(&address),
                "{detail}"
            );
        }
        assert_eq!(heard(&other), Vec::<String>::new());
        assert_eq!(heard(&registry), Vec::<String>::new());

        let named = cluster(&format!("http://{address}/v2/other?query=up"), "u1");
        let (status, answer) = upload(&app(&named, &address), &[1; 10]).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_ne!(heard(&registry), Vec::<String>::new());
    }

    /// In the cluster the setting is missing. On the person's computer Zeabur reads it from
    /// `zeabur-info`, so the answer names that ConfigMap.
    #[tokio::test]
    async fn without_a_registry_set_nothing_is_uploaded() {
        let (address, registry) = serve_registry().await;
        for (namespace, named) in [(Some("zeabur"), false), (None, true)] {
            let settings = zeabur_api::Settings {
                namespace: namespace.map(str::to_owned),
                ..zeabur_api::Settings::default()
            };
            let app = TestApi::new(&cluster(&address, "u1"))
                .with_settings(settings)
                .router();
            let (status, answer) = upload(&app, &[1; 10]).await;
            assert_eq!(status, StatusCode::CONFLICT, "{answer}");
            let detail = answer["detail"].as_str().unwrap();
            assert!(detail.contains("builds.registry"), "{detail}");
            assert_eq!(detail.contains("zeabur-info"), named, "{detail}");
        }
        assert_eq!(heard(&registry), Vec::<String>::new());
    }

    /// `upload_address` (the port-forward of `zeaburctl up` in local mode) takes the push in place
    /// of the registry's own address.
    #[tokio::test]
    async fn the_upload_address_takes_the_push() {
        let (forwarded, registry) = serve_registry().await;
        let mut settings = zeabur_api::Settings {
            upload_address: Some(format!("http://{forwarded}")),
            ..zeabur_api::Settings::default()
        };
        settings.builds.registry = Some("zot.zot.svc:5000".to_owned());
        let app = TestApi::new(&cluster("zot.zot.svc:5000", "u1"))
            .with_settings(settings)
            .router();
        let (status, answer) = upload(&app, &[1; 10]).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert!(heard(&registry).iter().any(|a| a.contains(TOKEN)));
    }

    #[tokio::test]
    async fn a_newer_request_stops_the_old_upload_even_before_builder_answers() {
        let cluster = cluster("zot.zot.svc:5000", "u1");
        let app = plain_app(&cluster);
        let changes = json!([{"op": "archiveDigest", "build": "site", "request": "u1",
                              "digest": digest(b"first")}]);
        let request = json!({"changes": changes});
        let path = "/api/v1/projects/shop/plan";
        let (status, planned) = send(&app, "POST", path, Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, answer) = plan_and_apply(
            &app,
            "shop",
            json!([{"op": "uploadToken", "build": "site", "request": "u2"}]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let (status, answer) = send(&app, "POST", path, Some(&request)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{answer}");
        let body = apply_body(&changes, &planned);
        let (status, answer) = send(&app, "POST", "/api/v1/projects/shop/apply", Some(&body)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    }

    /// Naming the pushed digest is a plan: the Build's `archive.digest` is patched, and a digest
    /// of another form is refused.
    #[tokio::test]
    async fn the_digest_is_named_by_a_plan() {
        let (address, _) = serve_registry().await;
        let cluster = cluster(&address, "u1");
        let app = app(&cluster, &address);
        let digest = format!("sha256:{}", "a".repeat(64));
        let (status, applied) = plan_and_apply(
            &app,
            "shop",
            json!([{"op": "archiveDigest", "build": "site", "request": "u1", "digest": digest}]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert!(
            writes
                .iter()
                .any(|w| format!("{:?}", w.body).contains(&digest)),
            "{writes:?}"
        );
        let (status, _) = plan_and_apply(
            &app,
            "shop",
            json!([{"op": "archiveDigest", "build": "site", "request": "u1", "digest": "latest"}]),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
