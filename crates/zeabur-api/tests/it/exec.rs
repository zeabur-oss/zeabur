//! The terminal against an in-memory cluster's echo shell, over a real WebSocket: bytes both
//! ways, resizes, the exit code, the server closing at credential expiry and after idling, the
//! problems a refusal or a missing pod or container become, and refusing other origins.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::Router;
    use axum::http::request::Parts;
    use futures_util::{SinkExt as _, StreamExt as _};
    use serde_json::{Value, json};
    use tokio::net::TcpStream;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use tokio_tungstenite::tungstenite::{Error as WsError, Message};
    use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
    use tower::ServiceExt as _;
    use zeabur_api::Options;
    use zeabur_api::access::ClusterAccess;
    use zeabur_core::problem::Problem;
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Cluster, NamespaceObjects, TerminalSize};
    use zeabur_telemetry::Feature;

    use crate::support::{TestApi, recorder, taken};

    type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

    /// How long any one expected message may take.
    const WAIT: Duration = Duration::from_secs(5);

    fn now() -> Timestamp {
        "2026-10-16T09:00:00Z".parse().unwrap()
    }

    fn cluster() -> MemoryCluster {
        let pod: Pod = serde_json::from_value(json!({
            "metadata": {"name": "web-1", "namespace": "shop"},
            "spec": {"containers": [
                {"name": "web", "image": "nginx:1.29"},
                {"name": "worker", "image": "worker:1"}
            ]},
            "status": {"phase": "Running", "containerStatuses": [
                {"name": "web", "image": "nginx:1.29", "imageID": "", "ready": true,
                 "restartCount": 0, "state": {"running": {}}},
                {"name": "worker", "image": "worker:1", "imageID": "", "ready": false,
                 "restartCount": 4, "state": {"waiting": {"reason": "CrashLoopBackOff"}}}
            ]}
        }))
        .unwrap();
        MemoryCluster::new(State {
            logs: BTreeMap::from([("shop/web-1".to_owned(), "one\ntwo\n".to_owned())]),
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    pods: vec![pod],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    async fn serve(router: Router) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        address
    }

    fn app(cluster: &MemoryCluster) -> Router {
        TestApi::new(cluster).with_clock(now).router()
    }

    async fn connect_from(
        router: Router,
        query: &str,
        origin: Option<&str>,
    ) -> Result<Socket, WsError> {
        let address = serve(router).await;
        let mut request = format!("ws://{address}/api/v1/projects/shop/pods/web-1/exec{query}")
            .into_client_request()
            .unwrap();
        let origin = origin.map_or_else(|| format!("http://{address}"), str::to_owned);
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
        tokio_tungstenite::connect_async(request)
            .await
            .map(|(socket, _)| socket)
    }

    async fn connect(router: Router, query: &str) -> Socket {
        connect_from(router, query, None).await.unwrap()
    }

    async fn next(socket: &mut Socket) -> Message {
        tokio::time::timeout(WAIT, socket.next())
            .await
            .expect("no message in time")
            .expect("the socket ended")
            .unwrap()
    }

    async fn frame(socket: &mut Socket) -> Value {
        loop {
            let message = next(socket).await;
            if let Message::Text(text) = &message {
                return serde_json::from_str(text).unwrap();
            }
            assert!(
                message.is_binary(),
                "expected a control frame, got {message:?}"
            );
        }
    }

    /// Reads terminal bytes until they contain `expected`; fails with what was seen.
    async fn output_until(socket: &mut Socket, expected: &str) {
        let mut seen = String::new();
        while !seen.contains(expected) {
            let message = next(socket).await;
            let Message::Binary(bytes) = &message else {
                panic!("expected {expected:?} after {seen:?}, got {message:?}");
            };
            seen.push_str(&String::from_utf8_lossy(bytes));
        }
    }

    async fn close_code(socket: &mut Socket) -> (CloseCode, String) {
        loop {
            if let Message::Close(Some(close)) = next(socket).await {
                return (close.code, close.reason.to_string());
            }
        }
    }

    #[tokio::test]
    async fn bytes_flow_both_ways_and_the_exit_code_comes_back() {
        let cluster = cluster();
        let mut socket = connect(app(&cluster), "?container=web").await;
        assert_eq!(
            frame(&mut socket).await,
            json!({"type": "ready", "container": "web"})
        );
        output_until(&mut socket, "$ ").await;

        socket
            .send(Message::binary(b"echo hello\r".to_vec()))
            .await
            .unwrap();
        output_until(&mut socket, "echo hello\r\n$ ").await;

        socket
            .send(Message::text(
                json!({"type":"resize","cols":120,"rows":40}).to_string(),
            ))
            .await
            .unwrap();
        let resized = TerminalSize {
            cols: 120,
            rows: 40,
        };
        let deadline = tokio::time::Instant::now() + WAIT;
        while cluster.inspect(|s| s.terminal_sizes.clone()) != Some(vec![resized]) {
            assert!(tokio::time::Instant::now() < deadline, "no resize arrived");
            tokio::task::yield_now().await;
        }

        socket
            .send(Message::binary(b"exit 3\r".to_vec()))
            .await
            .unwrap();
        assert_eq!(frame(&mut socket).await, json!({"type": "exit", "code": 3}));
        assert_eq!(close_code(&mut socket).await.0, CloseCode::Normal);
    }

    #[tokio::test]
    async fn the_default_container_runs_a_shell_by_default() {
        let mut socket = connect(app(&cluster()), "").await;
        assert_eq!(frame(&mut socket).await["container"], "web");
        output_until(&mut socket, "$ ").await;
    }

    #[tokio::test]
    async fn an_image_without_a_shell_says_so() {
        let cluster = cluster();
        cluster.update(|s| {
            s.without_shell.insert("shop/web-1".to_owned());
        });
        let mut socket = connect(app(&cluster), "").await;
        assert_eq!(frame(&mut socket).await["type"], "ready");
        assert_eq!(
            frame(&mut socket).await,
            json!({"type": "exit", "reason": "command-not-found"})
        );
    }

    /// Moves the clock. It runs again before the test reads a socket: a paused clock jumps to the
    /// next timeout while the runtime waits for the network.
    async fn skip(time: Duration) {
        tokio::time::pause();
        tokio::time::advance(time).await;
        tokio::time::resume();
    }

    #[tokio::test]
    async fn an_idle_terminal_is_closed() {
        let router = TestApi::new(&cluster())
            .with_clock(now)
            .with_terminal_idle(Duration::from_mins(15))
            .router();
        let mut socket = connect(router, "").await;
        assert_eq!(frame(&mut socket).await["type"], "ready");
        output_until(&mut socket, "$ ").await;
        for input in ["first", "second"] {
            skip(Duration::from_mins(14)).await;
            socket
                .send(Message::binary(format!("{input}\r").into_bytes()))
                .await
                .unwrap();
            output_until(&mut socket, &format!("{input}\r\n$ ")).await;
        }
        skip(Duration::from_mins(15)).await;
        assert_eq!(close_code(&mut socket).await.0, CloseCode::from(4001));
    }

    /// A router whose session ends when `signed_out` turns `true` or closes.
    fn signed_in(signed_out: tokio::sync::watch::Receiver<bool>) -> Router {
        struct Access {
            cluster: Arc<dyn Cluster>,
            signed_out: tokio::sync::watch::Receiver<bool>,
        }
        impl ClusterAccess for Access {
            fn for_request(&self, _parts: &Parts) -> Result<Arc<dyn Cluster>, Box<Problem>> {
                Ok(Arc::clone(&self.cluster))
            }
            fn signed_out(&self, _parts: &Parts) -> Option<tokio::sync::watch::Receiver<bool>> {
                Some(self.signed_out.clone())
            }
        }
        let access = Arc::new(Access {
            cluster: Arc::new(cluster()),
            signed_out,
        });
        let options = Options {
            clock: now,
            ..Options::default()
        };
        zeabur_api::router_with(access, options)
    }

    #[tokio::test]
    async fn signing_out_closes_an_open_terminal_at_once() {
        let (sign_out, signed_out) = tokio::sync::watch::channel(false);
        let mut socket = connect(signed_in(signed_out), "").await;
        assert_eq!(frame(&mut socket).await["type"], "ready");
        sign_out.send_replace(true);
        assert_eq!(close_code(&mut socket).await.0, CloseCode::from(4002));
    }

    /// A session that ends any other way (a limit, a refused renewal) drops its sender.
    #[tokio::test]
    async fn a_session_that_ends_closes_an_open_terminal() {
        let (session, signed_out) = tokio::sync::watch::channel(false);
        let mut socket = connect(signed_in(signed_out), "").await;
        assert_eq!(frame(&mut socket).await["type"], "ready");
        drop(session);
        assert_eq!(close_code(&mut socket).await.0, CloseCode::from(4002));
    }

    #[tokio::test]
    async fn signing_out_ends_an_open_log_stream() {
        let (sign_out, signed_out) = tokio::sync::watch::channel(false);
        let request = axum::http::Request::get("/api/v1/projects/shop/pods/web-1/logs/follow")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = signed_in(signed_out).oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        sign_out.send_replace(true);
        let rest = axum::body::to_bytes(response.into_body(), 1 << 20);
        let rest = tokio::time::timeout(WAIT, rest).await.unwrap().unwrap();
        assert_eq!(rest, "", "no line comes after the sign-out");
    }

    /// A refusal names the permission.
    #[tokio::test]
    async fn a_refused_exec_names_the_permission_it_needs() {
        let cluster = cluster();
        cluster.update(|s| {
            s.exec_refused.insert("shop/web-1".to_owned());
        });
        let mut socket = connect(app(&cluster), "").await;
        let error = frame(&mut socket).await;
        assert_eq!(error["type"], "error");
        assert_eq!(error["problem"]["status"], 403);
        assert_eq!(error["problem"]["kind"], "forbidden");
        assert_eq!(error["problem"]["kubernetes"]["code"], 403);
        assert_eq!(
            error["problem"]["denied"],
            json!({"verb": "create", "group": "", "resource": "pods/exec",
                   "name": "web-1", "namespace": "shop"})
        );
        assert_eq!(close_code(&mut socket).await.0, CloseCode::Normal);
    }

    /// `get` on `pods/exec` is enough for kube-apiserver before 1.31 to open a WebSocket exec;
    /// Zeabur asks for `create` first, so the terminal never opens on `get` alone.
    #[tokio::test]
    async fn a_terminal_takes_create_on_pods_exec_not_just_get() {
        let cluster = cluster();
        cluster.update(|s| {
            s.refused_rights.insert("create pods/exec".to_owned());
        });
        let mut socket = connect(app(&cluster), "").await;
        let error = frame(&mut socket).await;
        assert_eq!(error["type"], "error");
        assert_eq!(error["problem"]["status"], 403);
        assert_eq!(
            error["problem"]["denied"],
            json!({"verb": "create", "group": "", "resource": "pods/exec",
                   "name": "web-1", "namespace": "shop"})
        );
        assert_eq!(close_code(&mut socket).await.0, CloseCode::Normal);
    }

    #[tokio::test]
    async fn a_terminal_is_reported_when_it_is_ready_and_a_refused_one_is_not() {
        let cluster = cluster();
        let (used, seen) = recorder();
        let app = || {
            TestApi::new(&cluster)
                .with_clock(now)
                .with_used(Arc::clone(&used))
                .router()
        };
        cluster.update(|s| {
            s.refused_rights.insert("create pods/exec".to_owned());
        });
        let mut socket = connect(app(), "").await;
        assert_eq!(frame(&mut socket).await["type"], "error");
        assert_eq!(taken(&seen), []);
        cluster.update(|s| s.refused_rights.clear());
        let mut socket = connect(app(), "?container=web").await;
        assert_eq!(frame(&mut socket).await["type"], "ready");
        assert_eq!(taken(&seen), [Feature::TerminalOpened]);
    }

    #[tokio::test]
    async fn a_missing_pod_or_container_or_one_that_is_not_running_is_a_problem() {
        for (query, status, fix) in [
            ("?container=db", 404, Value::Null),
            (
                "?container=worker",
                409,
                json!("problem.conflict.fix.waitForContainer"),
            ),
        ] {
            let mut socket = connect(app(&cluster()), query).await;
            let error = frame(&mut socket).await;
            assert_eq!(error["problem"]["status"], status, "{query}");
            assert_eq!(error["problem"]["fixKey"]["key"], fix, "{query}");
        }
        let empty = MemoryCluster::new(State::default());
        let mut socket = connect(app(&empty), "").await;
        assert_eq!(frame(&mut socket).await["problem"]["status"], 404);
    }

    #[tokio::test]
    async fn another_origin_cannot_open_a_terminal() {
        for origin in ["https://attacker.example", "null"] {
            let refused = connect_from(app(&cluster()), "", Some(origin)).await;
            let Err(WsError::Http(response)) = refused else {
                panic!("{origin}: the handshake was not refused");
            };
            assert_eq!(response.status(), 403, "{origin}");
        }
    }
}
