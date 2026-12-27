//! A store's Service read at its address (`name.namespace.svc:port`) from inside the cluster.
//!
//! Not through kube-apiserver's service proxy, so the store's own NetworkPolicy can admit Zeabur's
//! pod by its labels. Who may read is still the person's `get` on the Service's
//! `services/proxy`, which `settings::store_text` reviews before each read.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use axum::body::Bytes;
use axum::http::{Request, header};
use http_body_util::{BodyExt as _, Empty, Limited};
use hyper_util::client::legacy::Client;
use zeabur_http::{Connector, IDLE, Proxies, Reach, Tls, connector_with, describe, pooled};
use zeabur_kube::ServicePort;

/// How long the store may take to answer, as kube-apiserver's proxy allows a read.
const DEADLINE: Duration = Duration::from_secs(30);
/// The most bytes of an answer read, as Zeabur Proxy allows.
const MAX_BODY: usize = 16 << 20;

/// A name that every cluster's DNS has. When it does not resolve either, the DNS is down.
const ALWAYS_THERE: &str = "kubernetes.default.svc";

/// What a read at the Service's address gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// The status and the body.
    Answer(u16, Vec<u8>),
    /// The Service's name does not resolve: there is no such Service.
    NoService(String),
    /// No answer, and why.
    Failed(String),
}

/// Reads a Service at its address.
pub trait ServiceHttp: Send + Sync {
    /// `GET path_and_query` of `service` on its numbered `port`, with no credential.
    fn get<'a>(
        &'a self,
        service: &'a ServicePort,
        port: u16,
        path_and_query: &'a str,
    ) -> Pin<Box<dyn Future<Output = Read> + Send + 'a>>;
}

/// [`ServiceHttp`] over the pooled client of `zeabur_http`, with no proxy in between.
#[derive(Clone)]
pub struct Direct {
    client: Result<Client<Connector, Empty<Bytes>>, String>,
}

impl std::fmt::Debug for Direct {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Direct").finish_non_exhaustive()
    }
}

impl Direct {
    /// A client that connects where `reach` allows.
    #[must_use]
    pub fn new(reach: Reach, tls: &Tls) -> Self {
        let client = tls
            .as_ref()
            .map(|tls| pooled(connector_with(reach, tls, Proxies::none()), IDLE))
            .map_err(Clone::clone);
        Self { client }
    }

    async fn read(&self, service: &ServicePort, port: u16, path_and_query: &str) -> Read {
        let client = match &self.client {
            Ok(client) => client,
            Err(error) => return Read::Failed(error.clone()),
        };
        let host = format!("{}.{}.svc", service.name, service.namespace);
        if let Err(error) = tokio::net::lookup_host((host.as_str(), port)).await {
            let message = format!("{host}: {error}");
            return match tokio::net::lookup_host((ALWAYS_THERE, port)).await {
                Ok(_) => Read::NoService(message),
                Err(_) => Read::Failed(message),
            };
        }
        let request = match Request::get(format!("http://{host}:{port}{path_and_query}"))
            .header(header::ACCEPT, "application/json")
            .body(Empty::new())
        {
            Ok(request) => request,
            Err(error) => return Read::Failed(error.to_string()),
        };
        let exchange = async {
            let response = client.request(request).await.map_err(|e| describe(&e))?;
            let status = response.status().as_u16();
            let body = Limited::new(response.into_body(), MAX_BODY)
                .collect()
                .await
                .map_err(|e| e.to_string())?
                .to_bytes();
            Ok::<_, String>(Read::Answer(status, body.to_vec()))
        };
        match tokio::time::timeout(DEADLINE, exchange).await {
            Ok(Ok(read)) => read,
            Ok(Err(error)) => Read::Failed(error),
            Err(_elapsed) => Read::Failed(format!("{host} did not answer in time")),
        }
    }
}

impl ServiceHttp for Direct {
    fn get<'a>(
        &'a self,
        service: &'a ServicePort,
        port: u16,
        path_and_query: &'a str,
    ) -> Pin<Box<dyn Future<Output = Read> + Send + 'a>> {
        Box::pin(self.read(service, port, path_and_query))
    }
}
