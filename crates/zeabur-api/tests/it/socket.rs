//! A WebSocket to the API, for the tests of terminals and uploads.
#![cfg(test)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::request::Parts;
use futures_util::StreamExt as _;
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use zeabur_api::Options;
use zeabur_api::access::ClusterAccess;
use zeabur_core::problem::Problem;
use zeabur_kube::Cluster;

pub(crate) type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How long any one expected message may take.
pub(crate) const WAIT: Duration = Duration::from_secs(5);

async fn serve(router: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

pub(crate) async fn connect_from(
    router: Router,
    path: &str,
    origin: Option<&str>,
) -> Result<Socket, WsError> {
    let address = serve(router).await;
    let mut request = format!("ws://{address}{path}")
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

pub(crate) async fn connect(router: Router, path: &str) -> Socket {
    connect_from(router, path, None).await.unwrap()
}

pub(crate) async fn next(socket: &mut Socket) -> Message {
    tokio::time::timeout(WAIT, socket.next())
        .await
        .expect("no message in time")
        .expect("the socket ended")
        .unwrap()
}

pub(crate) async fn frame(socket: &mut Socket) -> Value {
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

pub(crate) async fn close_code(socket: &mut Socket) -> (CloseCode, String) {
    loop {
        if let Message::Close(Some(close)) = next(socket).await {
            return (close.code, close.reason.to_string());
        }
    }
}

/// Moves the clock. It runs again before the test reads a socket: a paused clock jumps to the
/// next timeout while the runtime waits for the network.
pub(crate) async fn skip(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

/// A router on `cluster` whose session ends when `signed_out` turns `true` or closes. Work that
/// outlasts the token goes on with `renewed`.
pub(crate) fn signed_in(
    cluster: impl Cluster + 'static,
    renewed: impl Fn() -> Arc<dyn Cluster> + Send + Sync + 'static,
    signed_out: tokio::sync::watch::Receiver<bool>,
    options: Options,
) -> Router {
    struct Access {
        cluster: Arc<dyn Cluster>,
        renewed: Box<dyn Fn() -> Arc<dyn Cluster> + Send + Sync>,
        signed_out: tokio::sync::watch::Receiver<bool>,
    }
    impl ClusterAccess for Access {
        fn for_request(&self, _parts: &Parts) -> Result<Arc<dyn Cluster>, Box<Problem>> {
            Ok(Arc::clone(&self.cluster))
        }
        fn renewed<'a>(&'a self, _parts: &'a Parts) -> zeabur_api::access::Renewed<'a> {
            Box::pin(std::future::ready(Ok((self.renewed)())))
        }
        fn signed_out(&self, _parts: &Parts) -> Option<tokio::sync::watch::Receiver<bool>> {
            Some(self.signed_out.clone())
        }
    }
    let access = Arc::new(Access {
        cluster: Arc::new(cluster),
        renewed: Box::new(renewed),
        signed_out,
    });
    zeabur_api::router_with(access, options)
}
