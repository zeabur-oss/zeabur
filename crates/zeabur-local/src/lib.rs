#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

pub mod telemetry;

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
/// A kubeconfig file, read with `Kubeconfig::read_from`, for [`start_from`].
pub use kube::config::Kubeconfig;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
/// What the caller decides for the service ([`start`]).
pub use zeabur_api::Settings;
use zeabur_api::access::SingleCluster;
use zeabur_api::local::{Access, guard};
/// How a terminal app opens, for [`start_from`].
pub use zeabur_api::own_terminal::{self, App};
use zeabur_api::own_terminal::{Kubectl, OwnTerminal};
use zeabur_core::crypto::RandomError;
/// Why the local Kubernetes client could not connect.
pub use zeabur_kube::ConnectError;
use zeabur_kube::{Cluster, ClusterError, UserClient};

use crate::telemetry::Local;

/// How long a stop waits for open connections. A log stream never closes by itself.
const STOP_LIMIT: Duration = Duration::from_secs(5);

/// Why the local service did not start, or stopped with an error.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// The kubeconfig or its context is not usable.
    #[error(transparent)]
    Kubeconfig(#[from] ConnectError),
    /// The cluster did not say who the kubeconfig signs in as.
    #[error("{}", .0.clone().into_problem("your identity").detail)]
    Identity(ClusterError),
    /// The service cannot listen on a loopback port.
    #[error("cannot listen on 127.0.0.1: {0}")]
    Listen(#[source] io::Error),
    /// The secrets of the launch link cannot be made.
    #[error(transparent)]
    Random(#[from] RandomError),
    /// The server stopped with an error.
    #[error(transparent)]
    Serve(io::Error),
}

/// A local service that runs on a task of the Tokio runtime that started it.
///
/// If you drop it, the service stops when its open connections close. To wait for the stop,
/// call [`Running::stop`].
#[derive(Debug)]
pub struct Running {
    url: String,
    username: String,
    shutdown: oneshot::Sender<()>,
    task: JoinHandle<io::Result<()>>,
}

impl Running {
    /// The one-time link that opens the interface. Only the first request to it starts a session.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The Kubernetes user name that the cluster gives the kubeconfig.
    #[must_use]
    pub fn username(&self) -> &str {
        &self.username
    }

    /// Stops the service and waits until its open connections close, for at most 5 seconds.
    ///
    /// A connection that is still open then ends with its client, or with the process.
    ///
    /// # Errors
    ///
    /// When the server stopped with an error or its task panicked.
    pub async fn stop(self) -> Result<(), ServiceError> {
        let Self { shutdown, task, .. } = self;
        drop(shutdown);
        match tokio::time::timeout(STOP_LIMIT, task).await {
            Ok(Ok(served)) => served.map_err(ServiceError::Serve),
            Ok(Err(join)) => Err(ServiceError::Serve(io::Error::other(join))),
            Err(_elapsed) => Ok(()),
        }
    }
}

/// Starts the local service for the kubeconfig `context` (default: the current one).
///
/// The page shows a command for a terminal that it cannot open itself.
///
/// Call it inside a Tokio runtime. The service runs on a task of that runtime.
///
/// # Errors
///
/// When the kubeconfig is not usable, the cluster does not answer who the person is, or no
/// loopback port is available.
pub async fn start(
    context: Option<&str>,
    settings: Settings,
    telemetry: &Local,
) -> Result<Running, ServiceError> {
    // The current context by its name: it may be another one when the person runs the command.
    let context = context.map(str::to_owned).or_else(|| {
        let kubeconfig = Kubeconfig::read().ok()?;
        kubeconfig.current_context
    });
    let cluster = UserClient::from_kubeconfig(context.as_deref()).await?;
    let settings = with_build_registry(settings, &cluster).await;
    let terminal = OwnTerminal {
        kubectl: Kubectl {
            kubeconfig: None,
            context,
            server: None,
        },
        app: None,
    };
    start_with(Arc::new(cluster), settings, Some(terminal), telemetry).await
}

/// Starts the local service for the context `context` of `kubeconfig`, which the caller has read
/// from `file` itself rather than from the merged `KUBECONFIG`.
///
/// `app` opens the page's terminals in the person's terminal app.
///
/// Call it inside a Tokio runtime. The service runs on a task of that runtime.
///
/// # Errors
///
/// As [`start`].
pub async fn start_from(
    kubeconfig: Kubeconfig,
    file: PathBuf,
    context: &str,
    settings: Settings,
    app: Arc<dyn App>,
    telemetry: &Local,
) -> Result<Running, ServiceError> {
    let server = server_of(&kubeconfig, context);
    let cluster = UserClient::from_kubeconfig_with(kubeconfig, context).await?;
    let settings = with_build_registry(settings, &cluster).await;
    let terminal = OwnTerminal {
        kubectl: Kubectl {
            kubeconfig: Some(file),
            context: Some(context.to_owned()),
            server,
        },
        app: Some(app),
    };
    start_with(Arc::new(cluster), settings, Some(terminal), telemetry).await
}

/// `settings` with the build registry that Zeabur in the cluster publishes.
async fn with_build_registry(mut settings: Settings, cluster: &UserClient) -> Settings {
    // A cluster without Zeabur has no zeabur-info.
    settings.builds.registry = cluster.zeabur_info().await.unwrap_or_default().registry;
    settings
}

/// The address of the cluster of `context`.
fn server_of(kubeconfig: &Kubeconfig, context: &str) -> Option<String> {
    let named = kubeconfig.contexts.iter().find(|c| c.name == context)?;
    let cluster = &named.context.as_ref()?.cluster;
    let found = kubeconfig.clusters.iter().find(|c| &c.name == cluster)?;
    found.cluster.as_ref()?.server.clone()
}

/// Starts the local service that acts as the person `cluster` signs in as.
///
/// Call it inside a Tokio runtime. The service runs on a task of that runtime.
///
/// # Errors
///
/// When the cluster does not answer who the person is, or no loopback port is available.
pub async fn start_with(
    cluster: Arc<dyn Cluster>,
    settings: Settings,
    terminal: Option<OwnTerminal>,
    telemetry: &Local,
) -> Result<Running, ServiceError> {
    let identity = cluster.whoami().await.map_err(ServiceError::Identity)?;

    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .map_err(ServiceError::Listen)?;
    let port = listener.local_addr().map_err(ServiceError::Listen)?.port();
    let access = Access::new(port)?;
    let url = access.launch_url();
    let app = app(cluster, settings, terminal, telemetry)
        .layer(axum::middleware::from_fn_with_state(access, guard));

    let (shutdown, stopped) = oneshot::channel::<()>();
    let server = axum::serve(listener, app).with_graceful_shutdown(async move {
        // A send and a drop of the sender both stop the server.
        stopped.await.unwrap_or(());
    });
    let task = tokio::spawn(server.into_future());
    Ok(Running {
        url,
        username: identity.username,
        shutdown,
        task,
    })
}

/// The API, acting as the person `cluster` signs in as, and the web interface.
fn app(
    cluster: Arc<dyn Cluster>,
    settings: Settings,
    own_terminal: Option<OwnTerminal>,
    telemetry: &Local,
) -> Router {
    #[cfg(feature = "ui")]
    let origin = settings.github.web_origin();
    let router = zeabur_api::router_with(
        Arc::new(SingleCluster(cluster)),
        zeabur_api::Options {
            settings,
            used: telemetry.used(),
            gateway_route: zeabur_api::cluster::s3::Route::PortForward,
            own_terminal,
            ..zeabur_api::Options::default()
        },
    );
    #[cfg(feature = "ui")]
    let router = router.fallback_service(zeabur_ui::router_with_form_page(
        zeabur_ui::assets(),
        zeabur_api::cluster::github_app::CONTINUE_PATH,
        origin.as_deref(),
    ));
    router
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpStream;
    use zeabur_kube::Identity;
    use zeabur_kube::memory::{MemoryCluster, State};

    use super::*;

    struct NoTerminal;

    impl App for NoTerminal {
        fn kubectl(&self, _args: Vec<String>) -> own_terminal::Output<'_> {
            Box::pin(std::future::ready(Err(own_terminal::AppError::NoKubectl)))
        }

        fn open(
            &self,
            _args: Vec<String>,
            _beside: Option<Vec<String>>,
        ) -> own_terminal::Output<'_, Option<String>> {
            Box::pin(std::future::ready(Err(own_terminal::AppError::NoKubectl)))
        }
    }

    /// Sends `GET path` to `authority` on a new connection and returns the status and the
    /// whole answer.
    async fn get(authority: &str, path: &str, cookie: Option<&str>) -> (u16, String) {
        let mut stream = TcpStream::connect(authority).await.unwrap();
        let cookie = cookie.map_or_default(|c| format!("Cookie: {c}\r\n"));
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {authority}\r\n{cookie}Connection: close\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
        (status, answer)
    }

    fn session_cookie(answer: &str) -> &str {
        let line = answer
            .lines()
            .find(|line| line.to_ascii_lowercase().starts_with("set-cookie:"))
            .unwrap();
        line.split_once(':')
            .unwrap()
            .1
            .split(';')
            .next()
            .unwrap()
            .trim()
    }

    #[tokio::test]
    async fn the_launch_link_opens_the_service_and_stop_closes_the_port() {
        let cluster = MemoryCluster::new(State {
            identity: Identity {
                username: "zeabur:alice".to_owned(),
                groups: Vec::new(),
                ..Identity::default()
            },
            ..State::default()
        });
        let running = start_with(
            Arc::new(cluster),
            Settings::default(),
            None,
            &Local::default(),
        )
        .await
        .unwrap();
        assert_eq!(running.username(), "zeabur:alice");
        let (authority, launch) = running
            .url()
            .strip_prefix("http://")
            .and_then(|rest| rest.split_once('/'))
            .unwrap();
        let authority = authority.to_owned();
        let launch = format!("/{launch}");
        assert!(authority.starts_with("127.0.0.1:"), "{authority}");

        let (status, _) = get(&authority, "/api/v1/whoami", None).await;
        assert_eq!(status, 401);

        let (status, answer) = get(&authority, &launch, None).await;
        assert_eq!(status, 200);
        let cookie = session_cookie(&answer).to_owned();
        let (status, answer) = get(&authority, "/api/v1/whoami", Some(&cookie)).await;
        assert_eq!(status, 200);
        assert!(answer.contains("zeabur:alice"), "{answer}");

        running.stop().await.unwrap();
        assert!(TcpStream::connect(&authority).await.is_err());
    }

    #[tokio::test]
    async fn stop_ends_while_a_request_is_open() {
        let cluster = MemoryCluster::new(State::default());
        let running = start_with(
            Arc::new(cluster),
            Settings::default(),
            None,
            &Local::default(),
        )
        .await
        .unwrap();
        let (authority, launch) = running
            .url()
            .strip_prefix("http://")
            .and_then(|rest| rest.split_once('/'))
            .unwrap();
        let (_, answer) = get(authority, &format!("/{launch}"), None).await;
        let cookie = session_cookie(&answer);
        // The server asks for the body once the handler reads it, and the body never comes.
        let request = format!(
            "POST /api/v1/cluster/store-fences/zeabur-log-store/apply HTTP/1.1\r\n\
             Host: {authority}\r\nOrigin: http://{authority}\r\nCookie: {cookie}\r\n\
             Zeabur-Request: 1\r\n\
             Content-Type: application/json\r\nContent-Length: 2\r\n\
             Expect: 100-continue\r\n\r\n"
        );
        let mut open = TcpStream::connect(authority).await.unwrap();
        open.write_all(request.as_bytes()).await.unwrap();
        let mut answer = [0; 12];
        open.read_exact(&mut answer).await.unwrap();
        assert_eq!(String::from_utf8_lossy(&answer), "HTTP/1.1 100");

        tokio::time::pause();
        tokio::time::timeout(Duration::from_secs(60), running.stop())
            .await
            .expect("the service still waits for the open request")
            .unwrap();
    }

    #[tokio::test]
    async fn a_context_missing_from_the_file_is_a_kubeconfig_error() {
        let kubeconfig = Kubeconfig::from_yaml(
            "apiVersion: v1\nkind: Config\ncontexts:\n- name: lab\n  context:\n    cluster: one\n\
             clusters:\n- name: one\n  cluster:\n    server: https://192.0.2.1:6443\n",
        )
        .unwrap();
        assert_eq!(
            server_of(&kubeconfig, "lab").as_deref(),
            Some("https://192.0.2.1:6443")
        );
        assert_eq!(server_of(&kubeconfig, "prod"), None);
        let error = start_from(
            kubeconfig,
            PathBuf::from("config"),
            "prod",
            Settings::default(),
            Arc::new(NoTerminal),
            &Local::default(),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, ServiceError::Kubeconfig(_)), "{error}");
    }
}
