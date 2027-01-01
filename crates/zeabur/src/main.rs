//! `zeabur`: the in-cluster server.
//!
//! **Memory.** The server aims to sit under 30 MiB at rest. The requests of a session
//! that run at the same time share one client. All clients share a pool of connections to
//! kube-apiserver that holds no credential.
//!
//! **One replica.** Sessions are held in memory (see `zeabur_auth::session`), so the server runs
//! as one replica; a restart signs everyone out.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

mod components;
mod config;
mod output;
mod pages;
mod server;
mod telemetry;

use std::ffi::OsString;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use zeabur_auth::client::{ClientConfig, OAuthClient};
use zeabur_auth::flow::FlowKey;
use zeabur_auth::passkey::PasskeyEndpoints;
use zeabur_auth::session::{Bind, Clock, Sessions};
use zeabur_kube::{ClusterEndpoint, UserClient, UserToken};

use crate::components::ComponentsArgs;
use crate::config::{Args, Config};
use crate::server::{Auth, Connection};

/// How often sessions that are over are removed.
const SWEEP: Duration = Duration::from_secs(60);
/// How long answers in progress may take to finish once the server is asked to stop; well inside
/// the 30 s a pod gets by default before it is killed.
const DRAIN: Duration = Duration::from_secs(10);

/// How long queued usage events may take to be sent after the server stopped; with [`DRAIN`],
/// still inside the 30 s.
const TELEMETRY_WAIT: Duration = Duration::from_secs(3);

/// Info and above, and nothing from kube-rs (targets `kube_client`, `kube_core` …). kube-rs logs
/// response bodies, such as an admission message that quotes a Secret value or an object it
/// cannot parse, at `WARN`, `DEBUG` and `TRACE`. Zeabur gets the same errors as values.
fn log_filter() -> Targets {
    Targets::new()
        .with_default(LevelFilter::INFO)
        .with_target("kube", LevelFilter::OFF)
}

/// What the command line asks for: `zeabur components …`, else the server.
enum Command {
    Components(ComponentsArgs),
    Serve(Box<Args>),
}

impl Command {
    fn parse() -> Self {
        let mut argv = std::env::args_os();
        let program = argv.next().unwrap_or_default();
        let mut rest = argv.peekable();
        if rest.next_if(|first| first == "components").is_some() {
            let program = OsString::from("zeabur components");
            Self::Components(ComponentsArgs::parse_from(
                std::iter::once(program).chain(rest),
            ))
        } else {
            Self::Serve(Box::new(Args::parse_from(
                std::iter::once(program).chain(rest),
            )))
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let command = Command::parse();
    tracing_subscriber::fmt()
        .with_target(false)
        .finish()
        .with(log_filter())
        .init();
    if let Err(error) = zeabur_core::secret::forbid_core_dumps() {
        tracing::warn!(event = "server.core_dumps", %error, "core dumps stay possible");
    }
    let result = match &command {
        Command::Components(components) => components::run(components).await,
        Command::Serve(args) => match args.check() {
            Ok(config) => serve(args, config).await,
            Err(message) => Err(message),
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            output::error(&message);
            ExitCode::FAILURE
        }
    }
}

fn clock() -> Clock {
    Arc::new(|| zeabur_kube::k8s_openapi::jiff::Timestamp::now().as_second())
}

/// A client for kube-apiserver that acts as the holder of the token; never Zeabur's own.
fn connect(endpoint: ClusterEndpoint) -> Bind<Connection> {
    Arc::new(move |token| {
        let token = UserToken::new(token).map_err(|e| e.to_string())?;
        UserClient::with_token(&endpoint, &token)
            .map(|client| Connection {
                cluster: Arc::new(client),
                token,
            })
            .map_err(|e| e.to_string())
    })
}

async fn serve(args: &Args, config: Config) -> Result<(), String> {
    let endpoint = ClusterEndpoint::in_cluster().map_err(|e| e.to_string())?;
    let issuer_tls = config.issuer_ca.client_config()?;
    let passkeys = Arc::new(PasskeyEndpoints::new(&config.issuer, &issuer_tls));
    let oauth = Arc::new(
        OAuthClient::new(ClientConfig {
            issuer: config.issuer.clone(),
            public_url: config.public_url.clone(),
            client_id: config.client_id.clone(),
            client_secret: config.client_secret,
            issuer_tls,
        })
        .map_err(|e| e.to_string())?,
    );
    // An issuer that is not up yet is not a configuration error: sign-in asks again later.
    match oauth.discover().await {
        Ok(()) => tracing::info!(
            event = "auth.discovery",
            issuer = %config.issuer,
            redirect_uri = oauth.redirect_uri(),
            "issuer found"
        ),
        Err(error) => tracing::warn!(
            event = "auth.discovery",
            issuer = %config.issuer,
            %error,
            "cannot read the issuer's metadata yet"
        ),
    }
    let connect = connect(endpoint);
    let clock = clock();
    let sessions = Arc::new(Sessions::new(
        Arc::clone(&oauth),
        Arc::clone(&connect),
        config.limits,
        Arc::clone(&clock),
    ));
    let auth = Arc::new(Auth {
        session_max_age: args.session_persistent.then_some(config.limits.absolute),
        public: config.public_url,
        oauth,
        sessions: Arc::clone(&sessions),
        connect,
        flow_key: FlowKey::random().map_err(|e| e.to_string())?,
        clock: Arc::clone(&clock),
        telemetry: Arc::new(telemetry::Telemetry::new(
            args.telemetry_enabled,
            &args.installation_id,
            config.plan_key.derive("zeabur telemetry person"),
        )),
    });
    let app = server::app(
        &auth,
        config.plan_key,
        config.settings,
        config.allowed_private_hosts,
        Some(Arc::new(move || {
            let passkeys = Arc::clone(&passkeys);
            Box::pin(async move { passkeys.manage().await })
        })),
    );

    tokio::spawn(async move {
        let mut every = tokio::time::interval(SWEEP);
        loop {
            every.tick().await;
            let left = sessions.sweep();
            tracing::debug!(event = "session.sweep", sessions = left, "swept sessions");
        }
    });

    let (listener, address) = listen(args.listen)?;
    tracing::info!(event = "server.listening", %address, "listening");
    let (stopping, mut stopped) = tokio::sync::watch::channel(false);
    let server = axum::serve(listener, app).with_graceful_shutdown(async move {
        stop_signal().await;
        tracing::info!(event = "server.stopping", "stopping");
        let _sent = stopping.send(true);
    });
    // Answers in progress get `DRAIN` to finish; a log stream would otherwise hold the pod until
    // the kubelet kills it.
    let drained = async move {
        if stopped.wait_for(|stop| *stop).await.is_ok() {
            tokio::time::sleep(DRAIN).await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    let result = tokio::select! {
        result = server.into_future() => {
            result.map_err(|e| format!("cannot serve on {address}: {e}"))
        }
        () = drained => {
            tracing::warn!(event = "server.stopped", "stopped with answers still open");
            Ok(())
        }
    };
    auth.telemetry.close(TELEMETRY_WAIT).await;
    result
}

/// Listens on `address`, and where that is the default `[::]` and the node has no IPv6, on
/// `0.0.0.0` instead; the address listened on.
///
/// A cluster gives pods IPv4 addresses, IPv6 addresses or both [k8s-dual-stack]. A socket on `[::]`
/// serves all three kinds, as on Linux it takes IPv4 connections too unless `net.ipv6.bindv6only`
/// is set [linux-ipv6].
///
/// [k8s-dual-stack]: https://kubernetes.io/docs/concepts/services-networking/dual-stack/
/// [linux-ipv6]: https://man7.org/linux/man-pages/man7/ipv6.7.html
fn listen(
    address: std::net::SocketAddr,
) -> Result<(tokio::net::TcpListener, std::net::SocketAddr), String> {
    let refused = |address, e: &std::io::Error| format!("cannot listen on {address}: {e}");
    match bind(address) {
        Ok(listener) => Ok((listener, address)),
        Err(error) if address.ip() == std::net::Ipv6Addr::UNSPECIFIED => {
            let v4 = std::net::SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, address.port()));
            let listener = bind(v4)
                .map_err(|e| format!("{}; {}", refused(address, &error), refused(v4, &e)))?;
            tracing::warn!(event = "server.ipv4_only", %error, "no IPv6 here; listening on IPv4 only");
            Ok((listener, v4))
        }
        Err(error) => Err(refused(address, &error)),
    }
}

/// The bytes of one connection that wait in the kernel for Zeabur to read them. They count towards
/// the pod's memory limit. Linux lets them grow to tens of megabytes when an upload arrives faster
/// than the object storage takes it, so several uploads at once would end the pod.
const RECEIVE_BUFFER: u32 = 512 * 1024;

/// A listener on `address`, whose connections take over its receive buffer [linux-tcp].
///
/// [linux-tcp]: https://man7.org/linux/man-pages/man7/tcp.7.html
fn bind(address: std::net::SocketAddr) -> std::io::Result<tokio::net::TcpListener> {
    let socket = if address.is_ipv4() {
        tokio::net::TcpSocket::new_v4()?
    } else {
        tokio::net::TcpSocket::new_v6()?
    };
    // As `TcpListener::bind` does, so that a restart can take the port again at once.
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.set_recv_buffer_size(RECEIVE_BUFFER)?;
    socket.bind(address)?;
    socket.listen(1024)
}

/// Resolves on Ctrl-C or on SIGTERM, which the kubelet sends to stop a pod
/// (<https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/#pod-termination>).
async fn stop_signal() {
    let interrupt = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(event = "server.signal", %error, "cannot listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut terminate) => {
                terminate.recv().await;
            }
            Err(error) => {
                tracing::error!(event = "server.signal", %error, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::{listen, log_filter};

    /// kube-rs's own lines stay out at every level; Zeabur's info and warnings stay in, also
    /// those of `zeabur_kube`, whose name contains `kube`.
    #[test]
    fn the_log_filter_drops_kube_rs() {
        let filter = log_filter();
        for (target, level, logged) in [
            ("kube_client::client", Level::ERROR, false),
            ("kube_client::client", Level::WARN, false),
            ("kube_client::client", Level::DEBUG, false),
            ("kube_core::response", Level::TRACE, false),
            ("zeabur_kube", Level::WARN, true),
            ("zeabur::server", Level::INFO, true),
            ("zeabur::server", Level::DEBUG, false),
        ] {
            assert_eq!(
                filter.would_enable(target, &level),
                logged,
                "{target} at {level}"
            );
        }
    }

    /// The default listener takes IPv4 connections too, wherever it ends up listening.
    #[tokio::test]
    async fn the_default_listener_answers_over_ipv4() {
        let (listener, address) = listen("[::]:0".parse().unwrap()).unwrap();
        assert!(address.ip().is_unspecified(), "{address}");
        let port = listener.local_addr().unwrap().port();
        let accepted = tokio::spawn(async move { listener.accept().await.map(|_| ()) });
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        accepted.await.unwrap().unwrap();
    }
}
