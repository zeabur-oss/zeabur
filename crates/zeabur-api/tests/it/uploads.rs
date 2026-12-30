//! An upload into a container's files, over a real WebSocket: what is refused before a byte is
//! taken, how fast the bytes are taken, and what an upload that breaks off leaves behind.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::Router;
    use futures_util::SinkExt as _;
    use serde_json::{Value, json};
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use tokio_tungstenite::tungstenite::{Error as WsError, Message};
    use tower::ServiceExt as _;
    use zeabur_api::Options;
    use zeabur_kube::memory::{MemoryCluster, MemoryFiles, MemoryNode, State};
    use zeabur_kube::{Cluster, NamespaceObjects};

    use crate::common::app;
    use crate::socket::{
        Socket, WAIT, close_code, connect, connect_from, frame, next, signed_in, skip,
    };

    const OLD: &[u8] = b"old";

    /// A pod with `/data/report.csv`.
    fn cluster() -> MemoryCluster {
        let pod = serde_json::from_value(json!({
            "metadata": {"name": "web-1", "namespace": "shop"},
            "spec": {
                "containers": [{"name": "web", "image": "web:1", "volumeMounts": [
                    {"name": "data", "mountPath": "/data"}
                ]}],
                "volumes": [{"name": "data", "persistentVolumeClaim": {"claimName": "data"}}]
            },
            "status": {"phase": "Running", "containerStatuses": [
                {"name": "web", "image": "web:1", "imageID": "", "ready": true,
                 "restartCount": 0, "state": {"running": {}}}
            ]}
        }))
        .unwrap();
        let mut files = MemoryFiles::default();
        files.file("/data/report.csv", OLD);
        MemoryCluster::new(State {
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    pods: vec![pod],
                    ..NamespaceObjects::default()
                },
            )]),
            files: BTreeMap::from([("shop/web-1".to_owned(), files)]),
            ..State::default()
        })
    }

    /// The files of `/data`, with what Zeabur makes for an upload.
    fn data(cluster: &MemoryCluster) -> BTreeMap<String, Vec<u8>> {
        cluster
            .inspect(|s| {
                let nodes = &s.files["shop/web-1"].nodes;
                nodes
                    .iter()
                    .filter_map(|(path, node)| match node {
                        MemoryNode::File(bytes) => Some((path.clone(), bytes.clone())),
                        MemoryNode::Directory | MemoryNode::Link(_) => path
                            .contains(".zeabur-")
                            .then(|| (path.clone(), Vec::new())),
                    })
                    .collect()
            })
            .unwrap()
    }

    fn only(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        BTreeMap::from([("/data/report.csv".to_owned(), bytes.to_vec())])
    }

    /// Waits until an upload took its folder away again, and gives what is left.
    async fn cleaned(cluster: &MemoryCluster) -> BTreeMap<String, Vec<u8>> {
        let gone = async {
            while data(cluster).keys().any(|path| path.contains(".zeabur-")) {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(WAIT, gone)
            .await
            .expect("the folder of the upload is gone");
        data(cluster)
    }

    fn at(size: usize) -> String {
        format!(
            "/api/v1/projects/shop/pods/web-1/files/upload\
             ?path=%2Fdata%2Freport.csv&replace=true&size={size}"
        )
    }

    fn received(bytes: usize) -> Value {
        json!({"type": "received", "bytes": bytes})
    }

    async fn send(socket: &mut Socket, bytes: &[u8]) {
        socket.send(Message::binary(bytes.to_vec())).await.unwrap();
    }

    /// An upload of `size` bytes that waits for the first one.
    async fn started(router: Router, size: usize) -> Socket {
        let mut socket = connect(router, &at(size)).await;
        assert_eq!(frame(&mut socket).await, received(0));
        socket
    }

    #[tokio::test]
    async fn each_message_is_confirmed_and_the_file_is_there_when_it_is_done() {
        let cluster = cluster();
        let mut socket = started(app(&cluster), 7).await;
        send(&mut socket, b"new").await;
        assert_eq!(frame(&mut socket).await, received(3));
        assert_eq!(data(&cluster)["/data/report.csv"], OLD);
        send(&mut socket, b"file").await;
        assert_eq!(frame(&mut socket).await, received(7));
        assert_eq!(frame(&mut socket).await, json!({"type": "done"}));
        assert_eq!(data(&cluster), only(b"newfile"));
        assert_eq!(close_code(&mut socket).await.0, CloseCode::Normal);
    }

    #[tokio::test]
    async fn an_empty_file_needs_no_bytes() {
        let cluster = cluster();
        let mut socket = started(app(&cluster), 0).await;
        assert_eq!(frame(&mut socket).await, json!({"type": "done"}));
        assert_eq!(data(&cluster), only(b""));
    }

    /// The first frame is the refusal: the server never asks for the bytes.
    #[tokio::test]
    async fn an_upload_is_refused_before_its_first_byte() {
        let base = "/api/v1/projects/shop/pods/web-1/files/upload?size=3&path=";
        for (path, status, key) in [
            (at(100_000_001), 400, json!("files.tooLarge")),
            (
                format!("{base}%2Fdata%2Freport.csv"),
                409,
                json!("files.exists"),
            ),
            (
                format!("{base}%2Fdata&replace=true"),
                409,
                json!("files.mountPoint"),
            ),
            (
                format!("{base}%2F"),
                400,
                json!("problem.summary.bad-request"),
            ),
            (
                at(3).replace("size=3", "size=three"),
                400,
                json!("problem.summary.bad-request"),
            ),
            (
                at(3).replace("web-1", "web-2"),
                404,
                json!("problem.summary.not-found"),
            ),
        ] {
            let cluster = cluster();
            let mut socket = connect(app(&cluster), &path).await;
            let error = frame(&mut socket).await;
            assert_eq!(error["type"], "error", "{path}");
            assert_eq!(error["problem"]["status"], status, "{path}: {error}");
            assert_eq!(error["problem"]["summary"]["key"], key, "{path}: {error}");
            assert_eq!(close_code(&mut socket).await.0, CloseCode::Normal);
            assert_eq!(data(&cluster), only(OLD), "{path}");
        }
    }

    #[tokio::test]
    async fn an_upload_takes_create_on_pods_exec_not_just_get() {
        let cluster = cluster();
        cluster.update(|s| {
            s.refused_rights.insert("create pods/exec".to_owned());
        });
        let mut socket = connect(app(&cluster), &at(3)).await;
        let error = frame(&mut socket).await;
        assert_eq!(error["problem"]["status"], 403, "{error}");
        assert_eq!(error["problem"]["denied"]["verb"], "create");
        assert_eq!(error["problem"]["denied"]["resource"], "pods/exec");
    }

    #[tokio::test]
    async fn another_origin_cannot_upload() {
        let refused = connect_from(app(&cluster()), &at(3), Some("https://attacker.example")).await;
        let Err(WsError::Http(response)) = refused else {
            panic!("the handshake was not refused");
        };
        assert_eq!(response.status(), 403);
    }

    #[tokio::test]
    async fn a_plain_request_is_refused_as_a_problem() {
        let request = axum::http::Request::get(at(3))
            .header("host", "zeabur.example")
            .header("origin", "https://zeabur.example")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app(&cluster()).oneshot(request).await.unwrap();
        assert_eq!(response.status(), 400);
        assert_eq!(
            response.headers()["content-type"],
            "application/problem+json"
        );
    }

    #[tokio::test]
    async fn more_bytes_than_announced_are_refused() {
        let cluster = cluster();
        let mut socket = started(app(&cluster), 3).await;
        send(&mut socket, b"four").await;
        assert_eq!(frame(&mut socket).await["type"], "error");
        assert_eq!(cleaned(&cluster).await, only(OLD));
    }

    #[tokio::test]
    async fn an_upload_that_closes_too_early_leaves_the_old_file_and_nothing_else() {
        for clean in [true, false] {
            let cluster = cluster();
            let mut socket = started(app(&cluster), 6).await;
            send(&mut socket, b"new").await;
            assert_eq!(frame(&mut socket).await, received(3));
            assert!(data(&cluster).keys().any(|p| p.contains(".zeabur-")));
            if clean {
                socket.close(None).await.unwrap();
            }
            drop(socket);
            assert_eq!(cleaned(&cluster).await, only(OLD));
        }
    }

    #[tokio::test]
    async fn signing_out_ends_an_upload() {
        let cluster = cluster();
        let (sign_out, signed_out) = tokio::sync::watch::channel(false);
        let same: Arc<dyn Cluster> = Arc::new(cluster.clone());
        let renewed = move || Arc::clone(&same);
        let router = signed_in(cluster.clone(), renewed, signed_out, Options::default());
        let mut socket = started(router, 6).await;
        sign_out.send_replace(true);
        assert_eq!(close_code(&mut socket).await.0, CloseCode::from(4002));
        assert_eq!(cleaned(&cluster).await, only(OLD));
    }

    #[tokio::test]
    async fn an_upload_without_bytes_for_a_minute_ends() {
        let cluster = cluster();
        let mut socket = started(app(&cluster), 6).await;
        skip(Duration::from_secs(50)).await;
        send(&mut socket, b"new").await;
        assert_eq!(frame(&mut socket).await, received(3));
        skip(Duration::from_secs(50)).await;
        // The answer to a ping comes only while the upload goes on.
        socket.send(Message::Ping(Vec::new().into())).await.unwrap();
        assert!(next(&mut socket).await.is_pong());
        skip(Duration::from_secs(20)).await;
        assert_eq!(close_code(&mut socket).await.0, CloseCode::from(4001));
        assert_eq!(cleaned(&cluster).await, only(OLD));
    }

    /// The person's token expires while the bytes come, then the person signs out: the clean-up
    /// takes the last token of the session.
    #[tokio::test]
    async fn an_upload_that_outlasts_its_token_is_cleaned_up_after_a_sign_out() {
        let first = cluster();
        let (keep, mut later) = tokio::sync::watch::channel(None::<MemoryCluster>);
        let old = first.clone();
        // Another cluster with the same files, because clones share what they refuse.
        let renewed = move || -> Arc<dyn Cluster> {
            let files = old.inspect(|s| s.files.clone()).unwrap();
            let cluster = cluster();
            cluster.update(|s| s.files = files);
            keep.send_replace(Some(cluster.clone()));
            Arc::new(cluster)
        };
        let (sign_out, signed_out) = tokio::sync::watch::channel(false);
        let router = signed_in(first.clone(), renewed, signed_out, Options::default());
        let mut socket = started(router, 6).await;
        send(&mut socket, b"new").await;
        assert_eq!(frame(&mut socket).await, received(3));
        first.update(|s| {
            s.exec_refused.insert("shop/web-1".to_owned());
        });
        skip(Duration::from_secs(30)).await;
        let later = later.wait_for(Option::is_some).await.unwrap().clone();
        let later = later.unwrap();
        assert!(data(&later).keys().any(|p| p.contains(".zeabur-")));
        sign_out.send_replace(true);
        assert_eq!(close_code(&mut socket).await.0, CloseCode::from(4002));
        assert_eq!(cleaned(&later).await, only(OLD));
    }

    /// The browser reads the error of a container that stops taking bytes, although more bytes
    /// are on their way.
    #[tokio::test]
    async fn the_error_of_a_full_disk_arrives_while_bytes_still_come() {
        let cluster = cluster();
        let full = b"tar: report.csv: Wrote only 512 of 10240 bytes: No space left on device\n";
        cluster.update(|s| {
            s.stream_error
                .insert("shop/web-1 tar".to_owned(), full.to_vec());
        });
        let mut socket = connect(app(&cluster), &at(4 << 20)).await;
        for _ in 0..16 {
            send(&mut socket, &vec![0; 64 * 1024]).await;
        }
        let error = loop {
            let frame = frame(&mut socket).await;
            if frame["type"] == "error" {
                break frame;
            }
        };
        assert_eq!(
            error["problem"]["summary"]["key"], "files.noSpace",
            "{error}"
        );
        assert_eq!(close_code(&mut socket).await.0, CloseCode::Normal);
        assert_eq!(cleaned(&cluster).await, only(OLD));
    }
}
