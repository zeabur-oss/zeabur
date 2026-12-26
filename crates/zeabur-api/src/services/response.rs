//! What a service's public address answers now: one request from where Zeabur runs, with its
//! status and time.
//!
//! The server chooses the address from the service's routes, so the browser names only the service.
//! The site writes its headers and its body, so neither is in the answer or in a log.

use std::pin::Pin;

use axum::extract::State;
use axum::http::{self, Uri};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_http::{Answered, Unanswered};
use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_kube::{Cluster, ResourceRef};
use zeabur_model::adapters::gateway::intersects;
use zeabur_model::gateway::Gateway;
use zeabur_model::http_route::{
    ConditionStatus, HttpRoute, HttpRouteExt as _, ParentKey, accepted, forwards, is_local_service,
};
use zeabur_model::{Route, RouteRule, Service, WorkloadKind, id};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::{ProjectRead, not_found};
use crate::views::ProjectDocument;

/// Asks sites.
pub trait Sites: Send + Sync {
    /// Sends one `GET` to `uri`, which the cluster serves on the addresses and names `served`.
    fn ask(
        &self,
        uri: Uri,
        served: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = Result<Answered, Unanswered>> + Send + '_>>;
}

impl Sites for zeabur_http::Sites {
    fn ask(
        &self,
        uri: Uri,
        served: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = Result<Answered, Unanswered>> + Send + '_>> {
        Box::pin(self.ask(uri, served))
    }
}

/// What a service's public address answered.
///
/// It is the answer of `url`. A proxy in front of the cluster, or a route that Zeabur does not see,
/// may answer in place of the service.
///
/// Without `status` and `failed`, nothing was measured: Zeabur does not connect to its address, the
/// proxy that Zeabur uses did not, or Zeabur does not know whether it is served over HTTPS.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SiteResponse {
    /// `projects/<project>/services/<kind>/<name>/response`.
    pub id: String,
    /// The URL that was asked.
    pub url: String,
    /// The HTTP status. A redirect is not followed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// The seconds until the answer began, connection included. Present with `status`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// Why there was no answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<SiteFailure>,
}

/// Why a site did not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SiteFailure {
    /// No answer within 5 seconds.
    Timeout,
    /// The connection was refused.
    Refused,
    /// The certificate is not trusted, or is not for this host.
    Certificate,
    /// Another failure, such as a name that does not resolve.
    Other,
}

/// Asks a service's public address once and gives its status and time. The address is the first
/// host of the service's routes that is not a wildcard and not a redirect, at `/` when the service
/// serves it, else at the first path that the service serves there. `404` when there is none.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/response",
    tag = "services", operation_id = "getServiceResponse",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset, daemonset, job or cronjob; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = SiteResponse), Problems<403>, Problems<404>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<SiteResponse>, ApiError> {
    let Some(kind) = WorkloadKind::parse(&kind) else {
        return Err(not_found(&project, &kind, &name));
    };
    let read = state
        .project_reads
        .get(&cluster, &project, state.clock)
        .await?;
    let services = &read.document.project.services;
    let service = services
        .iter()
        .find(|s| s.workload.kind == kind && s.workload.name == name)
        .ok_or_else(|| not_found(&project, kind.as_str(), &name))?;
    let address = Address::of(&read, service).ok_or_else(|| no_address(&read.document, &name))?;
    let entrance = Entrance::of(cluster.as_ref(), &read, &address).await;
    let sites = state.sites.as_ref().ok_or_else(|| {
        Problem::new(
            Kind::Internal,
            "Zeabur could not set up TLS when it started, so it cannot reach the site.",
        )
    })?;
    let uri = address
        .uri(entrance.https.unwrap_or(true))
        .map_err(|e| Problem::new(Kind::Internal, e.to_string()))?;
    let url = uri.to_string();
    let (status, seconds, failed) = match sites.ask(uri, entrance.served).await {
        Ok(answered) => (
            Some(answered.status),
            Some(answered.after.as_secs_f64()),
            None,
        ),
        Err(why) => (None, None, failure(why, entrance.https.is_some())),
    };
    Ok(Json(SiteResponse {
        id: format!("{}/response", id::service(&project, kind, &name)),
        url,
        status,
        seconds,
        failed,
    }))
}

/// The objects that a service's public addresses are read from.
const ADDRESSES: [&str; 3] = [
    "services",
    "ingresses.networking.k8s.io",
    "httproutes.gateway.networking.k8s.io",
];

/// Why there is no address to ask: the read that failed, else that service `name` has none.
fn no_address(document: &ProjectDocument, name: &str) -> Problem {
    ADDRESSES
        .iter()
        .find_map(|resource| document.unread(resource))
        .map_or_else(
            || {
                Problem::new(
                    Kind::NotFound,
                    format!("{name} has no public address that Zeabur can ask."),
                )
            },
            |status| {
                Problem::from_kubernetes(status.clone(), &format!("the public addresses of {name}"))
            },
        )
}

/// The failure that `why` is; `None` when it says nothing about the site. `scheme_known` is
/// whether the site is known to be served on the port that was asked.
const fn failure(why: Unanswered, scheme_known: bool) -> Option<SiteFailure> {
    match why {
        Unanswered::NotAllowed | Unanswered::Proxy => None,
        Unanswered::Certificate => Some(SiteFailure::Certificate),
        Unanswered::Timeout | Unanswered::Refused | Unanswered::Other if !scheme_known => None,
        Unanswered::Timeout => Some(SiteFailure::Timeout),
        Unanswered::Refused => Some(SiteFailure::Refused),
        Unanswered::Other => Some(SiteFailure::Other),
    }
}

/// A host and path of a route that reach a service.
struct Address<'a> {
    route: &'a Route,
    host: &'a str,
    path: &'a str,
}

impl<'a> Address<'a> {
    fn of(read: &'a ProjectRead, service: &Service) -> Option<Self> {
        let project = &read.document.project;
        let routes = || {
            project
                .routes
                .iter()
                .filter(|r| service.route_names.contains(&r.name))
        };
        routes()
            .flat_map(|route| route.rules.iter().map(move |rule| (route, rule)))
            .filter(|(_, rule)| service.endpoint_names.contains(&rule.service))
            .find_map(|(route, rule)| {
                let host = rule.host.as_deref()?;
                if host.starts_with('*') || redirects(route, host) {
                    return None;
                }
                ["/", path_of(rule)]
                    .into_iter()
                    .filter(|_| names_path(route, rule))
                    .map(|path| Self { route, host, path })
                    .find(|found| found.reaches_only(read, service) && found.uri(true).is_ok())
            })
    }

    /// Whether every request for the address reaches `service`, as far as the project's routes
    /// tell. Which of several rules for a path takes a request depends on what else they ask for
    /// and on what serves them, so a path that anything else has too, or a pattern of it may match,
    /// is none.
    fn reaches_only(&self, read: &ProjectRead, service: &Service) -> bool {
        let is_path = |path: &str| path.trim_end_matches('/') == self.path.trim_end_matches('/');
        let mut takers: Vec<Taker<'_>> = Vec::new();
        for ingress in &read.snapshot.ingresses {
            takers.extend(Taker::of_ingress(ingress, self.host, service));
        }
        for route in &read.http_routes {
            takers.extend(Taker::of_http_route(route, self.host, service));
        }
        takers.retain(|taker| taker.path.is_none_or(is_path));
        takers.iter().any(|taker| taker.path.is_some())
            && takers.iter().all(|taker| {
                taker.is_service && (taker.path.is_none() || taker.takes_every_request)
            })
    }

    fn uri(&self, https: bool) -> Result<Uri, http::Error> {
        Uri::builder()
            .scheme(if https { "https" } else { "http" })
            .authority(self.host)
            .path_and_query(self.path)
            .build()
    }
}

/// Whether Traefik redirects every request for `host` elsewhere. An `HTTPRoute` redirects by rule,
/// and such a rule reaches no service.
fn redirects(route: &Route, host: &str) -> bool {
    route.origin.kind == "Ingress"
        && route
            .redirects
            .iter()
            .any(|r| r.host.as_deref() == Some(host))
}

/// What takes requests for a host: a path of an Ingress, or a match of an `HTTPRoute`. It is read
/// from the object, because a [`Route`] leaves out what isn't a service of the project.
struct Taker<'a> {
    /// `None` for a pattern.
    path: Option<&'a str>,
    /// Whether it asks for nothing but the path.
    takes_every_request: bool,
    /// Whether it sends requests to the service and to nothing else.
    is_service: bool,
}

impl<'a> Taker<'a> {
    fn of_ingress(
        ingress: &'a Ingress,
        host: &str,
        service: &Service,
    ) -> impl Iterator<Item = Self> {
        let rules = ingress.spec.iter().flat_map(|spec| spec.rules.iter());
        rules
            .flatten()
            .filter(move |rule| rule.host.as_deref() == Some(host))
            .flat_map(|rule| rule.http.iter().flat_map(|http| &http.paths))
            .map(|path| Self {
                path: Some(
                    path.path
                        .as_deref()
                        .filter(|p| !p.is_empty())
                        .unwrap_or("/"),
                ),
                takes_every_request: true,
                is_service: path
                    .backend
                    .service
                    .as_ref()
                    .is_some_and(|backend| service.endpoint_names.contains(&backend.name)),
            })
    }

    fn of_http_route(route: &'a HttpRoute, host: &str, service: &Service) -> Vec<Self> {
        let mut takers = Vec::new();
        if !route.spec.hostnames.iter().flatten().any(|h| h == host) {
            return takers;
        }
        for rule in route.spec.rules.iter().flatten() {
            let mut backends = rule.backend_refs.iter().flatten().filter(|b| forwards(b));
            let is_service = backends.clone().next().is_some()
                && backends.all(|b| {
                    let name = b.name.as_ref();
                    is_local_service(b, route.metadata.namespace.as_deref())
                        && name.is_some_and(|name| service.endpoint_names.contains(name))
                });
            let matches = rule.matches.as_deref().unwrap_or_default();
            if matches.is_empty() {
                takers.push(Self {
                    path: Some("/"),
                    takes_every_request: true,
                    is_service,
                });
            }
            takers.extend(matches.iter().map(|m| Self {
                path: m.path(),
                takes_every_request: m.takes_every_request(),
                is_service,
            }));
        }
        takers
    }
}

fn path_of(rule: &RouteRule) -> &str {
    rule.path
        .as_deref()
        .filter(|path| !path.is_empty())
        .unwrap_or("/")
}

/// Whether the rule's path is one that a request can have. An `HTTPRoute`'s other types are
/// patterns, such as a regular expression.
fn names_path(route: &Route, rule: &RouteRule) -> bool {
    route.origin.kind == "Ingress" || rule.path_type.as_deref() != Some("ImplementationSpecific")
}

/// How the cluster serves a route's host.
struct Entrance {
    /// The addresses and names of the load balancer or Gateway.
    served: Vec<String>,
    /// Whether it is over HTTPS; `None` when the person may not read the Gateway.
    https: Option<bool>,
}

impl Entrance {
    async fn of(cluster: &dyn Cluster, read: &ProjectRead, address: &Address<'_>) -> Self {
        let name = Some(&address.route.name);
        if address.route.origin.kind == "Ingress" {
            let mut ingresses = read.snapshot.ingresses.iter();
            return Self {
                served: ingresses
                    .find(|i| i.metadata.name.as_ref() == name)
                    .map_or_default(load_balancer),
                https: Some(
                    address
                        .route
                        .tls_hosts
                        .iter()
                        .any(|h| covers(h, address.host)),
                ),
            };
        }
        let mut routes = read.http_routes.iter();
        match routes.find(|r| r.metadata.name.as_ref() == name) {
            Some(route) => Self::of_gateways(cluster, route, address.host).await,
            None => Self {
                served: Vec::new(),
                https: None,
            },
        }
    }

    /// From the Gateways that accept `route`, read as the person.
    async fn of_gateways(cluster: &dyn Cluster, route: &HttpRoute, host: &str) -> Self {
        let resource = ResourceRef::new("gateway.networking.k8s.io", "v1", "gateways", "Gateway");
        let own = route.metadata.namespace.as_deref().unwrap_or_default();
        let parents = route
            .gateway_parent_statuses()
            .filter(|s| accepted(route, s).is_some_and(|c| c.status == ConditionStatus::True))
            .filter_map(|s| s.parent_ref.as_ref())
            .map(ParentKey::from);
        let mut entrance = Self {
            served: Vec::new(),
            https: None,
        };
        for parent in parents {
            let Some((namespace, name)) = parent.gateway(own) else {
                continue;
            };
            let read = cluster.get_object(&resource, Some(namespace), name).await;
            let Some(gateway) = read.ok().flatten().as_ref().and_then(typed) else {
                continue;
            };
            let https = gateway.spec.listeners.iter().any(|listener| {
                listener.protocol == "HTTPS"
                    && parent.section_name.is_none_or(|s| s == listener.name)
                    && listener
                        .hostname
                        .as_deref()
                        .is_none_or(|h| intersects(h, host))
            });
            entrance.https = Some(https || entrance.https == Some(true));
            entrance
                .served
                .extend(gateway.served_on().map(str::to_owned));
        }
        entrance
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers objects of any kind"
)]
fn typed(object: &zeabur_kube::DynamicObject) -> Option<Gateway> {
    serde_json::from_value(serde_json::to_value(object).ok()?).ok()
}

fn load_balancer(ingress: &Ingress) -> Vec<String> {
    ingress
        .status
        .iter()
        .filter_map(|status| status.load_balancer.as_ref()?.ingress.as_ref())
        .flatten()
        .flat_map(|entry| entry.ip.iter().chain(&entry.hostname).cloned())
        .collect()
}

/// Whether `pattern`, a host of an Ingress's `tls`, is `host` or a wildcard that covers it. The
/// wildcard stands for one label.
fn covers(pattern: &str, host: &str) -> bool {
    pattern == host
        || pattern
            .strip_prefix("*.")
            .zip(host.split_once('.'))
            .is_some_and(|(suffix, (_, rest))| suffix == rest)
}
