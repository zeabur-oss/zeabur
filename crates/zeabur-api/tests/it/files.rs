//! The file manager against an in-memory cluster's files: listing, the cap, downloads byte for
//! byte, previews, writes and where they are refused, a Secret's files, a refused exec, and an
//! image without `tar`.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use futures_util::SinkExt as _;
    use http_body_util::BodyExt as _;
    use serde_json::{Value, json};
    use tokio_tungstenite::tungstenite::Message;
    use tower::ServiceExt as _;
    use zeabur_kube::NamespaceObjects;
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
    use zeabur_kube::memory::{MemoryCluster, MemoryFiles, MemoryNode, State};

    use crate::common::{app, send};
    use crate::socket::{Socket, connect, frame};

    const BASE: &str = "/api/v1/projects/shop/pods/web-1/files";

    /// Every byte value, and then some, so a download that changed one would show.
    fn binary() -> Vec<u8> {
        (0..=255_u8).cycle().take(70_000).collect()
    }

    fn pod() -> Pod {
        serde_json::from_value(json!({
            "metadata": {"name": "web-1", "namespace": "shop", "uid": "u-1"},
            "spec": {
                "containers": [{"name": "web", "image": "web:1", "volumeMounts": [
                    {"name": "data", "mountPath": "/data"},
                    {"name": "config", "mountPath": "/config"},
                    {"name": "db", "mountPath": "/run/secrets/db"},
                    {"name": "scratch", "mountPath": "/tmp"}
                ]}],
                "volumes": [
                    {"name": "data", "persistentVolumeClaim": {"claimName": "uploads"}},
                    {"name": "config", "configMap": {"name": "web-config"}},
                    {"name": "db", "secret": {"secretName": "db-credentials"}},
                    {"name": "scratch", "emptyDir": {}}
                ]
            },
            "status": {"phase": "Running", "containerStatuses": [
                {"name": "web", "image": "web:1", "imageID": "", "ready": true,
                 "restartCount": 0, "state": {"running": {}}}
            ]}
        }))
        .unwrap()
    }

    fn files() -> MemoryFiles {
        let mut files = MemoryFiles::default();
        files
            .file("/data/report.csv", "a,b\n1,2\n")
            .file("/data/image.bin", binary())
            .file("/data/a b", "space")
            .file("/data/line\nbreak", "newline")
            .file("/data/-rf", "dash")
            .file("/data/日本語.txt", "unicode")
            .file("/data/$(touch x)", "quoted")
            .directory("/data/uploads")
            .file("/config/app.yaml", "port: 80\n")
            .directory("/run/secrets/db/..2026_10_22")
            .file("/run/secrets/db/..2026_10_22/password", "hunter2")
            .link("/run/secrets/db/..data", "..2026_10_22")
            .link("/run/secrets/db/password", "..data/password")
            .link("/data/shortcut", "/run/secrets/db/password")
            .file("/tmp/big.log", vec![b'x'; 1_000_001])
            .file("/proc/1/environ", "PASSWORD=x")
            .file("/app/server", "image file");
        files.read_only.push("/config".to_owned());
        files.read_only.push("/run/secrets/db".to_owned());
        files
    }

    fn cluster() -> MemoryCluster {
        MemoryCluster::new(State {
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    pods: vec![pod()],
                    ..NamespaceObjects::default()
                },
            )]),
            files: BTreeMap::from([("shop/web-1".to_owned(), files())]),
            ..State::default()
        })
    }

    fn query(path: &str) -> String {
        form_urlencoded::Serializer::new(String::new())
            .append_pair("path", path)
            .finish()
    }

    async fn list(app: &Router, path: &str) -> (StatusCode, Value) {
        send(app, "GET", &format!("{BASE}/entries?{}", query(path)), None).await
    }

    async fn raw(
        app: &Router,
        request: Request<Body>,
    ) -> (StatusCode, Vec<u8>, axum::http::HeaderMap) {
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec(), headers)
    }

    async fn download(app: &Router, path: &str) -> (StatusCode, Vec<u8>, axum::http::HeaderMap) {
        let request = Request::get(format!("{BASE}/content?{}", query(path)))
            .body(Body::empty())
            .unwrap();
        raw(app, request).await
    }

    fn upload_at(path: &str, extra: &str, size: usize) -> String {
        format!("{BASE}/upload?{}&size={size}{extra}", query(path))
    }

    /// How an upload ended, as the answers of the other changes say it.
    async fn ended(socket: &mut Socket) -> (StatusCode, Value) {
        loop {
            let mut frame = frame(socket).await;
            match frame["type"].as_str() {
                Some("done") => return (StatusCode::NO_CONTENT, Value::Null),
                Some("error") => {
                    let problem = frame["problem"].take();
                    let status = u16::try_from(problem["status"].as_u64().unwrap()).unwrap();
                    return (StatusCode::from_u16(status).unwrap(), problem);
                }
                _ => {}
            }
        }
    }

    async fn upload(app: &Router, path: &str, extra: &str, body: Vec<u8>) -> (StatusCode, Value) {
        let mut socket = connect(app.clone(), &upload_at(path, extra, body.len())).await;
        for chunk in body.chunks(64 * 1024) {
            socket.send(Message::binary(chunk.to_vec())).await.unwrap();
        }
        ended(&mut socket).await
    }

    fn names(listing: &Value) -> Vec<&str> {
        listing["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn the_mounts_and_how_the_files_are_reached() {
        let app = app(&cluster());
        let (status, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{files}");
        assert_eq!(files["container"], "web");
        assert_eq!(files["reader"], json!({"kind": "container"}));
        assert_eq!(
            files["limits"],
            json!({"entries": 1000, "transfer": 100_000_000, "preview": 1_000_000})
        );
        let mounts: Vec<(&str, &str, bool)> = files["mounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["path"].as_str().unwrap(),
                    m["kind"].as_str().unwrap(),
                    m["readOnly"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            mounts,
            [
                ("/config", "configMap", true),
                ("/data", "claim", false),
                ("/run/secrets/db", "secret", true),
                ("/tmp", "emptyDir", false),
                ("/", "image", false),
            ]
        );
        assert_eq!(files["mounts"][3]["lost"], "replaced");
        assert_eq!(files["mounts"][4]["lost"], "restart");
    }

    /// The browser opens where the program runs: the container says so, and the pod's spec does
    /// while the container is not running.
    #[tokio::test]
    async fn the_folder_the_program_starts_in() {
        let cluster = cluster();
        let app = app(&cluster);
        let (_, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(files["workingDir"], "/");

        cluster.update(|s| {
            s.files.get_mut("shop/web-1").unwrap().working_dir = Some("/app".to_owned());
        });
        let (_, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(files["workingDir"], "/app");

        cluster.update(|s| {
            let mut stopped = serde_json::to_value(pod()).unwrap();
            stopped["spec"]["containers"][0]["workingDir"] = json!("/srv");
            stopped["status"]["containerStatuses"][0]["state"] =
                json!({"waiting": {"reason": "CrashLoopBackOff"}});
            s.objects.get_mut("shop").unwrap().pods =
                vec![serde_json::from_value(stopped).unwrap()];
        });
        let (_, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(files["workingDir"], "/srv");
    }

    /// A container that keeps crashing still shows its mounts, so the Secret key that breaks its
    /// start can be found and edited; browsing waits until it runs.
    #[tokio::test]
    async fn a_crashing_container_still_shows_what_it_mounts() {
        let mut crashing = serde_json::to_value(pod()).unwrap();
        crashing["spec"]["containers"][0]["volumeMounts"] = json!([
            {"name": "db", "mountPath": "/etc/app/config.yaml", "subPath": "config.yaml"}
        ]);
        crashing["status"]["containerStatuses"][0]["state"] =
            json!({"waiting": {"reason": "CrashLoopBackOff"}});
        let cluster = MemoryCluster::new(State {
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    pods: vec![serde_json::from_value(crashing).unwrap()],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        });
        let app = app(&cluster);
        let (status, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{files}");
        assert_eq!(
            files["reader"],
            json!({"kind": "notRunning", "reason": "CrashLoopBackOff"})
        );
        let mount = &files["mounts"][0];
        assert_eq!(mount["path"], "/etc/app/config.yaml");
        assert_eq!(mount["kind"], "secret");
        assert_eq!(mount["object"], "db-credentials");
        assert_eq!(mount["subPath"], "config.yaml");

        let (status, _) = list(&app, "/etc/app").await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    /// A ConfigMap key mounted with `subPath` is a file: it opens as that file, not as a folder.
    #[tokio::test]
    async fn a_file_mounted_with_sub_path_is_a_file() {
        let mut nginx = serde_json::to_value(pod()).unwrap();
        nginx["spec"]["containers"][0]["volumeMounts"] = json!([
            {"name": "config", "mountPath": "/config"},
            {"name": "config", "mountPath": "/etc/nginx/nginx.conf", "subPath": "nginx.conf"}
        ]);
        let mut files = files();
        files.file("/etc/nginx/nginx.conf", "events {}\n");
        let cluster = MemoryCluster::new(State {
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    pods: vec![serde_json::from_value(nginx).unwrap()],
                    ..NamespaceObjects::default()
                },
            )]),
            files: BTreeMap::from([("shop/web-1".to_owned(), files)]),
            ..State::default()
        });
        let app = app(&cluster);
        let (status, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{files}");
        let mounts: Vec<(&str, bool)> = files["mounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m["path"].as_str().unwrap(), m["file"].as_bool().unwrap()))
            .collect();
        assert_eq!(
            mounts,
            [
                ("/config", false),
                ("/etc/nginx/nginx.conf", true),
                ("/", false)
            ]
        );
        assert_eq!(files["mounts"][1]["object"], "web-config");

        let uri = format!("{BASE}/preview?{}", query("/etc/nginx/nginx.conf"));
        let (status, preview) = send(&app, "GET", &uri, None).await;
        assert_eq!(status, StatusCode::OK, "{preview}");
        assert_eq!(preview["text"], "events {}\n");
    }

    /// Odd names arrive whole: spaces, a line break, a leading dash, unicode, shell syntax.
    #[tokio::test]
    async fn a_folder_lists_folders_first_and_keeps_odd_names_whole() {
        let app = app(&cluster());
        let (status, listing) = list(&app, "/data").await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        assert_eq!(
            names(&listing),
            [
                "uploads",
                "$(touch x)",
                "-rf",
                "a b",
                "image.bin",
                "line\nbreak",
                "report.csv",
                "shortcut",
                "日本語.txt"
            ]
        );
        assert_eq!(listing["totalSize"], 9);
        assert_eq!(listing["more"], false);
        let csv = &listing["items"][6];
        assert_eq!(csv["type"], "file");
        assert_eq!(csv["size"], 8);
        assert_eq!(listing["items"][0]["type"], "directory");
        assert_eq!(listing["items"][0].get("size"), None);
        assert_eq!(listing["items"][7]["link"], true);

        let (status, filtered) = send(
            &app,
            "GET",
            &format!("{BASE}/entries?{}&filter=CSV", query("/data")),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(names(&filtered), ["report.csv"]);
    }

    #[tokio::test]
    async fn listings_and_search_omit_sizes_for_links_and_secret_mounts() {
        let cluster = cluster();
        cluster.update(|s| {
            let pod = &mut s.objects.get_mut("shop").unwrap().pods[0];
            let mounts = pod.spec.as_mut().unwrap().containers[0]
                .volume_mounts
                .as_mut()
                .unwrap();
            mounts.push(
                serde_json::from_value(json!({
                    "name": "db", "mountPath": "/data/password", "subPath": "password"
                }))
                .unwrap(),
            );
            s.files
                .get_mut("shop/web-1")
                .unwrap()
                .file("/data/password", "secret");
        });
        let app = app(&cluster);
        let (_, listing) = list(&app, "/data").await;
        for name in ["password", "shortcut"] {
            let item = listing["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["name"] == name)
                .unwrap();
            assert_eq!(item.get("size"), None);
            let uri = format!("{BASE}/matches?{}&filter={name}", query("/data"));
            let (_, found) = send(&app, "GET", &uri, None).await;
            let entry = &found["items"][0]["entry"];
            assert_eq!(entry["name"], name);
            assert_eq!(entry.get("size"), None);
        }
    }

    #[tokio::test]
    async fn a_large_folder_lists_its_first_thousand_and_counts_the_rest() {
        let cluster = cluster();
        cluster.update(|s| {
            let files = s.files.get_mut("shop/web-1").unwrap();
            for i in 0..1_234 {
                files.file(&format!("/data/many/IMG_{i:05}.jpg"), "x");
            }
        });
        let app = app(&cluster);
        let (status, listing) = list(&app, "/data/many").await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        assert_eq!(listing["items"].as_array().unwrap().len(), 1000);
        assert_eq!(listing["totalSize"], 1234);
        assert_eq!(listing["items"][999]["name"], "IMG_00999.jpg");
    }

    #[tokio::test]
    async fn a_download_is_the_file_byte_for_byte() {
        let app = app(&cluster());
        let (status, body, headers) = download(&app, "/data/image.bin").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, binary());
        assert_eq!(headers["content-length"], "70000");
        assert_eq!(headers["content-type"], "application/octet-stream");
        assert_eq!(
            headers["content-disposition"],
            "attachment; filename=\"image.bin\"; filename*=UTF-8''image.bin"
        );
        for (path, contents) in [
            ("/data/line\nbreak", "newline"),
            ("/data/-rf", "dash"),
            ("/data/日本語.txt", "unicode"),
            ("/data/$(touch x)", "quoted"),
        ] {
            let (status, body, _) = download(&app, path).await;
            assert_eq!(status, StatusCode::OK, "{path:?}");
            assert_eq!(body, contents.as_bytes(), "{path:?}");
        }
        let (status, ..) = download(&app, "/data/uploads").await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, ..) = download(&app, "/data/missing").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// A Secret's files are named, never read: no sizes, no download, no preview, also through
    /// a link from elsewhere; the kubelet's own entries are left out.
    #[tokio::test]
    async fn a_secrets_files_are_never_shown_or_downloadable() {
        let app = app(&cluster());
        let (status, listing) = list(&app, "/run/secrets/db").await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        assert_eq!(names(&listing), ["password"]);
        assert_eq!(listing["items"][0].get("size"), None);
        assert_eq!(listing["totalSize"], 1);
        for path in [
            "/run/secrets/db/password",
            "/run/secrets/db/..data/password",
            "/data/shortcut",
        ] {
            let (status, body, _) = download(&app, path).await;
            assert_eq!(status, StatusCode::CONFLICT, "{path}");
            let problem: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(problem["summary"]["key"], "files.secret", "{path}");
            assert_eq!(problem["summary"]["params"]["secret"], "db-credentials");
            assert!(!String::from_utf8_lossy(&body).contains("hunter2"));
            let (status, preview) = send(
                &app,
                "GET",
                &format!("{BASE}/preview?{}", query(path)),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT, "{path}");
            assert!(!preview.to_string().contains("hunter2"));
        }
        let (status, _) = upload(
            &app,
            "/run/secrets/db/password",
            "&replace=true",
            b"x".to_vec(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn the_kernels_files_are_not_shown() {
        let app = app(&cluster());
        let (status, problem) = list(&app, "/proc/1").await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["summary"]["key"], "files.kernel");
        let (status, ..) = download(&app, "/proc/1/environ").await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn a_preview_is_text_up_to_its_limit() {
        let app = app(&cluster());
        let preview = |path: &str| {
            let app = app.clone();
            let uri = format!("{BASE}/preview?{}", query(path));
            async move { send(&app, "GET", &uri, None).await }
        };
        let (status, text) = preview("/data/report.csv").await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(
            text,
            json!({"path": "/data/report.csv", "size": 8, "text": "a,b\n1,2\n", "tooLarge": false})
        );
        let (_, binary) = preview("/data/image.bin").await;
        assert_eq!(binary["text"], Value::Null);
        assert_eq!(binary["tooLarge"], false);
        let (_, large) = preview("/tmp/big.log").await;
        assert_eq!(large["size"], 1_000_001);
        assert_eq!(large["tooLarge"], true);
        assert_eq!(large["text"], Value::Null);
    }

    #[tokio::test]
    async fn upload_keeps_the_file_when_stat_is_denied() {
        let cluster = cluster();
        cluster.update(|s| {
            s.stream_error.insert(
                "shop/web-1 stat -c %f %s %Y %n -- /data/report.csv".to_owned(),
                b"stat: cannot stat '/data/report.csv': Permission denied".to_vec(),
            );
        });
        let app = app(&cluster);
        let (status, problem) = upload(&app, "/data/report.csv", "", b"new".to_vec()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["summary"]["key"], "files.permissionDenied");
        assert_eq!(download(&app, "/data/report.csv").await.1, b"a,b\n1,2\n");
    }

    #[tokio::test]
    async fn an_upload_writes_the_file_and_replaces_one_only_when_asked() {
        let app = app(&cluster());
        let (status, answer) = upload(&app, "/data/uploads/new file.bin", "", binary()).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        let (_, body, _) = download(&app, "/data/uploads/new file.bin").await;
        assert_eq!(body, binary());

        let (status, problem) = upload(&app, "/data/report.csv", "", b"new".to_vec()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["summary"]["key"], "files.exists");
        let (status, _) = upload(&app, "/data/report.csv", "&replace=true", b"new".to_vec()).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(download(&app, "/data/report.csv").await.1, b"new");

        let (status, problem) =
            upload(&app, "/config/app.yaml", "&replace=true", b"x".to_vec()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["summary"]["key"], "files.configMapReadOnly");
        assert_eq!(problem["summary"]["params"]["object"], "web-config");
    }

    /// A database refuses to read its configuration once another user owns it, so a file that is
    /// replaced keeps its owner and permission bits, and nothing is left beside it.
    #[tokio::test]
    async fn a_replaced_file_keeps_its_owner_and_permissions() {
        let cluster = cluster();
        let rights = ("999:999".to_owned(), "600".to_owned());
        cluster.update(|s| {
            let files = s.files.get_mut("shop/web-1").unwrap();
            files
                .rights
                .insert("/data/report.csv".to_owned(), rights.clone());
        });
        let app = app(&cluster);
        let (_, before) = list(&app, "/data").await;
        let (status, _) = upload(&app, "/data/report.csv", "&replace=true", b"new".to_vec()).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(download(&app, "/data/report.csv").await.1, b"new");
        cluster.update(|s| {
            assert_eq!(s.files["shop/web-1"].rights["/data/report.csv"], rights);
        });
        let (_, after) = list(&app, "/data").await;
        assert_eq!(names(&after), names(&before));
    }

    #[tokio::test]
    async fn a_folder_is_made_renamed_and_deleted() {
        let app = app(&cluster());
        let post = |uri: &'static str, body: Value| {
            let app = app.clone();
            async move { send(&app, "POST", &format!("{BASE}/{uri}"), Some(&body)).await }
        };
        let (status, answer) = post("folders", json!({"path": "/data/-new folder"})).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        let (status, problem) = post("folders", json!({"path": "/data/-new folder"})).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["summary"]["key"], "files.exists");

        let (status, answer) = post(
            "moves",
            json!({"path": "/data/-new folder", "to": "/data/line\nbreak 2"}),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        let (status, problem) = post(
            "moves",
            json!({"path": "/data/a b", "to": "/data/report.csv"}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["summary"]["key"], "files.exists");
        let (status, _) = post("moves", json!({"path": "/data/a b", "to": "/data/../x"})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let delete = |path: &str| {
            let app = app.clone();
            let uri = format!("{BASE}/entries?{}", query(path));
            async move { send(&app, "DELETE", &uri, None).await }
        };
        let (status, answer) = delete("/data/line\nbreak 2").await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        let (_, listing) = list(&app, "/data").await;
        assert!(!names(&listing).contains(&"line\nbreak 2"));
        assert!(names(&listing).contains(&"line\nbreak"));

        for (path, key) in [
            ("/data", "files.mountPoint"),
            ("/", "files.mountPoint"),
            ("/run", "files.mountPoint"),
            ("/config/app.yaml", "files.configMapReadOnly"),
        ] {
            let (status, problem) = delete(path).await;
            assert_eq!(status, StatusCode::CONFLICT, "{path}");
            assert_eq!(problem["summary"]["key"], key, "{path}");
        }
        // Deleting again what an earlier deletion took is no failure.
        assert_eq!(
            delete("/data/line\nbreak 2").await.0,
            StatusCode::NO_CONTENT
        );
    }

    #[tokio::test]
    async fn a_file_or_folder_is_moved_and_copied_to_another_mount() {
        let app = app(&cluster());
        let post = async |uri: &str, path: &str, to: &str, replace: bool| {
            let body = json!({"path": path, "to": to, "replace": replace});
            let (status, answer) = send(&app, "POST", &format!("{BASE}/{uri}"), Some(&body)).await;
            (status, answer["summary"]["key"].as_str().map(str::to_owned))
        };
        let done = (StatusCode::NO_CONTENT, None);
        assert_eq!(
            post("moves", "/data/-rf", "/data/uploads/-rf", false).await,
            done
        );
        assert_eq!(
            post("copies", "/data/uploads", "/tmp/uploads", false).await,
            done
        );
        assert_eq!(download(&app, "/tmp/uploads/-rf").await.1, b"dash");
        assert_eq!(download(&app, "/data/uploads/-rf").await.1, b"dash");

        // A folder at the new path is replaced whole, not merged or moved into.
        assert_eq!(
            upload(&app, "/tmp/uploads/old", "", b"x".to_vec()).await.0,
            done.0
        );
        assert_eq!(
            post("copies", "/data/uploads", "/tmp/uploads", false)
                .await
                .1
                .as_deref(),
            Some("files.exists")
        );
        assert_eq!(
            post("moves", "/data/uploads", "/tmp/uploads", true).await,
            done
        );
        assert_eq!(names(&list(&app, "/tmp/uploads").await.1), ["-rf"]);
        assert_eq!(names(&list(&app, "/tmp").await.1), ["uploads", "big.log"]);
        assert_eq!(list(&app, "/data/uploads").await.0, StatusCode::NOT_FOUND);

        // A ConfigMap's file is a copy of what it holds.
        assert_eq!(
            post("copies", "/config/app.yaml", "/data/app.yaml", false).await,
            done
        );
        assert_eq!(download(&app, "/data/app.yaml").await.1, b"port: 80\n");
    }

    fn file_of(cluster: &MemoryCluster, path: &str) -> Option<Vec<u8>> {
        let mut found = None;
        cluster.update(|s| {
            if let Some(MemoryNode::File(data)) = s.files["shop/web-1"].nodes.get(path) {
                found = Some(data.clone());
            }
        });
        found
    }

    fn staged(cluster: &MemoryCluster) -> bool {
        let mut staged = false;
        cluster.update(|s| {
            let mut paths = s.files["shop/web-1"].nodes.keys();
            staged = paths.any(|path| path.contains(".zeabur-"));
        });
        staged
    }

    /// The container goes on with a copy that nobody waits for, and it never writes to the
    /// destination itself.
    #[tokio::test(start_paused = true)]
    async fn a_copy_that_does_not_end_leaves_both_files_as_they_were() {
        for (uri, replace) in [("copies", true), ("copies", false), ("moves", true)] {
            let cluster = cluster();
            cluster.update(|s| {
                let files = s.files.get_mut("shop/web-1").unwrap();
                files.stalled.push("cp".to_owned());
            });
            let app = app(&cluster);
            let to = if replace {
                "/data/report.csv"
            } else {
                "/data/new.log"
            };
            let before = file_of(&cluster, to);
            let body = json!({"path": "/tmp/big.log", "to": to, "replace": replace});
            let (status, problem) = send(&app, "POST", &format!("{BASE}/{uri}"), Some(&body)).await;
            assert_eq!(status, StatusCode::CONFLICT, "{uri}: {problem}");
            assert_eq!(problem["summary"]["key"], "files.tooLong", "{uri}");
            assert_eq!(file_of(&cluster, to), before, "{uri}");
            assert!(file_of(&cluster, "/tmp/big.log").is_some(), "{uri}");
        }
    }

    /// A name that somebody takes during a copy or an upload stays theirs.
    #[tokio::test]
    async fn a_name_taken_in_the_meantime_is_kept() {
        for uri in ["copies", "moves"] {
            let cluster = cluster();
            let to = "/data/new.log";
            cluster.update(|s| {
                let files = s.files.get_mut("shop/web-1").unwrap();
                files.made_during_copy = Some((to.to_owned(), b"later".to_vec()));
            });
            let app = app(&cluster);
            let body = json!({"path": "/tmp/big.log", "to": to});
            let (status, problem) = send(&app, "POST", &format!("{BASE}/{uri}"), Some(&body)).await;
            assert_eq!(status, StatusCode::CONFLICT, "{uri}: {problem}");
            assert_eq!(problem["summary"]["key"], "files.exists", "{uri}");
            assert_eq!(file_of(&cluster, to).unwrap(), b"later", "{uri}");
            assert!(file_of(&cluster, "/tmp/big.log").is_some(), "{uri}");
            assert!(!staged(&cluster), "{uri}");
        }

        let cluster = cluster();
        let app = app(&cluster);
        let path = "/data/new";
        let mut socket = connect(app, &upload_at(path, "", 8)).await;
        assert_eq!(frame(&mut socket).await["bytes"], 0);
        cluster.update(|s| {
            s.files.get_mut("shop/web-1").unwrap().file(path, "later");
        });
        socket
            .send(Message::binary(b"incoming".to_vec()))
            .await
            .unwrap();
        assert_eq!(ended(&mut socket).await.0, StatusCode::CONFLICT);
        assert_eq!(file_of(&cluster, path).unwrap(), b"later");
        assert!(!staged(&cluster));
    }

    #[tokio::test]
    async fn a_file_that_changes_while_it_is_moved_stays() {
        let cluster = cluster();
        cluster.update(|s| {
            let files = s.files.get_mut("shop/web-1").unwrap();
            files.busy.push("/tmp/big.log".to_owned());
        });
        let app = app(&cluster);
        let body = json!({"path": "/tmp/big.log", "to": "/data/new.log"});
        let (status, problem) = send(&app, "POST", &format!("{BASE}/moves"), Some(&body)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "files.sourceChanged");
        assert_eq!(problem["summary"]["params"]["path"], "/tmp/big.log");
        assert!(file_of(&cluster, "/tmp/big.log").is_some());
        assert!(file_of(&cluster, "/data/new.log").is_none());
        assert!(!staged(&cluster));
        let (status, _) = send(&app, "POST", &format!("{BASE}/copies"), Some(&body)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    /// A person who leaves the page during a long copy finds the new file in its place.
    #[tokio::test]
    async fn a_replacement_ends_after_its_request_is_gone() {
        let cluster = cluster();
        let app = app(&cluster);
        let body = json!({"path": "/tmp/big.log", "to": "/data/report.csv", "replace": true});
        let reads = |read: &dyn Fn(&State) -> bool| {
            let mut answer = false;
            cluster.update(|s| answer = read(s));
            answer
        };
        {
            let uri = format!("{BASE}/moves");
            let mut request = std::pin::pin!(send(&app, "POST", &uri, Some(&body)));
            while !reads(&|s| s.streams.iter().any(|(_, command)| command[0] == "cp")) {
                assert!(futures_util::poll!(request.as_mut()).is_pending());
                tokio::task::yield_now().await;
            }
        }
        let replaced = async {
            while !reads(&|s| {
                let files = &s.files["shop/web-1"].nodes;
                files.get("/data/report.csv") == Some(&MemoryNode::File(vec![b'x'; 1_000_001]))
                    && !files.keys().any(|path| path.contains(".zeabur-"))
            }) {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), replaced)
            .await
            .expect("the new file is in its place and nothing is beside it");
    }

    #[tokio::test]
    async fn a_move_and_a_copy_are_refused_where_a_mount_takes_none() {
        let mut state = files();
        state
            .link("/data/config", "/config")
            .link("/data/db", "/run/secrets/db");
        let cluster = cluster();
        cluster.update(|s| {
            s.files.insert("shop/web-1".to_owned(), state);
        });
        let app = app(&cluster);
        for (uri, path, to, key) in [
            ("moves", "/data", "/tmp/data", "files.mountPoint"),
            ("copies", "/data", "/tmp/data", "files.mountPoint"),
            ("copies", "/run", "/tmp/run", "files.mountPoint"),
            (
                "moves",
                "/config/app.yaml",
                "/tmp/a",
                "files.configMapReadOnly",
            ),
            ("moves", "/data/a b", "/config/a", "files.configMapReadOnly"),
            // Through a link to the mount.
            (
                "moves",
                "/data/a b",
                "/data/config/a",
                "files.configMapReadOnly",
            ),
            ("copies", "/data/db/password", "/tmp/a", "files.secret"),
            (
                "copies",
                "/run/secrets/db/password",
                "/tmp/a",
                "files.secret",
            ),
            ("copies", "/proc/1/environ", "/tmp/a", "files.kernel"),
            (
                "copies",
                "/data/uploads",
                "/data/uploads/in",
                "files.intoItself",
            ),
            ("copies", "/data/missing", "/tmp/a", "files.notFound"),
        ] {
            let body = json!({"path": path, "to": to, "replace": true});
            let (status, problem) = send(&app, "POST", &format!("{BASE}/{uri}"), Some(&body)).await;
            assert!(status.is_client_error(), "{path}: {problem}");
            assert_eq!(problem["summary"]["key"], key, "{path} to {to}: {problem}");
        }
        assert_eq!(download(&app, "/data/a b").await.1, b"space");
    }

    /// `/var/run` is a link to `/run`, as in Debian and Alpine. A disk, a ConfigMap and a Secret
    /// are mounted below `mounted`, one of the two.
    fn linked(mounted: &str) -> MemoryCluster {
        let mut pod = serde_json::to_value(pod()).unwrap();
        pod["spec"]["containers"][0]["volumeMounts"] = json!([
            {"name": "data", "mountPath": format!("{mounted}/app")},
            {"name": "config", "mountPath": format!("{mounted}/config")},
            {"name": "db", "mountPath": format!("{mounted}/secrets/db")}
        ]);
        let mut files = MemoryFiles::default();
        files
            .link("/var/run", "/run")
            .file("/run/app/rows", "kept")
            .file("/run/config/app.yaml", "port: 80")
            .file("/run/secrets/db/password", "hunter2")
            .file("/srv/notes", "notes")
            .link("/srv/app", "/var/run/app");
        let cluster = cluster();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().pods =
                vec![serde_json::from_value(pod.clone()).unwrap()];
            s.files.insert("shop/web-1".to_owned(), files.clone());
        });
        cluster
    }

    fn files_of(cluster: &MemoryCluster) -> MemoryFiles {
        cluster.inspect(|s| s.files["shop/web-1"].clone()).unwrap()
    }

    async fn delete(app: &Router, path: &str) -> (StatusCode, Value) {
        send(
            app,
            "DELETE",
            &format!("{BASE}/entries?{}", query(path)),
            None,
        )
        .await
    }

    async fn preview(app: &Router, path: &str) -> (StatusCode, Value) {
        let uri = format!("{BASE}/preview?{}", query(path));
        send(app, "GET", &uri, None).await
    }

    async fn transfer(app: &Router, how: &str, path: &str, to: &str) -> (StatusCode, Value) {
        let body = json!({"path": path, "to": to});
        send(app, "POST", &format!("{BASE}/{how}"), Some(&body)).await
    }

    async fn make_folder(app: &Router, path: &str) -> (StatusCode, Value) {
        let body = json!({"path": path});
        send(app, "POST", &format!("{BASE}/folders"), Some(&body)).await
    }

    /// Every action on what is mounted below `mounted`, asked for below `asked`, is refused as it
    /// is for the mounted path itself, and changes nothing.
    async fn refused_through_a_link(mounted: &str, asked: &str) {
        let cluster = linked(mounted);
        let app = app(&cluster);
        let before = files_of(&cluster);
        let at = |path: &str| format!("{asked}{path}");
        let get = async |what: &str, path: &str| {
            let request = Request::get(format!("{BASE}/{what}?{}", query(path)))
                .body(Body::empty())
                .unwrap();
            let (status, body, _) = raw(&app, request).await;
            (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
        };
        let (disk, config, secret) = (at("/app"), at("/config/new"), at("/secrets/db/password"));
        let answers = [
            ("delete", delete(&app, &disk).await, "files.mountPoint"),
            (
                "move",
                transfer(&app, "moves", &disk, "/srv/moved").await,
                "files.mountPoint",
            ),
            (
                "move into",
                transfer(&app, "moves", "/srv/notes", &config).await,
                "files.configMapReadOnly",
            ),
            (
                "copy",
                transfer(&app, "copies", &secret, "/srv/copied").await,
                "files.secret",
            ),
            (
                "upload",
                upload(&app, &config, "", b"x".to_vec()).await,
                "files.configMapReadOnly",
            ),
            (
                "new folder",
                make_folder(&app, &config).await,
                "files.configMapReadOnly",
            ),
            ("preview", preview(&app, &secret).await, "files.secret"),
            ("download", get("content", &secret).await, "files.secret"),
            (
                "archive",
                get("archive", &at("/secrets/db")).await,
                "files.secret",
            ),
        ];
        let wrong: Vec<String> = answers
            .into_iter()
            .filter(|(_, (_, problem), key)| problem["summary"]["key"] != *key)
            .map(|(action, (status, body), _)| format!("{action}: {status} {body}"))
            .collect();
        let kept = files_of(&cluster) == before;
        assert!(wrong.is_empty() && kept, "files kept: {kept}, {wrong:#?}");
    }

    #[tokio::test]
    async fn a_mount_is_kept_when_it_is_asked_for_through_a_link_to_its_parent() {
        refused_through_a_link("/run", "/var/run").await;
    }

    #[tokio::test]
    async fn a_mount_is_kept_when_the_pod_mounts_it_through_a_link() {
        refused_through_a_link("/var/run", "/run").await;
    }

    #[tokio::test]
    async fn a_link_is_deleted_without_what_it_points_at_and_never_uploaded_over() {
        let cluster = linked("/run");
        let app = app(&cluster);
        let (_, problem) = upload(&app, "/srv/app", "&replace=true", b"x".to_vec()).await;
        assert_eq!(problem["summary"]["key"], "files.notAFile");
        let (status, answer) = delete(&app, "/srv/app").await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        let left = files_of(&cluster).nodes;
        assert!(!left.contains_key("/srv/app"));
        assert!(left.contains_key("/run/app/rows"));
    }

    #[tokio::test]
    async fn files_are_written_and_deleted_through_a_link_to_a_folder() {
        let cluster = linked("/var/run");
        let app = app(&cluster);
        for (status, answer) in [
            upload(&app, "/srv/app/new", "", b"x".to_vec()).await,
            upload(&app, "/srv/app/rows", "&replace=true", b"new".to_vec()).await,
            make_folder(&app, "/srv/app/folder").await,
            transfer(&app, "moves", "/srv/app/new", "/srv/app/folder/moved").await,
            delete(&app, "/srv/app/folder").await,
        ] {
            assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        }
        assert_eq!(download(&app, "/run/app/rows").await.1, b"new");
        assert_eq!(names(&list(&app, "/run/app").await.1), ["rows"]);
    }

    /// Nothing is deleted or moved while Zeabur cannot tell where each volume is.
    #[tokio::test]
    async fn nothing_is_deleted_or_moved_while_the_place_of_a_mount_is_unknown() {
        let cluster = linked("/run");
        cluster.update(|s| {
            let files = s.files.get_mut("shop/web-1").unwrap();
            files
                .nodes
                .retain(|path, _| !path.starts_with("/run/config"));
        });
        let app = app(&cluster);
        let before = files_of(&cluster);
        for (status, problem) in [
            delete(&app, "/srv/notes").await,
            transfer(&app, "moves", "/srv/notes", "/srv/moved").await,
        ] {
            assert_eq!(status, StatusCode::CONFLICT, "{problem}");
            assert_eq!(problem["summary"]["key"], "files.mountUnknown");
            assert_eq!(problem["summary"]["params"]["path"], "/run/config");
        }
        assert_eq!(files_of(&cluster), before);
        assert_eq!(preview(&app, "/srv/notes").await.1["text"], "notes");
    }

    #[tokio::test]
    async fn an_answer_about_links_that_does_not_read_refuses_the_action() {
        let cluster = linked("/run");
        let command = "find /srv /run/app /run/config /run/secrets/db -maxdepth 0 -print0 \
                       -exec readlink -f -- {} ;";
        cluster.update(|s| {
            s.stream_output.insert(
                format!("shop/web-1 {command}"),
                b"/srv\0/srv\n/elsewhere\0/run/app\n".to_vec(),
            );
        });
        let app = app(&cluster);
        let before = files_of(&cluster);
        let (status, problem) = delete(&app, "/srv/notes").await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{problem}");
        assert_eq!(files_of(&cluster), before);
    }

    /// An image without `find` or `readlink` still takes the writes that need neither, checked
    /// by the paths as they are written.
    #[tokio::test]
    async fn an_image_without_find_or_readlink_still_takes_writes() {
        for tool in ["find", "readlink"] {
            let cluster = linked("/run");
            cluster.update(|s| {
                let files = s.files.get_mut("shop/web-1").unwrap();
                files.missing.push(tool.to_owned());
            });
            let app = app(&cluster);
            for (status, answer) in [
                upload(&app, "/srv/new", "", b"x".to_vec()).await,
                make_folder(&app, "/srv/folder").await,
                delete(&app, "/srv/notes").await,
            ] {
                assert_eq!(status, StatusCode::NO_CONTENT, "{tool}: {answer}");
            }
            let (_, problem) = delete(&app, "/run/app").await;
            assert_eq!(problem["summary"]["key"], "files.mountPoint", "{tool}");
            let (_, answer) = preview(&app, "/run/app/rows").await;
            if tool == "find" {
                assert_eq!(answer["text"], "kept");
            } else {
                assert_eq!(answer["summary"]["key"], "files.noTools");
            }
        }
    }

    #[tokio::test]
    async fn a_search_finds_names_below_a_folder_but_not_the_kernels() {
        let app = app(&cluster());
        let search = async |path: &str, text: &str| {
            let query = form_urlencoded::Serializer::new(String::new())
                .append_pair("path", path)
                .append_pair("filter", text)
                .finish();
            send(&app, "GET", &format!("{BASE}/matches?{query}"), None).await
        };
        let (status, found) = search("/", "REPORT").await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["items"][0]["folder"], "/data");
        assert_eq!(found["items"][0]["entry"]["name"], "report.csv");
        assert_eq!(found["more"], false);
        // A Secret's file has no size, and the kubelet's own copy of it is left out.
        let (_, found) = search("/", "password").await;
        assert_eq!(
            found["items"],
            json!([{"folder": "/run/secrets/db", "entry": {
                "name": "password", "type": "file", "link": true, "modified": 1_760_000_000}}])
        );
        assert_eq!(search("/", "environ").await.1["items"], json!([]));
        for text in ["", "a/b"] {
            assert_eq!(search("/data", text).await.0, StatusCode::BAD_REQUEST);
        }
    }

    #[tokio::test]
    async fn a_folder_downloads_as_an_archive_unless_it_reaches_into_a_mount() {
        let cluster = cluster();
        cluster.update(|s| {
            if let Some(files) = s.files.get_mut("shop/web-1") {
                files.file("/app/public/a b.html", "page");
            }
        });
        let app = app(&cluster);
        let archive = async |path: &str| {
            let request = Request::get(format!("{BASE}/archive?{}", query(path)))
                .body(Body::empty())
                .unwrap();
            raw(&app, request).await
        };
        let (status, bytes, headers) = archive("/app").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], "application/x-tar");
        let held = |text: &[u8]| bytes.windows(text.len()).any(|w| w == text);
        assert!(held(b"./app/public/a b.html") && held(b"page"));
        for (path, key) in [
            ("/", "files.mountPoint"),
            ("/run", "files.mountPoint"),
            ("/run/secrets/db", "files.secret"),
            ("/proc", "files.kernel"),
            ("/data/report.csv", "files.notADirectory"),
        ] {
            let (status, bytes, _) = archive(path).await;
            assert_eq!(status, StatusCode::CONFLICT, "{path}");
            let problem: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(problem["summary"]["key"], key, "{path}");
        }
    }

    #[tokio::test]
    async fn a_refused_exec_names_the_right() {
        let cluster = cluster();
        cluster.update(|s| {
            s.exec_refused.insert("shop/web-1".to_owned());
        });
        let (status, problem) = list(&app(&cluster), "/data").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(problem["kind"], "forbidden");
        assert_eq!(
            problem["denied"],
            json!({"verb": "get", "group": "", "resource": "pods/exec",
                   "name": "web-1", "namespace": "shop"})
        );
    }

    fn with_debug_container(cluster: &MemoryCluster, mounts: &Value) {
        cluster.update(|state| {
            let pod = &mut state.objects.get_mut("shop").unwrap().pods[0];
            let mut value = serde_json::to_value(&*pod).unwrap();
            value["spec"]["ephemeralContainers"] = json!([{"name": "zeabur-debug-abcdef",
                "image": "busybox", "targetContainerName": "web", "volumeMounts": mounts}]);
            value["status"]["ephemeralContainerStatuses"] = json!([{"name": "zeabur-debug-abcdef",
                "image": "busybox", "imageID": "", "ready": false, "restartCount": 0,
                "state": {"running": {}}}]);
            *pod = serde_json::from_value(value).unwrap();
        });
    }

    /// An image without `tar` (distroless) is read through a debug container that mounts its
    /// volumes; until there is one, the answer says whether the person may add it.
    #[tokio::test]
    async fn an_image_without_tar_is_read_through_a_debug_container() {
        let cluster = cluster();
        cluster.update(|s| {
            s.without_shell.insert("shop/web-1".to_owned());
        });
        let app = app(&cluster);
        let (status, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(status, StatusCode::OK, "{files}");
        assert_eq!(
            files["reader"],
            json!({"kind": "none", "canAddDebugContainer": true})
        );
        let (status, problem) = list(&app, "/data").await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["summary"]["key"], "files.noTools");

        // A debug container from before it mounted volumes (a terminal's) does not do.
        with_debug_container(&cluster, &json!([]));
        let (_, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(files["reader"]["kind"], "none");

        let all = json!([{"name": "data", "mountPath": "/data"},
                         {"name": "config", "mountPath": "/config", "readOnly": true},
                         {"name": "db", "mountPath": "/run/secrets/db"},
                         {"name": "scratch", "mountPath": "/tmp"}]);
        with_debug_container(&cluster, &all);
        let (_, files) = send(&app, "GET", BASE, None).await;
        assert_eq!(
            files["reader"],
            json!({"kind": "debugContainer", "via": "zeabur-debug-abcdef"})
        );
        let via = "&via=zeabur-debug-abcdef";
        let (status, listing) = send(
            &app,
            "GET",
            &format!("{BASE}/entries?{}{via}", query("/data")),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        assert!(names(&listing).contains(&"report.csv"));
        let (status, problem) = send(
            &app,
            "GET",
            &format!("{BASE}/entries?{}{via}", query("/app")),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(problem["summary"]["key"], "files.imageUnreachable");
        let (status, _) = send(
            &app,
            "GET",
            &format!("{BASE}/content?{}{via}", query("/run/secrets/db/password")),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, _) = send(
            &app,
            "GET",
            &format!("{BASE}/entries?{}&via=zeabur-debug-other", query("/data")),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_debug_container_checks_the_deepest_mount_even_through_links() {
        let cluster = cluster();
        cluster.update(|s| {
            let pod = &mut s.objects.get_mut("shop").unwrap().pods[0];
            let mounts = pod.spec.as_mut().unwrap().containers[0]
                .volume_mounts
                .as_mut()
                .unwrap();
            mounts.push(
                serde_json::from_value(json!({
                    "name": "scratch", "mountPath": "/data/uploads", "subPath": "incoming"
                }))
                .unwrap(),
            );
            s.files
                .get_mut("shop/web-1")
                .unwrap()
                .file("/data/uploads/photo", "original")
                .link("/data/link", "/data/uploads");
        });
        with_debug_container(&cluster, &json!([{"name":"data", "mountPath":"/data"}]));
        let app = app(&cluster);
        for folder in ["/data/uploads", "/data/link"] {
            let photo = format!("{folder}/photo");
            for (method, route, path) in [
                ("GET", "entries", folder),
                ("GET", "matches", folder),
                ("GET", "content", photo.as_str()),
                ("DELETE", "entries", photo.as_str()),
            ] {
                let uri = format!(
                    "{BASE}/{route}?{}&via=zeabur-debug-abcdef&filter=photo",
                    query(path)
                );
                let (status, problem) = send(&app, method, &uri, None).await;
                assert_eq!(status, StatusCode::CONFLICT, "{uri}");
                assert_eq!(problem["summary"]["key"], "files.imageUnreachable");
            }
        }
        let uri = format!("{BASE}/matches?path=/data&via=zeabur-debug-abcdef&filter=photo");
        let (status, found) = send(&app, "GET", &uri, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(found["items"], json!([]));
        assert_eq!(download(&app, "/data/uploads/photo").await.1, b"original");
    }

    /// A debug container does not have the volumes mounted with `subPath`, so they do not count as
    /// unknown.
    #[tokio::test]
    async fn a_debug_container_deletes_what_is_mounted_through_a_link_but_not_the_mount() {
        let cluster = linked("/var/run");
        cluster.update(|s| {
            let pod = &mut s.objects.get_mut("shop").unwrap().pods[0];
            let mut value = serde_json::to_value(&*pod).unwrap();
            value["spec"]["containers"][0]["volumeMounts"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name": "config", "mountPath": "/etc/app.yaml", "subPath": "a"}));
            *pod = serde_json::from_value(value).unwrap();
        });
        let mounts = json!([{"name": "data", "mountPath": "/var/run/app"},
                            {"name": "config", "mountPath": "/var/run/config"},
                            {"name": "db", "mountPath": "/var/run/secrets/db"}]);
        with_debug_container(&cluster, &mounts);
        let app = app(&cluster);
        let delete = async |path: &str| {
            let uri = format!("{BASE}/entries?{}&via=zeabur-debug-abcdef", query(path));
            send(&app, "DELETE", &uri, None).await
        };
        let (_, problem) = delete("/var/run/app").await;
        assert_eq!(problem["summary"]["key"], "files.mountPoint");
        let (status, answer) = delete("/var/run/app/rows").await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        assert_eq!(names(&list(&app, "/run/app").await.1), Vec::<&str>::new());
    }

    /// The plan for a debug container mounts the volumes, and once it runs the files are read
    /// through it.
    #[tokio::test]
    async fn a_debug_container_planned_for_files_mounts_the_volumes() {
        let cluster = cluster();
        cluster.update(|s| {
            s.without_shell.insert("shop/web-1".to_owned());
        });
        let app = app(&cluster);
        let (status, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(
                &json!({"changes": [{"op": "debugContainer", "pod": "web-1", "container": "web"}]}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let after = &planned["objects"][0]["after"]["spec"]["ephemeralContainers"][0];
        let paths: Vec<&str> = after["volumeMounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["mountPath"].as_str().unwrap())
            .collect();
        assert_eq!(paths, ["/data", "/config", "/run/secrets/db", "/tmp"]);
    }
}
