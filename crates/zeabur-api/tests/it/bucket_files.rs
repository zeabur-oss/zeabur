//! A bucket's files through Zeabur: browsing by folder, preview, download, uploads whole and in
//! parts, folders, renames and deletes, answers too long to read, uploads that do not end, all
//! against a gateway that takes only requests signed with the store's key, also when the
//! environment holds other AWS keys; the store's key in no answer; and the refusals of someone who
//! may not read the store's Secret or change the bucket. Zeabur on the person's computer reaches
//! the gateway through a port-forward, or names the right it lacks for one.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::body::{Body, Bytes};
    use axum::extract::{Path, RawQuery, State as Shared};
    use axum::http::{HeaderMap, Method, Request, StatusCode};
    use axum::response::{IntoResponse as _, Response};
    use http_body_util::BodyExt as _;
    use md5::{Digest as _, Md5};
    use serde_json::{Value, json};
    use tower::ServiceExt as _;
    use zeabur_api::access::SingleCluster;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, ServedResource};

    const ACCESS: &str = "ZK4Q8N2M7RXW";
    const SECRET: &str = "s3-secret-that-stays-on-the-server";
    const BASE: &str = "/api/v1/projects/lab/object-storage/files/buckets/uploads";

    /// What the fake gateway holds: objects by key with their type, and open uploads' parts.
    #[derive(Default)]
    struct Gateway {
        objects: BTreeMap<String, (Vec<u8>, String)>,
        uploads: BTreeMap<String, BTreeMap<u16, Vec<u8>>>,
        /// The tag of each file that was made from parts.
        joined: BTreeMap<Vec<u8>, String>,
        unsigned: usize,
        /// Copies, then breaks off the answer to `CopyObject` halfway.
        broken_copy: bool,
        /// How the next completions go wrong.
        completions: std::collections::VecDeque<Reply>,
        /// The uploads completed. `SeaweedFS` answers a second completion as the first.
        completed: std::collections::BTreeSet<String>,
        copy_reply: Option<&'static str>,
        /// Answers `HeadObject` with a 503.
        broken_head: bool,
        /// Answers a listing with this status and a body longer than `MAX_ANSWER`.
        oversized_listing: Option<StatusCode>,
        /// The uploads aborted.
        aborted: Vec<String>,
        /// The `Host` of each request.
        hosts: std::collections::BTreeSet<String>,
        /// Once a request of this method is answered, another client writes these bytes to this
        /// key.
        meanwhile: Option<(Method, &'static str, &'static [u8])>,
        /// Answers each request of this method with this status and body.
        refuses: Option<(Method, StatusCode, &'static str)>,
        /// The most keys a listing answers at once.
        page: Option<usize>,
        /// The folders whose files were deleted. As `SeaweedFS`, the gateway lists one until its
        /// own key is deleted while nothing is in it.
        emptied: std::collections::BTreeSet<String>,
    }

    impl Gateway {
        fn delete(&mut self, key: &str) {
            self.objects.remove(key);
            if key.ends_with('/') {
                let within = |k: &String| k != key && k.starts_with(key);
                if !self.objects.keys().any(within) && !self.emptied.iter().any(within) {
                    self.emptied.remove(key);
                }
                return;
            }
            let folders = key
                .match_indices('/')
                .map(|(i, _)| key.split_at(i + 1).0.to_owned());
            self.emptied.extend(folders);
        }

        fn tag(&self, bytes: &[u8]) -> String {
            self.joined
                .get(bytes)
                .cloned()
                .unwrap_or_else(|| tag_of(bytes))
        }
    }

    /// How the gateway answers a completion that goes wrong.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Reply {
        /// It assembles nothing and answers this.
        Text(&'static str),
        /// It assembles the parts, and the answer is lost.
        Lost,
    }

    const SLOW_DOWN: &str = "<Error><Code>SlowDown</Code>\
        <Message>Please reduce your request rate.</Message></Error>";

    type Held = Arc<Mutex<Gateway>>;

    fn query_of(query: Option<&str>) -> BTreeMap<String, String> {
        form_urlencoded::parse(query.unwrap_or_default().as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    fn xml(text: String) -> Response {
        ([("content-type", "application/xml")], text).into_response()
    }

    fn escape(text: &str) -> String {
        text.replace('&', "&amp;").replace('<', "&lt;")
    }

    /// The text of each `<Key>` in `body`.
    fn keys_in(body: &str) -> Vec<String> {
        body.split("<Key>")
            .skip(1)
            .filter_map(|part| part.split_once("</Key>"))
            .map(|(key, _)| key.replace("&lt;", "<").replace("&amp;", "&"))
            .collect()
    }

    /// The text of each `<ETag>` in `body`.
    fn tags_in(body: &str) -> Vec<String> {
        body.split("<ETag>")
            .skip(1)
            .filter_map(|part| part.split_once("</ETag>"))
            .map(|(tag, _)| tag.replace("&quot;", "\""))
            .collect()
    }

    async fn gateway(
        Shared(held): Shared<Held>,
        method: Method,
        Path(path): Path<String>,
        RawQuery(raw): RawQuery,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        let response = answer(
            &held,
            method.clone(),
            &path,
            raw.as_deref(),
            &headers,
            &body,
        );
        let meanwhile = {
            let mut held = held.lock().unwrap();
            held.meanwhile.take_if(|(after, ..)| *after == method)
        };
        if let Some((_, key, bytes)) = meanwhile {
            let object = (bytes.to_vec(), "text/plain".to_owned());
            held.lock().unwrap().objects.insert(key.to_owned(), object);
        }
        if let Some(host) = headers.get("host").and_then(|h| h.to_str().ok()) {
            held.lock().unwrap().hosts.insert(host.to_owned());
        }
        response
    }

    fn tag_of(bytes: &[u8]) -> String {
        format!("\"{}\"", hex::encode(Md5::digest(bytes)))
    }

    /// The tag of an object made of `parts`.
    fn joined_tag(parts: &BTreeMap<u16, Vec<u8>>) -> String {
        let all: Vec<u8> = parts.values().flat_map(Md5::digest).collect();
        format!("\"{}-{}\"", hex::encode(Md5::digest(all)), parts.len())
    }

    /// Whether `object`, at the key a request writes or deletes, passes the request's conditions.
    fn holds(headers: &HeaderMap, object: Option<&(Vec<u8>, String)>) -> bool {
        let wanted = headers.get("if-match").map(|v| v.to_str().unwrap());
        let new = headers.get("if-none-match").is_some_and(|v| v == "*");
        let tag = object.map(|(bytes, _)| tag_of(bytes));
        !(new && object.is_some()) && (wanted.is_none() || tag.as_deref() == wanted)
    }

    fn error(status: StatusCode, code: &str) -> Response {
        let body = format!("<Error><Code>{code}</Code></Error>");
        (status, body).into_response()
    }

    /// Plays a path-style S3 gateway for bucket `uploads`, refusing a request that does not carry
    /// a signature by `ACCESS`.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the gateway holds its objects for the whole request"
    )]
    fn answer(
        held: &Held,
        method: Method,
        path: &str,
        raw: Option<&str>,
        headers: &HeaderMap,
        body: &Bytes,
    ) -> Response {
        let query = query_of(raw);
        let signed = query.get("X-Amz-Algorithm").map(String::as_str) == Some("AWS4-HMAC-SHA256")
            && query
                .get("X-Amz-Credential")
                .is_some_and(|c| c.starts_with(&format!("{ACCESS}/")))
            && query.contains_key("X-Amz-Signature")
            && !raw.unwrap_or_default().contains(SECRET);
        if !signed {
            held.lock().unwrap().unsigned += 1;
            return error(StatusCode::FORBIDDEN, "AccessDenied");
        }
        let (bucket, key) = path.split_once('/').unwrap_or((path, ""));
        assert_eq!(bucket, "uploads");
        let mut held = held.lock().unwrap();
        if let Some((_, status, text)) = held.refuses.as_ref().filter(|(m, ..)| *m == method) {
            return (*status, *text).into_response();
        }
        let aborts = method == Method::DELETE;
        if !holds(headers, held.objects.get(key)) {
            return error(StatusCode::PRECONDITION_FAILED, "PreconditionFailed");
        }
        match (method, key) {
            (Method::GET, "") => held.oversized_listing.map_or_else(
                || xml(list(&held, &query)),
                |status| (status, oversized(status)).into_response(),
            ),
            (Method::POST, "") if query.contains_key("delete") => {
                assert!(headers.contains_key("content-md5"));
                for key in keys_in(&String::from_utf8_lossy(body)) {
                    held.delete(&key);
                }
                xml("<DeleteResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"></DeleteResult>".to_owned())
            }
            (Method::POST | Method::PUT | Method::DELETE, key)
                if query.contains_key("uploads") || query.contains_key("uploadId") =>
            {
                multipart(&mut held, aborts, key, &query, body)
            }
            (Method::PUT, key) => {
                if let Some(source) = headers.get("x-amz-copy-source") {
                    let source = source
                        .to_str()
                        .unwrap()
                        .trim_start_matches('/')
                        .trim_start_matches("uploads/");
                    let source = form_urlencoded::parse(format!("k={source}").as_bytes())
                        .next()
                        .unwrap()
                        .1
                        .into_owned();
                    if let Some(reply) = held.copy_reply {
                        return xml(reply.to_owned());
                    }
                    let object = held.objects[&source].clone();
                    held.objects.insert(key.to_owned(), object);
                    if held.broken_copy {
                        use futures_util::StreamExt as _;
                        // The status and the first bytes go out before the connection drops.
                        let half = futures_util::stream::once(async {
                            Ok::<_, std::io::Error>(Bytes::from_static(b"<CopyObjectRes"))
                        })
                        .chain(futures_util::stream::once(async {
                            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                            Err(std::io::Error::other("the gateway went away"))
                        }));
                        return Body::from_stream(half).into_response();
                    }
                    return xml(
                        "<?xml version='1.0'?>\n<s:CopyObjectResult xmlns:s='http://s3.amazonaws.com/doc/2006-03-01/'><s:ETag>&quot;x&quot;</s:ETag></s:CopyObjectResult>".to_owned()
                    );
                }
                let kind = headers
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("binary/octet-stream")
                    .to_owned();
                held.objects.insert(key.to_owned(), (body.to_vec(), kind));
                ([("etag", "\"x\"")], "").into_response()
            }
            (Method::HEAD, _) if held.broken_head => {
                StatusCode::SERVICE_UNAVAILABLE.into_response()
            }
            (Method::GET | Method::HEAD, key) => match held.objects.get(key) {
                Some((bytes, kind)) => (
                    [("content-type", kind.clone()), ("etag", held.tag(bytes))],
                    bytes.clone(),
                )
                    .into_response(),
                None => error(StatusCode::NOT_FOUND, "NoSuchKey"),
            },
            (Method::DELETE, key) => {
                held.delete(key);
                StatusCode::NO_CONTENT.into_response()
            }
            _ => StatusCode::NOT_IMPLEMENTED.into_response(),
        }
    }

    /// A listing or an error one byte longer than `MAX_ANSWER`.
    fn oversized(status: StatusCode) -> String {
        let fill = " ".repeat(zeabur_api::cluster::s3::MAX_ANSWER);
        if status.is_success() {
            format!(
                "<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{fill}</ListBucketResult>"
            )
        } else {
            format!("<Error><Code>InternalError</Code><Message>{fill}</Message></Error>")
        }
    }

    fn no_such_upload() -> Response {
        (
            StatusCode::NOT_FOUND,
            "<Error><Code>NoSuchUpload</Code></Error>",
        )
            .into_response()
    }

    /// A `ListObjectsV2` answer, grouped by `/` when the query asks for it.
    fn list(held: &Gateway, query: &BTreeMap<String, String>) -> String {
        let prefix = query.get("prefix").cloned().unwrap_or_default();
        let delimiter = query.contains_key("delimiter");
        let mut contents = String::new();
        let mut folders = std::collections::BTreeSet::new();
        let mut next = String::new();
        // The token is the first key of the next page.
        let first = query.get("continuation-token").unwrap_or(&prefix);
        for (i, (key, (bytes, _))) in held.objects.range(first.clone()..).enumerate() {
            let Some(rest) = key.strip_prefix(&prefix) else {
                break;
            };
            if held.page == Some(i) {
                next = format!(
                    "<NextContinuationToken>{}</NextContinuationToken>",
                    escape(key)
                );
                break;
            }
            match rest.split_once('/').filter(|_| delimiter) {
                Some((folder, _)) => {
                    folders.insert(format!("{prefix}{folder}/"));
                }
                None => {
                    let _ignored = write!(
                        contents,
                        "<Contents><Key>{}</Key><Size>{}</Size>\
                         <LastModified>2026-11-28T01:02:03.000Z</LastModified></Contents>",
                        escape(key),
                        bytes.len()
                    );
                }
            }
        }
        if delimiter {
            let emptied = held.emptied.iter().filter_map(|f| f.strip_prefix(&prefix));
            folders.extend(
                emptied
                    .filter_map(|rest| rest.split_once('/'))
                    .map(|(folder, _)| format!("{prefix}{folder}/")),
            );
        }
        let folders = folders.iter().fold(String::new(), |mut out, f| {
            let _ignored = write!(
                out,
                "<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>",
                escape(f)
            );
            out
        });
        format!(
            "<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Prefix>{}</Prefix>{contents}{folders}\
             <IsTruncated>{}</IsTruncated>{next}</ListBucketResult>",
            escape(&prefix),
            !next.is_empty()
        )
    }

    /// Starts an upload, takes a part, completes an upload from its parts, or aborts it.
    fn multipart(
        held: &mut Gateway,
        aborts: bool,
        key: &str,
        query: &BTreeMap<String, String>,
        body: &[u8],
    ) -> Response {
        if query.contains_key("uploads") {
            let over = held.completed.len() + held.aborted.len();
            let id = format!("upload-{}", held.uploads.len() + over + 1);
            held.uploads.insert(id.clone(), BTreeMap::new());
            return xml(format!(
                "<InitiateMultipartUploadResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Key>{key}</Key><UploadId>{id}</UploadId>\
                 </InitiateMultipartUploadResult>"
            ));
        }
        let id = &query["uploadId"];
        if aborts {
            if held.uploads.remove(id).is_none() {
                return no_such_upload();
            }
            held.aborted.push(id.clone());
            return StatusCode::NO_CONTENT.into_response();
        }
        if let Some(number) = query.get("partNumber") {
            let number: u16 = number.parse().unwrap();
            let Some(parts) = held.uploads.get_mut(id) else {
                return no_such_upload();
            };
            parts.insert(number, body.to_vec());
            return ([("etag", tag_of(body))], "").into_response();
        }
        let reply = held.completions.pop_front();
        if let Some(Reply::Text(text)) = reply {
            return xml(text.to_owned());
        }
        if let Some(parts) = held.uploads.get(id) {
            let text = String::from_utf8_lossy(body);
            let wanted: Vec<_> = tags_in(&text);
            let held_tags: Vec<_> = parts.values().map(|part| tag_of(part)).collect();
            if wanted != held_tags || !parts.keys().map(|n| usize::from(*n)).eq(1..=parts.len()) {
                return error(StatusCode::BAD_REQUEST, "InvalidPart");
            }
            let parts = held.uploads.remove(id).unwrap();
            let tag = joined_tag(&parts);
            let bytes: Vec<u8> = parts.into_values().flatten().collect();
            held.joined.insert(bytes.clone(), tag);
            held.objects.insert(
                key.to_owned(),
                (bytes, "application/octet-stream".to_owned()),
            );
            held.completed.insert(id.clone());
        } else if !held.completed.contains(id) {
            return no_such_upload();
        }
        if reply == Some(Reply::Lost) {
            return Body::from_stream(futures_util::stream::once(async {
                Err::<Bytes, _>(std::io::Error::other("lost reply"))
            }))
            .into_response();
        }
        xml(
            "  <CompleteMultipartUploadResult xmlns='http://s3.amazonaws.com/doc/2006-03-01/'><ETag>&quot;x&quot;</ETag></CompleteMultipartUploadResult>"
                .to_owned(),
        )
    }

    async fn serve(held: Held) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = Router::new()
            .route("/{*path}", axum::routing::any(gateway))
            // A part of an upload is larger than axum's default limit.
            .layer(axum::extract::DefaultBodyLimit::disable())
            .with_state(held);
        tokio::spawn(async move { axum::serve(listener, app).await });
        format!("http://127.0.0.1:{port}")
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn store() -> MemoryCluster {
        let served = [
            ("seaweeds", "Seaweed"),
            ("buckets", "Bucket"),
            ("s3credentials", "S3Credentials"),
            ("s3policybindings", "S3PolicyBinding"),
        ]
        .into_iter()
        .map(|(resource, kind)| {
            ServedResource::readable("seaweed.seaweedfs.com", "v1", resource, kind, true)
        })
        .collect();
        let cluster = MemoryCluster::new(State {
            served,
            dynamic: vec![
                object(json!({
                    "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Seaweed",
                    "metadata": {"name": "files", "namespace": "lab"},
                    "spec": {"s3": {"replicas": 1}}
                })),
                object(json!({
                    "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "S3Credentials",
                    "metadata": {"name": "files-app", "namespace": "lab"},
                    "spec": {"seaweedRef": {"name": "files"}, "identityRef": {"name": "files-app"}},
                    "status": {"phase": "Ready", "accessKey": ACCESS}
                })),
                object(json!({
                    "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Bucket",
                    "metadata": {"name": "uploads", "namespace": "lab"},
                    "spec": {"clusterRef": {"name": "files"}},
                    "status": {"phase": "Ready", "bucketName": "uploads"}
                })),
            ],
            ..State::default()
        });
        cluster.update(|s| {
            s.secret_values.insert(
                "lab/files-app".to_owned(),
                [
                    ("accessKey".to_owned(), ACCESS.as_bytes().to_vec()),
                    ("secretKey".to_owned(), SECRET.as_bytes().to_vec()),
                ]
                .into(),
            );
        });
        cluster
    }

    fn app(cluster: &MemoryCluster) -> Router {
        zeabur_api::router(Arc::new(SingleCluster(Arc::new(cluster.clone()))))
    }

    /// [`store`] with the Service `files-s3` and what its `EndpointSlice` says about its backend.
    /// A port-forward to `files-s3-0` reaches `gateway`.
    fn store_behind(gateway: &str, spec: &Value, endpoint: &Value) -> MemoryCluster {
        let cluster = store();
        let address = gateway.strip_prefix("http://").unwrap().parse().unwrap();
        cluster.update(|s| {
            s.objects.insert(
                "lab".to_owned(),
                zeabur_kube::NamespaceObjects {
                    namespace: "lab".to_owned(),
                    services: vec![
                        serde_json::from_value(json!({
                            "metadata": {"name": "files-s3", "namespace": "lab"}, "spec": spec
                        }))
                        .unwrap(),
                    ],
                    ..zeabur_kube::NamespaceObjects::default()
                },
            );
            if !endpoint.is_null() {
                s.dynamic.push(object(json!({
                    "apiVersion": "discovery.k8s.io/v1", "kind": "EndpointSlice",
                    "metadata": {"name": "files-s3-x", "namespace": "lab",
                                 "labels": {"kubernetes.io/service-name": "files-s3"}},
                    "addressType": "IPv4",
                    "ports": [{"name": "s3", "port": 8333}],
                    "endpoints": [endpoint]
                })));
            }
            s.forwards.insert("lab/files-s3-0:8333".to_owned(), address);
        });
        cluster
    }

    /// The store whose gateway answers at `gateway`.
    fn store_at(gateway: &str) -> MemoryCluster {
        store_behind(
            gateway,
            &json!({"selector": {"app": "files-s3"}, "ports": [{"name": "s3", "port": 8333}]}),
            &json!({"addresses": ["10.0.0.9"], "conditions": {"ready": true},
                    "targetRef": {"kind": "Pod", "name": "files-s3-0"}}),
        )
    }

    /// The status, headers and body of one request; the body never holds the store's keys.
    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        body: Body,
        headers: &[(&str, &str)],
    ) -> (StatusCode, HeaderMap, Bytes) {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(SECRET),
            "{uri} answered the secret key: {text}"
        );
        for value in headers.values() {
            assert!(
                !value.to_str().unwrap_or_default().contains(SECRET),
                "{uri}"
            );
        }
        (status, headers, bytes)
    }

    async fn json_of(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let (status, _, bytes) = call(
            app,
            method,
            uri,
            body.map_or_else(Body::empty, |b| Body::from(b.to_string())),
            &[("content-type", "application/json")],
        )
        .await;
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn put(app: &Router, uri: &str, bytes: &'static [u8], kind: &str) -> (StatusCode, Bytes) {
        let length = bytes.len().to_string();
        let (status, _, body) = call(
            app,
            "PUT",
            uri,
            Body::from(bytes),
            &[("content-length", &length), ("content-type", kind)],
        )
        .await;
        (status, body)
    }

    /// The gateway and the API over it, with `docs/readme.txt`, `docs/img/a.png`,
    /// `top & more.bin` and the folder `empty/` uploaded through Zeabur.
    async fn filled() -> (Held, Router) {
        let held = Held::default();
        let endpoint = serve(Arc::clone(&held)).await;
        let app = app(&store_at(&endpoint));
        let (status, body) = put(
            &app,
            &format!("{BASE}/object?key=docs/readme.txt"),
            b"hello",
            "text/plain",
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");
        let (status, _) = put(
            &app,
            &format!("{BASE}/object?key=docs/img/a.png"),
            b"\x89PNG",
            "image/png",
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = put(
            &app,
            &format!("{BASE}/object?key=top%20%26%20more.bin"),
            b"\0\x01",
            "application/x-thing",
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, made) = json_of(
            &app,
            "POST",
            &format!("{BASE}/folders"),
            Some(json!({"prefix": "empty/"})),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{made}");
        (held, app)
    }

    #[tokio::test]
    async fn files_prefers_the_unbound_store_key() {
        let cluster = store_at(&serve(Held::default()).await);
        cluster.update(|s| {
            let key = s.secret_values.remove("lab/files-app").unwrap();
            s.secret_values.insert("lab/files-owner".into(),key);
            s.dynamic.retain(|o| o.metadata.name.as_deref() != Some("files-app"));
            for name in ["files-cdn","files-owner"] {
                s.dynamic.push(object(json!({
                    "apiVersion":"seaweed.seaweedfs.com/v1","kind":"S3Credentials",
                    "metadata":{"name":name,"namespace":"lab"},
                    "spec":{"seaweedRef":{"name":"files"},"identityRef":{"name":name}},
                    "status":{"phase":"Ready","accessKey":ACCESS}
                })));
            }
            s.dynamic.push(object(json!({
                "apiVersion":"seaweed.seaweedfs.com/v1","kind":"S3PolicyBinding",
                "metadata":{"name":"files-cdn","namespace":"lab"},
                "spec":{"seaweedRef":{"name":"files"},"policyRef":{"name":"files-cdn"},"subjects":[{"name":"files-cdn"}]}
            })));
        });
        let app = app(&cluster);
        let (status, body) = json_of(&app, "GET", &format!("{BASE}/objects"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn a_person_browses_and_previews_a_bucket_without_the_key() {
        let (held, app) = filled().await;
        let (status, top) = json_of(&app, "GET", &format!("{BASE}/objects"), None).await;
        assert_eq!(status, StatusCode::OK, "{top}");
        assert_eq!(top["folders"], json!(["docs/", "empty/"]));
        assert_eq!(top["objects"][0]["key"], "top & more.bin");
        assert_eq!(top["objects"][0]["size"], 2);
        let (_, docs) = json_of(&app, "GET", &format!("{BASE}/objects?prefix=docs/"), None).await;
        assert_eq!(docs["folders"], json!(["docs/img/"]));
        assert_eq!(docs["objects"][0]["key"], "docs/readme.txt");
        let (_, empty) = json_of(&app, "GET", &format!("{BASE}/objects?prefix=empty/"), None).await;
        assert_eq!(
            empty["objects"],
            json!([]),
            "the folder's own object is not listed"
        );

        let (_, text) = json_of(
            &app,
            "GET",
            &format!("{BASE}/object/preview?key=docs/readme.txt"),
            None,
        )
        .await;
        assert_eq!(
            (text["text"].as_str(), text["size"].as_u64()),
            (Some("hello"), Some(5))
        );
        let (_, image) = json_of(
            &app,
            "GET",
            &format!("{BASE}/object/preview?key=docs/img/a.png"),
            None,
        )
        .await;
        assert_eq!(
            (image["image"].as_bool(), image.get("text")),
            (Some(true), None)
        );
        let (_, binary) = json_of(
            &app,
            "GET",
            &format!("{BASE}/object/preview?key=top%20%26%20more.bin"),
            None,
        )
        .await;
        assert_eq!(
            (binary["image"].as_bool(), binary.get("text")),
            (Some(false), None)
        );

        let (status, headers, bytes) = call(
            &app,
            "GET",
            &format!("{BASE}/object?key=docs/readme.txt"),
            Body::empty(),
            &[],
        )
        .await;
        assert_eq!((status, &bytes[..]), (StatusCode::OK, &b"hello"[..]));
        assert_eq!(headers["content-type"], "application/octet-stream");
        assert!(
            headers["content-disposition"]
                .to_str()
                .unwrap()
                .contains("readme.txt")
        );
        assert_eq!(headers["x-content-type-options"], "nosniff");
        let (_, headers, _) = call(
            &app,
            "GET",
            &format!("{BASE}/object?key=docs/img/a.png&inline=true"),
            Body::empty(),
            &[],
        )
        .await;
        assert_eq!(
            (
                headers["content-type"].to_str().unwrap(),
                headers["content-disposition"].to_str().unwrap()
            ),
            ("image/png", "inline")
        );
        let (_, headers, _) = call(
            &app,
            "GET",
            &format!("{BASE}/object?key=docs/readme.txt&inline=true"),
            Body::empty(),
            &[],
        )
        .await;
        assert_eq!(
            headers["content-type"], "application/octet-stream",
            "only images are shown inline"
        );

        assert_eq!(held.lock().unwrap().unsigned, 0);
    }

    #[tokio::test]
    async fn a_person_renames_one_object_and_deletes_a_folder() {
        let (held, app) = filled().await;
        let (status, moved) = json_of(
            &app,
            "POST",
            &format!("{BASE}/moves"),
            Some(json!({"from": "docs/readme.txt", "to": "docs/README.md"})),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{moved}");
        let (status, taken) = json_of(
            &app,
            "POST",
            &format!("{BASE}/moves"),
            Some(json!({"from": "docs/README.md", "to": "docs/img/a.png"})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{taken}");
        assert!(held.lock().unwrap().objects.contains_key("docs/README.md"));
        assert!(!held.lock().unwrap().objects.contains_key("docs/readme.txt"));

        let (_, counted) = json_of(
            &app,
            "GET",
            &format!("{BASE}/objects/count?prefix=docs/"),
            None,
        )
        .await;
        assert_eq!(counted, json!({"objects": 2, "bytes": 9, "more": false}));
        let (status, refused) =
            json_of(&app, "DELETE", &format!("{BASE}/objects?prefix="), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        let (status, deleted) = json_of(
            &app,
            "DELETE",
            &format!("{BASE}/objects?prefix=docs/"),
            None,
        )
        .await;
        assert_eq!((status, deleted), (StatusCode::OK, json!({"objects": 2})));
        let (_, deleted) = json_of(
            &app,
            "DELETE",
            &format!("{BASE}/objects?key=top%20%26%20more.bin"),
            None,
        )
        .await;
        assert_eq!(deleted, json!({"objects": 1}));
        let keys: Vec<String> = held.lock().unwrap().objects.keys().cloned().collect();
        assert_eq!(keys, ["empty/"]);
        assert_eq!(held.lock().unwrap().unsigned, 0);
    }

    #[tokio::test]
    async fn a_person_copies_one_object_and_replaces_one_only_when_asked() {
        let (held, app) = filled().await;
        let copy = async |to: &str, replace: bool| {
            let body = json!({"from": "docs/readme.txt", "to": to, "replace": replace});
            json_of(&app, "POST", &format!("{BASE}/copies"), Some(body))
                .await
                .0
        };
        assert_eq!(copy("notes/a b.txt", false).await, StatusCode::NO_CONTENT);
        assert_eq!(copy("docs/img/a.png", false).await, StatusCode::CONFLICT);
        assert_eq!(held.lock().unwrap().objects["docs/img/a.png"].0, b"\x89PNG");
        assert_eq!(copy("docs/img/a.png", true).await, StatusCode::NO_CONTENT);
        assert_eq!(copy("docs/readme.txt", true).await, StatusCode::BAD_REQUEST);
        assert_eq!(copy("notes/", false).await, StatusCode::BAD_REQUEST);
        for key in ["docs/readme.txt", "notes/a b.txt", "docs/img/a.png"] {
            assert_eq!(held.lock().unwrap().objects[key].0, b"hello", "{key}");
        }
    }

    #[tokio::test]
    async fn a_move_requires_the_copy_result_before_deleting_the_source() {
        for reply in [
            "",
            "<CopyObjectResult>",
            "<CopyObjectResult><ETag>x</ETag>",
            "<x:CopyObjectResult><ETag>x</ETag></x:CopyObjectResult>",
            "<CopyObjectResult/>",
            "<CopyObjectResult><ETag> </ETag></CopyObjectResult>",
            "<CompleteMultipartUploadResult><ETag>x</ETag></CompleteMultipartUploadResult>",
            "<CopyObjectResult xmlns='urn:other'><ETag>x</ETag></CopyObjectResult>",
            "<CopyObjectResult><ETag xmlns='urn:other'>x</ETag></CopyObjectResult>",
            "<CopyObjectResult><ETag>x</ETag></CopyObjectResult><Error/>",
            "<CopyObjectResult><ETag>x</ETag></CopyObjectResult>junk",
            "<CopyObjectResult><ETag>x</ETag><Error/></CopyObjectResult>",
            "<Error><Code>InternalError</Code></Error>",
            "<s:Error xmlns:s='http://s3.amazonaws.com/doc/2006-03-01/'><s:Code>InternalError</s:Code></s:Error>",
        ] {
            let (held, app) = filled().await;
            held.lock().unwrap().copy_reply = Some(reply);
            let (status, problem) = json_of(
                &app,
                "POST",
                &format!("{BASE}/moves"),
                Some(json!({"from": "docs/readme.txt", "to": "new"})),
            )
            .await;
            let store = held.lock().unwrap();
            assert!(!store.objects.contains_key("new"));
            assert_eq!(
                store.objects.get("docs/readme.txt").map(|o| o.0.as_slice()),
                Some(b"hello".as_slice()),
                "{reply:?}"
            );
            assert_eq!(
                status,
                StatusCode::SERVICE_UNAVAILABLE,
                "{reply:?} {problem}"
            );
            let refused = reply.starts_with("<Error") || reply.starts_with("<s:Error");
            assert_eq!(
                problem["summary"]["key"],
                if refused {
                    "files.copyRefused"
                } else {
                    "files.copyUnknown"
                },
                "{reply:?} {problem}"
            );
        }
    }

    #[tokio::test]
    async fn a_rename_keeps_the_source_when_the_gateway_is_unsure() {
        let (held, app) = filled().await;
        held.lock().unwrap().broken_head = true;
        let (status, moved) = json_of(
            &app,
            "POST",
            &format!("{BASE}/moves"),
            Some(json!({"from": "docs/readme.txt", "to": "docs/img/a.png"})),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{moved}");
        assert_eq!(held.lock().unwrap().objects["docs/img/a.png"].0, b"\x89PNG");
        held.lock().unwrap().broken_head = false;

        held.lock().unwrap().broken_copy = true;
        let (status, moved) = json_of(
            &app,
            "POST",
            &format!("{BASE}/moves"),
            Some(json!({"from": "docs/readme.txt", "to": "docs/README.md"})),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{moved}");
        assert!(
            moved["detail"].as_str().unwrap().contains("broke off"),
            "{moved}"
        );
        assert_eq!(moved["summary"]["key"], "files.copyUnknown");
        assert_eq!(moved["summary"]["params"]["from"], "docs/readme.txt");
        let store = held.lock().unwrap();
        assert_eq!(store.objects["docs/readme.txt"].0, b"hello");
        assert_eq!(store.objects["docs/README.md"].0, b"hello");
    }

    /// Two people upload one name at the same time, and Zeabur saw it free for both.
    #[tokio::test]
    async fn of_two_uploads_of_one_new_name_the_first_stays() {
        let (held, app) = filled().await;
        held.lock().unwrap().meanwhile = Some((Method::HEAD, "notes.txt", b"first"));
        let uri = format!("{BASE}/object?key=notes.txt");
        for _ in 0..2 {
            let (status, _, answer) = call(&app, "PUT", &uri, Body::from("late"), &[]).await;
            let problem: Value = serde_json::from_slice(&answer).unwrap();
            assert_eq!(status, StatusCode::CONFLICT, "{problem}");
            assert_eq!(problem["summary"]["key"], "files.exists");
            assert_eq!(held.lock().unwrap().objects["notes.txt"].0, b"first");
        }
        let uri = format!("{uri}&replace=true");
        let (status, ..) = call(&app, "PUT", &uri, Body::from("second"), &[]).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(held.lock().unwrap().objects["notes.txt"].0, b"second");
    }

    #[tokio::test]
    async fn an_upload_in_parts_never_takes_the_place_of_an_object_written_meanwhile() {
        let (held, app) = filled().await;
        let (upload, etags) = sent(&app, "notes.txt", &[b"one", b"two"]).await;
        let other = (b"first".to_vec(), "text/plain".to_owned());
        held.lock()
            .unwrap()
            .objects
            .insert("notes.txt".to_owned(), other);
        let (status, problem) = complete(&app, "notes.txt", &upload, &etags, false).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "files.exists");
        {
            let store = held.lock().unwrap();
            assert_eq!(store.objects["notes.txt"].0, b"first");
            drop(store);
        }
        // The answer was lost and the upload is over: the file is still not the one sent.
        let uri = format!("{BASE}/uploads?key=notes.txt&upload={upload}");
        let (status, problem) = json_of(&app, "DELETE", &uri, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{problem}");
        let (status, problem) = complete(&app, "notes.txt", &upload, &etags, false).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "files.exists");

        let (status, problem) = start(&app, "notes.txt", false).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "files.exists");

        let (upload, etags) = sent(&app, "docs/readme.txt", &[b"one", b"two"]).await;
        let (status, problem) = complete(&app, "docs/readme.txt", &upload, &etags, true).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{problem}");
        assert_eq!(held.lock().unwrap().objects["docs/readme.txt"].0, b"onetwo");
    }

    #[tokio::test]
    async fn a_copy_never_takes_the_place_of_an_object_written_meanwhile() {
        let (held, app) = filled().await;
        let (status, problem) = {
            held.lock().unwrap().meanwhile = Some((Method::HEAD, "docs/b.txt", b"first"));
            let body = json!({"from": "docs/readme.txt", "to": "docs/b.txt"});
            json_of(&app, "POST", &format!("{BASE}/copies"), Some(body)).await
        };
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "files.exists");
        assert_eq!(held.lock().unwrap().objects["docs/b.txt"].0, b"first");
    }

    #[tokio::test]
    async fn a_move_keeps_a_version_written_after_the_copy() {
        let (held, app) = filled().await;
        held.lock().unwrap().meanwhile = Some((Method::PUT, "docs/readme.txt", b"newer"));
        let (status, problem) = json_of(
            &app,
            "POST",
            &format!("{BASE}/moves"),
            Some(json!({"from": "docs/readme.txt", "to": "docs/README.md"})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "files.changed");
        let held = held.lock().unwrap();
        assert_eq!(held.objects["docs/readme.txt"].0, b"newer");
        assert_eq!(held.objects["docs/README.md"].0, b"hello");
        drop(held);
    }

    #[tokio::test]
    async fn a_full_page_of_long_keys_is_listed() {
        let (held, app) = filled().await;
        {
            let mut held = held.lock().unwrap();
            for i in 0..1000 {
                // 1024 bytes each, and five times that once `&` is escaped.
                let key = format!("long/{i:04}{}", "&".repeat(1015));
                held.objects
                    .insert(key, (Vec::new(), "text/plain".to_owned()));
            }
        }
        let (status, page) =
            json_of(&app, "GET", &format!("{BASE}/objects?prefix=long/"), None).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["objects"].as_array().unwrap().len(), 1000);
    }

    async fn start(app: &Router, key: &str, replace: bool) -> (StatusCode, Value) {
        let body = json!({"key": key, "contentType": "video/mp4", "replace": replace});
        json_of(app, "POST", &format!("{BASE}/uploads"), Some(body)).await
    }

    async fn part(
        app: &Router,
        key: &str,
        upload: &str,
        number: u16,
        bytes: &'static [u8],
    ) -> (StatusCode, Value) {
        let uri = format!("{BASE}/uploads/part?key={key}&upload={upload}&part={number}");
        let (status, _, answer) = call(app, "PUT", &uri, Body::from(bytes), &[]).await;
        (status, serde_json::from_slice(&answer).unwrap())
    }

    async fn complete(
        app: &Router,
        key: &str,
        upload: &str,
        etags: &[String],
        replace: bool,
    ) -> (StatusCode, Value) {
        let body = json!({"key": key, "upload": upload, "etags": etags, "replace": replace});
        json_of(
            app,
            "POST",
            &format!("{BASE}/uploads/completion"),
            Some(body),
        )
        .await
    }

    /// Starts an upload that may replace `key` and sends `parts`. Returns its ID and their tags.
    async fn sent(app: &Router, key: &str, parts: &[&'static [u8]]) -> (String, Vec<String>) {
        let (status, started) = start(app, key, true).await;
        assert_eq!(status, StatusCode::OK, "{started}");
        let upload = started["upload"].as_str().unwrap().to_owned();
        let mut etags = Vec::new();
        for (number, bytes) in (1..).zip(parts) {
            let (status, answer) = part(app, key, &upload, number, bytes).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            etags.push(answer["etag"].as_str().unwrap().to_owned());
        }
        (upload, etags)
    }

    /// Uppy's `S3Uploader` tests: "a failed part" is sent again alone, under its own number.
    #[tokio::test]
    async fn the_parts_make_the_file_in_the_order_of_their_numbers() {
        let (held, app) = filled().await;
        let (_, started) = start(&app, "film.mp4", false).await;
        let upload = started["upload"].as_str().unwrap();
        let mut etags = [String::new(), String::new()];
        for (number, bytes) in [(2, b"world"), (1, b"wrong"), (1, b"hello")] {
            let (status, answer) = part(&app, "film.mp4", upload, number, bytes).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            answer["etag"]
                .as_str()
                .unwrap()
                .clone_into(&mut etags[usize::from(number) - 1]);
        }
        let (status, problem) = complete(&app, "film.mp4", upload, &etags, false).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{problem}");
        let held = held.lock().unwrap();
        assert_eq!(held.objects["film.mp4"].0, b"helloworld");
        drop(held);
    }

    #[tokio::test]
    async fn a_missing_or_wrong_part_makes_no_object() {
        let (held, app) = filled().await;
        let (upload, etags) = sent(&app, "docs/readme.txt", &[b"one", b"two"]).await;
        let swapped = [etags[1].clone(), etags[0].clone()];
        let foreign = [etags[0].clone(), "\"other\"".to_owned()];
        for wrong in [&etags[..1], &swapped[..], &foreign[..]] {
            let (status, problem) = complete(&app, "docs/readme.txt", &upload, wrong, true).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong:?} {problem}");
            assert_eq!(problem["summary"]["key"], "files.uploadFailed");
            assert_eq!(held.lock().unwrap().objects["docs/readme.txt"].0, b"hello");
        }
        let (status, _) = complete(&app, "docs/readme.txt", &upload, &[], true).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let many = vec![etags[0].clone(); 10_001];
        let (status, _) = complete(&app, "docs/readme.txt", &upload, &many, true).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        for uri in [
            "part?key=a.txt&upload=upload-1",
            "part?key=a.txt&upload=upload-1&part=0",
            "part?key=a.txt&upload=upload-1&part=10001",
            "part?key=a.txt&part=1",
            "part?upload=upload-1&part=1",
        ] {
            let uri = format!("{BASE}/uploads/{uri}");
            let (status, ..) = call(&app, "PUT", &uri, Body::from("x"), &[]).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        }
        let (status, problem) = part(&app, "a.txt", "gone", 1, b"x").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
    }

    /// After botocore's `test_s3_copy_object_with_incomplete_response` and its cases of an
    /// `<Error>` with 200 (`tests/functional/test_s3.py`).
    #[tokio::test]
    async fn a_completion_without_a_result_fails_and_can_be_sent_again() {
        for (reply, expected) in [
            (Reply::Text(""), StatusCode::SERVICE_UNAVAILABLE),
            (
                Reply::Text("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n\n"),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (Reply::Text(SLOW_DOWN), StatusCode::SERVICE_UNAVAILABLE),
            (
                Reply::Text(
                    "<Error xmlns='http://s3.amazonaws.com/doc/2006-03-01/'><Code>InvalidPart</Code></Error>",
                ),
                StatusCode::BAD_REQUEST,
            ),
            (
                Reply::Text("<CompleteMultipartUploadResult><ETag>x</ETag>"),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (
                Reply::Text("<CopyObjectResult><ETag>x</ETag></CopyObjectResult>"),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (
                Reply::Text(
                    "<CompleteMultipartUploadResult xmlns='urn:other'><ETag>x</ETag></CompleteMultipartUploadResult>",
                ),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (Reply::Lost, StatusCode::SERVICE_UNAVAILABLE),
        ] {
            for replace in [true, false] {
                let (held, app) = filled().await;
                let (upload, etags) = sent(&app, "film.mp4", &[b"one", b"two"]).await;
                held.lock().unwrap().completions = vec![reply].into();
                let (status, problem) = complete(&app, "film.mp4", &upload, &etags, replace).await;
                assert_eq!(status, expected, "{reply:?} {problem}");
                assert_eq!(problem["summary"]["key"], "files.uploadFailed");

                let (status, problem) = complete(&app, "film.mp4", &upload, &etags, replace).await;
                assert_eq!(status, StatusCode::NO_CONTENT, "{reply:?} {problem}");
                let store = held.lock().unwrap();
                assert_eq!(store.objects["film.mp4"].0, b"onetwo");
                assert!(store.uploads.is_empty() && store.aborted.is_empty());
                drop(store);
            }
        }
    }

    #[tokio::test]
    async fn an_aborted_upload_leaves_no_parts_and_no_other_upload_is_touched() {
        let (held, app) = filled().await;
        let (upload, etags) = sent(&app, "docs/readme.txt", &[b"one"]).await;
        let (other, _) = sent(&app, "docs/readme.txt", &[b"two"]).await;
        let uri = format!("{BASE}/uploads?key=docs/readme.txt&upload={upload}");
        for _ in 0..2 {
            let (status, problem) = json_of(&app, "DELETE", &uri, None).await;
            assert_eq!(status, StatusCode::NO_CONTENT, "{problem}");
        }
        {
            let store = held.lock().unwrap();
            assert_eq!(store.uploads.keys().collect::<Vec<_>>(), [&other]);
            assert_eq!(store.objects["docs/readme.txt"].0, b"hello");
            drop(store);
        }
        let (status, problem) = complete(&app, "docs/readme.txt", &upload, &etags, true).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
    }

    #[tokio::test]
    async fn rights_lost_between_two_parts_stop_the_upload() {
        let held = Held::default();
        let cluster = store_at(&serve(Arc::clone(&held)).await);
        let app = app(&cluster);
        let (upload, etags) = sent(&app, "film.mp4", &[b"one"]).await;
        cluster.update(|s| {
            s.refused_rights.insert("update buckets".to_owned());
        });
        let (status, problem) = part(&app, "film.mp4", &upload, 2, b"two").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        let (status, problem) = complete(&app, "film.mp4", &upload, &etags, true).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        let uri = format!("{BASE}/uploads?key=film.mp4&upload={upload}");
        let (status, _) = json_of(&app, "DELETE", &uri, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = start(&app, "other.mp4", false).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let held = held.lock().unwrap();
        assert_eq!(held.uploads[&upload].len(), 1);
        assert!(held.objects.is_empty());
        drop(held);
    }

    /// A body of `length` bytes that arrive as the test sends them.
    struct Arriving {
        chunks: tokio::sync::mpsc::Receiver<Result<Bytes, std::io::Error>>,
        length: u64,
    }

    impl http_body::Body for Arriving {
        type Data = Bytes;
        type Error = std::io::Error;

        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<http_body::Frame<Bytes>, std::io::Error>>> {
            self.chunks
                .poll_recv(cx)
                .map(|chunk| chunk.map(|bytes| bytes.map(http_body::Frame::data)))
        }

        fn size_hint(&self) -> http_body::SizeHint {
            http_body::SizeHint::with_exact(self.length)
        }
    }

    /// Zeabur holds no part: the gateway has the first bytes while the client still sends the rest.
    /// A part that breaks off is no part.
    #[tokio::test]
    async fn an_upload_reaches_the_gateway_as_it_arrives() {
        for path in [
            "object?key=film.mp4",
            "uploads/part?key=film.mp4&upload=u&part=1",
        ] {
            for breaks in [false, true] {
                let (seen, mut arrived) = tokio::sync::mpsc::unbounded_channel();
                let gateway = Router::new().fallback(move |request: Request<Body>| {
                    let seen = seen.clone();
                    async move {
                        let mut body = request.into_body();
                        while let Some(frame) = body.frame().await {
                            let Ok(frame) = frame else {
                                seen.send(None).unwrap();
                                return StatusCode::BAD_REQUEST.into_response();
                            };
                            seen.send(frame.into_data().ok()).unwrap();
                        }
                        ([("etag", "\"x\"")], "").into_response()
                    }
                });
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = format!("http://{}", listener.local_addr().unwrap());
                tokio::spawn(async move { axum::serve(listener, gateway).await });

                let (chunks, received) = tokio::sync::mpsc::channel(1);
                let body = Body::new(Arriving {
                    chunks: received,
                    length: 6,
                });
                let uri = format!("{BASE}/{path}&replace=true");
                let request = Request::put(uri).body(body).unwrap();
                let upload = tokio::spawn(app(&store_at(&address)).oneshot(request));
                chunks.send(Ok(Bytes::from_static(b"one"))).await.unwrap();
                let wait = std::time::Duration::from_secs(30);
                let first = tokio::time::timeout(wait, arrived.recv()).await.unwrap();
                assert_eq!(first, Some(Some(Bytes::from_static(b"one"))), "{path}");

                let rest = if breaks {
                    Err(std::io::Error::other("the client went away"))
                } else {
                    Ok(Bytes::from_static(b"two"))
                };
                chunks.send(rest).await.unwrap();
                let status = upload.await.unwrap().unwrap().status();
                assert_eq!(status.is_success(), !breaks, "{path} {status}");
                let last = tokio::time::timeout(wait, arrived.recv()).await.unwrap();
                assert_eq!(last.flatten().is_none(), breaks, "{path}");
            }
        }
    }

    #[tokio::test]
    async fn an_upload_without_a_length_is_refused() {
        let (held, app) = filled().await;
        for path in ["object?key=a.bin", "uploads/part?key=a.bin&upload=u&part=1"] {
            let chunk = async { Ok::<_, std::io::Error>(Bytes::from_static(b"x")) };
            let body = Body::from_stream(futures_util::stream::once(chunk));
            let (status, ..) = call(&app, "PUT", &format!("{BASE}/{path}"), body, &[]).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        }
        assert!(!held.lock().unwrap().objects.contains_key("a.bin"));
    }

    #[tokio::test]
    async fn an_answer_too_long_to_read_is_refused_but_an_object_is_not() {
        let (held, app) = filled().await;
        for status in [StatusCode::OK, StatusCode::INTERNAL_SERVER_ERROR] {
            held.lock().unwrap().oversized_listing = Some(status);
            let (status, problem) = json_of(&app, "GET", &format!("{BASE}/objects"), None).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{problem}");
            assert!(
                problem["detail"]
                    .as_str()
                    .unwrap()
                    .contains("was longer than"),
                "{problem}"
            );
        }
        held.lock().unwrap().oversized_listing = None;

        let large = vec![b'b'; zeabur_api::cluster::s3::MAX_ANSWER + 1];
        held.lock().unwrap().objects.insert(
            "large.bin".to_owned(),
            (large.clone(), "application/octet-stream".to_owned()),
        );
        let (status, _, bytes) = call(
            &app,
            "GET",
            &format!("{BASE}/object?key=large.bin"),
            Body::empty(),
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(bytes == large, "the whole object streams");
    }

    #[tokio::test]
    async fn an_object_reaches_the_person_as_it_arrives() {
        let (chunks, received) = tokio::sync::mpsc::channel(1);
        let body = Arc::new(Mutex::new(Some(Body::new(Arriving {
            chunks: received,
            length: 6,
        }))));
        let gateway = Router::new().fallback(move || {
            let body = body.lock().unwrap().take().unwrap();
            async move { Response::new(body) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, gateway.into_make_service()).await });

        chunks.send(Ok(Bytes::from_static(b"one"))).await.unwrap();
        let request = Request::get(format!("{BASE}/object?key=film.mp4"))
            .body(Body::empty())
            .unwrap();
        let answer = app(&store_at(&address)).oneshot(request).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        assert_eq!(answer.headers()["content-length"], "6");
        let mut body = answer.into_body();
        let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(first, Bytes::from_static(b"one"));
        chunks.send(Ok(Bytes::from_static(b"two"))).await.unwrap();
        assert_eq!(body.collect().await.unwrap().to_bytes(), "two");
    }

    #[tokio::test]
    async fn a_large_text_has_no_preview() {
        let (held, app) = filled().await;
        for (length, too_large) in [(1_000_000, false), (1_000_001, true)] {
            let object = (vec![b'a'; length], "text/plain".to_owned());
            held.lock()
                .unwrap()
                .objects
                .insert("a.log".to_owned(), object);
            let uri = format!("{BASE}/object/preview?key=a.log");
            let (status, preview) = json_of(&app, "GET", &uri, None).await;
            assert_eq!(status, StatusCode::OK, "{preview}");
            assert_eq!(preview["size"], length);
            assert_eq!(preview["tooLarge"], too_large);
            assert_eq!(preview.get("text").is_none(), too_large);
        }
    }

    #[tokio::test]
    async fn a_deleted_folder_is_no_longer_listed() {
        let (held, app) = filled().await;
        {
            let mut held = held.lock().unwrap();
            // Each page ends inside a folder.
            held.page = Some(2);
            for key in [
                "docs/a/b/1",
                "docs/a/b/2",
                "docs/a/b/3",
                "docs/a/c",
                "docs/z/1",
            ] {
                let object = (b"ab".to_vec(), "text/plain".to_owned());
                held.objects.insert(key.to_owned(), object);
            }
        }
        for (folder, objects) in [("docs/", 7), ("docs/", 0), ("empty/", 1)] {
            let uri = format!("{BASE}/objects?prefix={folder}");
            let (status, deleted) = json_of(&app, "DELETE", &uri, None).await;
            assert_eq!(status, StatusCode::OK, "{deleted}");
            assert_eq!(deleted, json!({"objects": objects}), "{folder}");
            let (_, top) = json_of(&app, "GET", &format!("{BASE}/objects"), None).await;
            let folders = top["folders"].as_array().unwrap();
            assert!(!folders.contains(&json!(folder)), "{top}");
        }
    }

    #[tokio::test]
    async fn a_folder_of_several_pages_is_counted_and_deleted_whole() {
        let (held, app) = filled().await;
        {
            let mut held = held.lock().unwrap();
            held.page = Some(1000);
            for i in 0..10_000 {
                let object = (b"ab".to_vec(), "text/plain".to_owned());
                held.objects.insert(format!("many/{i:05}"), object);
            }
            drop(held);
        }
        let count = format!("{BASE}/objects/count?prefix=many/");
        let (_, counted) = json_of(&app, "GET", &count, None).await;
        assert_eq!(
            counted,
            json!({"objects": 10_000, "bytes": 20_000, "more": false})
        );
        let one_more = (b"ab".to_vec(), "text/plain".to_owned());
        held.lock()
            .unwrap()
            .objects
            .insert("many/x".to_owned(), one_more);
        let (_, counted) = json_of(&app, "GET", &count, None).await;
        assert_eq!(
            counted,
            json!({"objects": 10_000, "bytes": 20_000, "more": true})
        );
        let uri = format!("{BASE}/objects?prefix=many/");
        let (_, deleted) = json_of(&app, "DELETE", &uri, None).await;
        assert_eq!(deleted, json!({"objects": 10_001}));
        let held = held.lock().unwrap();
        assert!(!held.objects.keys().any(|key| key.starts_with("many/")));
        assert!(held.objects.contains_key("docs/readme.txt"));
        drop(held);
    }

    #[expect(clippy::too_many_lines, reason = "one table of cases")]
    #[tokio::test]
    async fn a_refusal_of_the_gateway_names_what_it_refused() {
        const BUSY: &str = "<Error><Code>InternalError</Code><Message>busy</Message></Error>";
        const DENIED: &str = "<Error><Code>AccessDenied</Code></Error>";
        const LARGE: &str = "<Error><Code>EntityTooLarge</Code></Error>";
        const KEPT: &str = "<DeleteResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Error>\
            <Key>docs/readme.txt</Key><Code>InternalError</Code><Message>busy</Message></Error></DeleteResult>";
        const NO_BUCKET: &str = "<Error><Code>NoSuchBucket</Code></Error>";
        const NO_KEY: &str = "<Error><Code>NoSuchKey</Code></Error>";
        let missing = StatusCode::NOT_FOUND;
        let ended = json!({"key": "b.txt", "upload": "gone", "etags": ["x"], "replace": true});
        let folder = json!({"prefix": "new/"});
        let busy = StatusCode::INTERNAL_SERVER_ERROR;
        let transfer = json!({"from": "docs/readme.txt", "to": "b.txt"});
        let replaces = json!({"from": "docs/readme.txt", "to": "b.txt", "replace": true});
        let new = json!({"key": "b.txt", "replace": true});
        for (request, body, (refused, status, text), expected, detail) in [
            (
                "GET objects",
                None,
                (Method::GET, busy, BUSY),
                503,
                "The S3 gateway refused the listing: InternalError busy",
            ),
            (
                "GET objects/count?prefix=docs/",
                None,
                (Method::GET, StatusCode::FORBIDDEN, DENIED),
                503,
                "The store's access key may not use the listing in bucket uploads: AccessDenied",
            ),
            (
                "GET object?key=docs/readme.txt",
                None,
                (Method::GET, busy, BUSY),
                503,
                "The S3 gateway refused object docs/readme.txt: InternalError busy",
            ),
            (
                "GET object?key=gone",
                None,
                (Method::PATCH, busy, BUSY),
                404,
                "The S3 gateway did not find object gone in bucket uploads: NoSuchKey",
            ),
            (
                "GET objects",
                None,
                (Method::GET, missing, NO_BUCKET),
                404,
                "The store has no bucket uploads: NoSuchBucket",
            ),
            (
                "DELETE objects?prefix=docs/",
                None,
                (Method::POST, missing, NO_BUCKET),
                404,
                "The store has no bucket uploads: NoSuchBucket",
            ),
            (
                "POST folders",
                Some(&folder),
                (Method::PUT, missing, ""),
                404,
                "The S3 gateway did not find folder new/ in bucket uploads",
            ),
            (
                "POST copies",
                Some(&transfer),
                (Method::PUT, missing, NO_KEY),
                404,
                "The S3 gateway did not find object docs/readme.txt in bucket uploads: NoSuchKey",
            ),
            (
                "PUT uploads/part?key=b.txt&upload=gone&part=1",
                None,
                (Method::PATCH, busy, BUSY),
                404,
                "The S3 gateway did not find part 1 of the upload of b.txt in bucket uploads: NoSuchUpload",
            ),
            (
                "POST uploads/completion",
                Some(&ended),
                (Method::PATCH, busy, BUSY),
                404,
                "The S3 gateway did not find the upload of b.txt in bucket uploads: NoSuchUpload",
            ),
            (
                "GET object/preview?key=docs/readme.txt",
                None,
                (Method::GET, busy, BUSY),
                503,
                "The S3 gateway refused object docs/readme.txt: InternalError busy",
            ),
            (
                "PUT object?key=b.txt",
                None,
                (Method::HEAD, busy, ""),
                503,
                "The S3 gateway refused object b.txt",
            ),
            (
                "PUT object?key=b.txt",
                None,
                (Method::PUT, StatusCode::BAD_REQUEST, LARGE),
                400,
                "The S3 gateway refused the upload of b.txt: EntityTooLarge",
            ),
            (
                "PUT object?key=docs/readme.txt",
                None,
                (Method::PATCH, busy, ""),
                409,
                "Bucket uploads already has an object docs/readme.txt.",
            ),
            (
                "POST uploads",
                Some(&new),
                (Method::POST, busy, BUSY),
                503,
                "The S3 gateway refused the upload of b.txt: InternalError busy",
            ),
            (
                "PUT uploads/part?key=b.txt&upload=u&part=2",
                None,
                (Method::PUT, busy, BUSY),
                503,
                "The S3 gateway refused part 2 of the upload of b.txt: InternalError busy",
            ),
            (
                "DELETE uploads?key=b.txt&upload=u",
                None,
                (Method::DELETE, busy, BUSY),
                503,
                "The S3 gateway refused the upload of b.txt: InternalError busy",
            ),
            (
                "POST folders",
                Some(&folder),
                (Method::PUT, busy, BUSY),
                503,
                "The S3 gateway refused folder new/: InternalError busy",
            ),
            (
                "POST copies",
                Some(&transfer),
                (Method::PUT, busy, BUSY),
                503,
                "The S3 gateway refused object docs/readme.txt: InternalError busy",
            ),
            (
                "POST copies",
                Some(&transfer),
                (Method::PUT, StatusCode::OK, BUSY),
                503,
                "The S3 gateway refused object docs/readme.txt: InternalError busy",
            ),
            (
                "POST copies",
                Some(&transfer),
                (Method::PUT, StatusCode::OK, ""),
                503,
                "The gateway didn't confirm the copy. The original was kept. Compare b.txt with \
              docs/readme.txt before retrying. The S3 gateway's answer to object docs/readme.txt is \
              not one S3 sends: missing or invalid copy result",
            ),
            (
                "POST moves",
                Some(&replaces),
                (Method::DELETE, busy, BUSY),
                503,
                "The S3 gateway refused object docs/readme.txt: InternalError busy",
            ),
            (
                "POST moves",
                Some(&replaces),
                (Method::DELETE, StatusCode::PRECONDITION_FAILED, ""),
                409,
                "docs/readme.txt changed during the move, so it was not deleted. The version that was \
              moved is at b.txt.",
            ),
            (
                "DELETE objects?key=b.txt",
                None,
                (Method::DELETE, busy, BUSY),
                503,
                "The S3 gateway refused object b.txt: InternalError busy",
            ),
            (
                "DELETE objects?prefix=docs/",
                None,
                (Method::GET, busy, BUSY),
                503,
                "The S3 gateway refused the listing: InternalError busy",
            ),
            (
                "DELETE objects?prefix=docs/",
                None,
                (Method::POST, StatusCode::OK, KEPT),
                503,
                "The S3 gateway refused the delete: InternalError docs/readme.txt: busy",
            ),
        ] {
            let (held, app) = filled().await;
            held.lock().unwrap().refuses = Some((refused, status, text));
            let (method, path) = request.split_once(' ').unwrap();
            let uri = format!("{BASE}/{path}");
            let (status, problem) = json_of(&app, method, &uri, body.cloned()).await;
            assert_eq!(problem["detail"], detail, "{request}");
            assert_eq!(status.as_u16(), expected, "{request} {problem}");
        }
    }

    /// Run in a child process with other AWS keys and a credentials file in its environment;
    /// the gateway takes only the store's key.
    #[tokio::test]
    async fn the_store_key_signs_even_with_other_aws_keys_around() {
        if std::env::var_os("AWS_ACCESS_KEY_ID").is_none() {
            let file = std::env::temp_dir().join(format!("zeabur-aws-{}", std::process::id()));
            std::fs::write(
                &file,
                "[default]\naws_access_key_id = AKIAFROMTHEFILE\naws_secret_access_key = file\n",
            )
            .unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "bucket_files::tests::the_store_key_signs_even_with_other_aws_keys_around",
                    "--nocapture",
                ])
                .env("AWS_ACCESS_KEY_ID", "AKIAFROMTHEENVIRONMENT")
                .env("AWS_SECRET_ACCESS_KEY", "environment")
                .env("AWS_SHARED_CREDENTIALS_FILE", &file)
                .env("AWS_ENDPOINT_URL", "http://127.0.0.1:9")
                .env("AWS_REGION", "eu-west-1")
                .status()
                .unwrap();
            std::fs::remove_file(&file).unwrap();
            assert!(status.success());
            return;
        }
        let (held, app) = filled().await;
        let (status, top) = json_of(&app, "GET", &format!("{BASE}/objects"), None).await;
        assert_eq!(status, StatusCode::OK, "{top}");
        assert_eq!(top["folders"], json!(["docs/", "empty/"]));
        assert_eq!(held.lock().unwrap().unsigned, 0);
    }

    #[tokio::test]
    async fn someone_who_may_not_read_the_secret_or_change_the_bucket_is_told_why() {
        let held = Held::default();
        let endpoint = serve(Arc::clone(&held)).await;
        let cluster = store_at(&endpoint);
        cluster.update(|s| {
            s.refused_rights.insert("update buckets".to_owned());
        });
        let app = app(&cluster);
        let (status, listed) = json_of(&app, "GET", &format!("{BASE}/objects"), None).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "reading needs no change right: {listed}"
        );
        let (status, problem) = put(
            &app,
            &format!("{BASE}/object?key=a.txt"),
            b"a",
            "text/plain",
        )
        .await;
        let problem: Value = serde_json::from_slice(&problem).unwrap();
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["denied"]["verb"], "update", "{problem}");
        assert_eq!(problem["denied"]["resource"], "buckets", "{problem}");
        let (status, _) = json_of(
            &app,
            "DELETE",
            &format!("{BASE}/objects?prefix=docs/"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let secretless = store_at(&endpoint);
        secretless.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let app = self::app(&secretless);
        let (status, problem) = json_of(&app, "GET", &format!("{BASE}/objects"), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["denied"]["resource"], "secrets", "{problem}");
        assert!(held.lock().unwrap().objects.is_empty());

        let (status, missing) = json_of(
            &self::app(&store()),
            "GET",
            "/api/v1/projects/lab/object-storage/files/buckets/other/objects",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    }

    #[tokio::test]
    async fn someone_who_may_not_list_buckets_is_told_which_right_is_missing() {
        let bucketless = store();
        bucketless.update(|s| {
            s.forbidden_in_namespaces
                .insert("buckets.seaweed.seaweedfs.com".to_owned());
        });
        let (status, problem) =
            json_of(&app(&bucketless), "GET", &format!("{BASE}/objects"), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["denied"]["verb"], "list", "{problem}");
        assert_eq!(problem["denied"]["resource"], "buckets", "{problem}");
        assert_eq!(
            problem["denied"]["group"], "seaweed.seaweedfs.com",
            "{problem}"
        );
    }

    #[tokio::test]
    async fn the_gateway_is_reached_through_a_port_forward_to_its_pod() {
        let held = Held::default();
        let app = app(&store_at(&serve(Arc::clone(&held)).await));
        let (status, body) = put(
            &app,
            &format!("{BASE}/object?key=notes.txt"),
            b"hello",
            "text/plain",
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");
        let (status, page) = json_of(&app, "GET", &format!("{BASE}/objects"), None).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["objects"][0]["key"], "notes.txt", "{page}");
        let (status, _, bytes) = call(
            &app,
            "GET",
            &format!("{BASE}/object?key=notes.txt"),
            Body::empty(),
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(&bytes[..], b"hello");
        let (status, _) = json_of(
            &app,
            "DELETE",
            &format!("{BASE}/objects?key=notes.txt"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let held = held.lock().unwrap();
        assert!(held.objects.is_empty());
        assert_eq!(held.unsigned, 0);
        assert_eq!(
            held.hosts.iter().collect::<Vec<_>>(),
            ["files-s3.lab.svc:8333"],
            "the request names the Service, as signed"
        );
        drop(held);
    }

    /// The port-forward names a pod of this project, or there is none.
    #[tokio::test]
    async fn a_service_never_leads_zeabur_outside_the_project() {
        let other = Held::default();
        let elsewhere = serve(Arc::clone(&other)).await;
        let address = elsewhere.strip_prefix("http://").unwrap();
        let (ip, port) = address.rsplit_once(':').unwrap();
        let port: u16 = port.parse().unwrap();
        let ports = json!([{"name": "s3", "port": 8333, "targetPort": port}]);
        for (case, spec, endpoint) in [
            (
                "another name",
                json!({"type": "ExternalName", "externalName": "localhost", "ports": ports}),
                Value::Null,
            ),
            (
                "no selector",
                json!({"ports": ports}),
                json!({"addresses": [ip], "conditions": {"ready": true}}),
            ),
            (
                "a pod of another project",
                json!({"ports": ports}),
                json!({"addresses": [ip], "conditions": {"ready": true},
                       "targetRef": {"kind": "Pod", "name": "other-0", "namespace": "shop"}}),
            ),
        ] {
            let cluster = store_behind("http://127.0.0.1:9", &spec, &endpoint);
            cluster.update(|s| {
                s.forwards
                    .insert("shop/other-0:8333".to_owned(), address.parse().unwrap());
            });
            let (status, problem) =
                json_of(&app(&cluster), "GET", &format!("{BASE}/objects"), None).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{case}: {problem}");
            assert!(other.lock().unwrap().hosts.is_empty(), "{case}");
        }
    }

    #[tokio::test]
    async fn someone_who_may_not_forward_a_port_is_told_which_right_is_missing() {
        for verb in ["get", "create"] {
            let held = Held::default();
            let cluster = store_at(&serve(Arc::clone(&held)).await);
            cluster.update(|s| {
                s.refused_rights.insert(format!("{verb} pods/portforward"));
            });
            let (status, problem) =
                json_of(&app(&cluster), "GET", &format!("{BASE}/objects"), None).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
            assert_eq!(
                problem["denied"],
                json!({"verb": verb, "group": "", "resource": "pods/portforward",
                       "namespace": "lab", "name": "files-s3-0"}),
                "{problem}"
            );
            assert!(
                held.lock().unwrap().hosts.is_empty(),
                "nothing reached the gateway"
            );
        }
    }
}
