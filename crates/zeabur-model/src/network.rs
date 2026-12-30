//! How a workload is reached.

use k8s_openapi::api::networking::v1::IngressTLS;
use serde::{Deserialize, Serialize};

use crate::provenance::Provenance;
use crate::source::ObjectReference;
use crate::status::Status;

/// The application protocol a Service port speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum PortProtocol {
    /// HTTP.
    #[serde(rename = "HTTP")]
    Http,
    /// HTTP over TLS.
    #[serde(rename = "HTTPS")]
    Https,
    /// gRPC.
    #[serde(rename = "gRPC")]
    Grpc,
    /// Plain TCP (also SCTP, which clients treat the same way).
    #[serde(rename = "TCP")]
    Tcp,
    /// UDP.
    #[serde(rename = "UDP")]
    Udp,
}

/// The transport protocol of a port. A Service can have the same port number once for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "UPPERCASE")]
pub enum TransportProtocol {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
    /// SCTP.
    Sctp,
}

impl TransportProtocol {
    /// The `protocol` of a Kubernetes port, which defaults to `TCP` and can only be one of these.
    #[must_use]
    pub fn of(protocol: Option<&str>) -> Self {
        match protocol {
            Some("UDP") => Self::Udp,
            Some("SCTP") => Self::Sctp,
            _ => Self::Tcp,
        }
    }

    /// Port `port` of this protocol in a sentence: `53`, or `53/UDP` when it is not TCP.
    #[must_use]
    pub fn label(self, port: i32) -> String {
        match self {
            Self::Tcp => port.to_string(),
            Self::Udp => format!("{port}/UDP"),
            Self::Sctp => format!("{port}/SCTP"),
        }
    }
}

/// One port of a Kubernetes Service.
#[expect(
    clippy::struct_field_names,
    reason = "the field names are the Kubernetes ones"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Port {
    /// The port's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The Service port.
    pub port: i32,
    /// The target port, a number or a container port name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_port: Option<String>,
    /// The node port, for `NodePort` and `LoadBalancer` Services.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_port: Option<i32>,
    /// The application protocol, declared or inferred.
    pub protocol: PortProtocol,
    /// The transport protocol: the Service port's own `protocol`.
    pub transport: TransportProtocol,
    /// Where clients connect to this port: in the project, in the cluster, on the nodes and from
    /// the load balancer, as far as the Service type gives each.
    #[serde(default)]
    pub addresses: Vec<PortAddress>,
    /// The port in its Service.
    pub origin: ObjectReference,
}

/// Where clients connect to a Service port: a host and a port, an IPv6 host in brackets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PortAddress {
    /// Who can connect to it.
    pub kind: PortAddressKind,
    /// The host and the port, such as `api:8080` or `203.0.113.7:30080`.
    pub address: String,
}

/// Who can connect to a Service port's address.
///
/// A Service type adds kinds to the ones before it: every Service has `project` and `cluster`, a
/// `NodePort` Service adds `node`, and a `LoadBalancer` Service adds `loadBalancer`
/// [k8s-service-type].
///
/// [k8s-service-type]: https://kubernetes.io/docs/concepts/services-networking/service/#publishing-services-service-types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum PortAddressKind {
    /// The Service name, for pods in the same namespace.
    Project,
    /// The Service's DNS name, for pods in any namespace.
    Cluster,
    /// A node's address and the node port. The node's firewall decides who reaches it.
    Node,
    /// An address from the load balancer and the Service port.
    LoadBalancer,
}

/// A Kubernetes Service selecting workloads' pods: how they are reached inside the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    /// The Service's name.
    pub name: String,
    /// The Service type, such as `ClusterIP`.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    /// The cluster IP.
    #[serde(default, rename = "clusterIP", skip_serializing_if = "Option::is_none")]
    pub cluster_ip: Option<String>,
    /// The ports.
    pub ports: Vec<Port>,
    /// For a `LoadBalancer` Service with the name Zeabur gives a public port
    /// (`kernel::names::public_service_name`), the label `zeabur.com/service` and one port: the
    /// Service port it opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<OpenedPort>,
    /// The tool that manages the Service, if any.
    pub provenance: Provenance,
    /// The Service object.
    pub origin: ObjectReference,
}

/// The Service port that a public port opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct OpenedPort {
    /// The Service.
    pub service: String,
    /// Its port.
    pub port: i32,
    /// The protocol of that port.
    pub protocol: TransportProtocol,
}

/// An Ingress or a Gateway API `HTTPRoute` routing to workloads' Services: how they are reached
/// from outside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Route {
    /// The Ingress's or `HTTPRoute`'s name.
    pub name: String,
    /// The hosts its rules match.
    pub hostnames: Vec<String>,
    /// The Services it routes to, sorted, without duplicates.
    pub backends: Vec<String>,
    /// Its class: `spec.ingressClassName`, else the older `kubernetes.io/ingress.class`
    /// annotation [k8s-ingress-class].
    ///
    /// [k8s-ingress-class]: https://kubernetes.io/docs/concepts/services-networking/ingress/#deprecated-annotation
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// Which requests reach which Service port: the default backend first, then each rule's
    /// paths in order. Every rule of the Ingress is listed, also those for other workloads'
    /// Services, so a client filters by `service`.
    pub rules: Vec<RouteRule>,
    /// The hosts its `spec.tls` serves over HTTPS, sorted, without duplicates: those it lists, and
    /// those of the rules that a wildcard in it covers. It says HTTPS is configured, not that the
    /// certificate is valid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tls_hosts: Vec<String>,
    /// The hosts that Traefik redirects to another host, with the middleware Zeabur makes,
    /// sorted by host.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirects: Vec<RouteMiddleware>,
    /// The middleware Zeabur makes for Traefik to ask for a user name and password; its Secret
    /// of users has the same name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basic_auth: Option<RouteMiddleware>,
    /// The Traefik `ipAllowList` middleware Zeabur makes to limit the client addresses that reach
    /// the Ingress's hosts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip_allow: Option<RouteMiddleware>,
    /// The Traefik `errors` middleware Zeabur makes to show the project's error pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_pages: Option<RouteMiddleware>,
    /// The hosts that show the maintenance page instead of their workload, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maintenance: Vec<String>,
    /// The cert-manager issuer the Ingress names in `cert-manager.io/cluster-issuer` or
    /// `cert-manager.io/issuer`: cert-manager issues a certificate for each of its `spec.tls`
    /// entries [cm-ingress].
    ///
    /// [cm-ingress]: https://cert-manager.io/docs/usage/ingress/
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    /// The Secret that holds each HTTPS host's certificate, from `spec.tls`, sorted by host.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tls: Vec<RouteTls>,
    /// The fields of the object that are set and do not read. The route is shown without them, so
    /// what it says about hostnames and backends may be incomplete, and a change that could
    /// depend on them is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Status>,
    /// The tool that manages the Ingress, if any.
    pub provenance: Provenance,
    /// The Ingress object.
    pub origin: ObjectReference,
}

/// The `spec.tls` entry of an Ingress that serves `host`, with its index: one that lists the host,
/// else one whose wildcard covers it. A wildcard "matches only a single label" [k8s-ingressrule].
///
/// [k8s-ingressrule]: https://github.com/kubernetes/api/blob/v0.34.0/networking/v1/types.go
#[must_use]
pub fn tls_entry<'a>(tls: &'a [IngressTLS], host: &str) -> Option<(usize, &'a IngressTLS)> {
    let listing = |name: &str| {
        tls.iter()
            .enumerate()
            .find(|(_, entry)| entry.hosts.iter().flatten().any(|h| h == name))
    };
    listing(host).or_else(|| listing(&format!("*.{}", host.split_once('.')?.1)))
}

/// The Secret an Ingress names for one HTTPS host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RouteTls {
    /// The host.
    pub host: String,
    /// The `kubernetes.io/tls` Secret; absent when the entry names none and the controller's
    /// default certificate serves the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_name: Option<String>,
}

/// A Traefik `Middleware` an Ingress lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RouteMiddleware {
    /// The host it acts on; absent when it acts on every host of the Ingress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The `Middleware`'s name; on an `HTTPRoute`, which redirects with a filter, the route's.
    pub middleware: String,
    /// The host a redirect sends to, when the route says it: an `HTTPRoute`'s `RequestRedirect`
    /// filter. A Traefik redirect says it in its `Middleware`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Whether that redirect is permanent (status 301 or 308).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permanent: Option<bool>,
}

/// One backend of an Ingress: the requests that reach a Service port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RouteRule {
    /// The host it matches; absent matches every host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The path it matches; absent for the default backend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `Prefix`, `Exact` or `ImplementationSpecific`; absent for the default backend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_type: Option<String>,
    /// The backend Service's name.
    pub service: String,
    /// The backend Service port, a number or a port name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    /// The backend in its Ingress.
    pub origin: ObjectReference,
}
