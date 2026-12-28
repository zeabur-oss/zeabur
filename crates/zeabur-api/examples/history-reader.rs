//! Run one request in a test pod with the server's projected token and the member's token on stdin.

use std::error::Error;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt as _;
use tower::ServiceExt as _;
use zeabur_api::access::SingleCluster;
use zeabur_api::history::StoreHttp;
use zeabur_api::settings::parse_service_port;
use zeabur_api::{Options, Settings};
use zeabur_kube::{ClusterEndpoint, UserClient, UserToken};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args().nth(1).ok_or("missing API path")?;
    let mut member = String::new();
    std::io::stdin().read_line(&mut member)?;
    let endpoint = ClusterEndpoint::in_cluster()?;
    let user = UserClient::with_token(&endpoint, &UserToken::new(member.trim().into())?)?;
    let mut settings = Settings {
        namespace: Some("zeabur".to_owned()),
        ..Settings::default()
    };
    if let Ok(service) = std::env::var("ZEABUR_METRICS_SERVICE") {
        settings.metrics_store = parse_service_port(&service)?;
    }
    if let Ok(service) = std::env::var("ZEABUR_LOGS_SERVICE") {
        settings.logs_store = parse_service_port(&service)?;
    }
    let ca = std::fs::read("/var/run/secrets/kubernetes.io/serviceaccount/ca.crt")?;
    let reach = zeabur_http::Reach::Public(settings.allowed_private_hosts(&[])?);
    let api = zeabur_api::router_with(
        Arc::new(SingleCluster(Arc::new(user))),
        Options {
            settings,
            service_account: Some(Arc::new(UserClient::with_token_file(
                &endpoint,
                Path::new("/var/run/secrets/kubernetes.io/serviceaccount/token"),
            )?)),
            store_http: Some(StoreHttp::new(reach.clone(), &zeabur_http::tls(Some(&ca)))),
            reach,
            catalog: Some(Arc::new(zeabur_api::cluster::catalog::Fixture::default())),
            ..Options::default()
        },
    );
    let response = api.oneshot(Request::get(path).body(Body::empty())?).await?;
    let status = response.status().as_u16();
    let body = response.into_body().collect().await?.to_bytes();
    let mut out = std::io::stdout().lock();
    out.write_all(&body)?;
    writeln!(out, "\n{status}")?;
    Ok(())
}
