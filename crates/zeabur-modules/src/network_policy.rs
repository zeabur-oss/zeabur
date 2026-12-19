//! NetworkPolicy: who may reach each service of a project, and where each may go, from the
//! project's `networking.k8s.io/v1` `NetworkPolicy` objects [k8s-netpol].
//!
//! # What is evaluated
//!
//! The rules of the Kubernetes documentation [k8s-netpol], for traffic between pods:
//!
//! - A pod is isolated for ingress when a policy of its namespace selects it (`podSelector`) and
//!   lists `Ingress` in `policyTypes`; for egress, `Egress`. A policy that names no `policyTypes`
//!   has `Ingress`, and `Egress` too when it has egress rules.
//! - A pod that no policy isolates accepts (or sends) everything. An isolated pod accepts what the
//!   union of its policies' rules allows; a rule without `from` (`to`) allows every peer, a rule
//!   without `ports` every port.
//! - A peer with only `podSelector` means pods of the policy's namespace; with only
//!   `namespaceSelector`, every pod of the matching namespaces; with both, the matching pods of the
//!   matching namespaces. `ipBlock` addresses lie outside the cluster's pods and are read as
//!   "outside".
//! - A connection from one service to another needs both: the caller's egress and the callee's
//!   ingress.
//!
//! - A rule's `ports` list is matched against the port a connection arrives on at the destination
//!   pod. A port is a number, or a name that the destination pod's container port of that name
//!   resolves; `endPort` closes a range of numbers; the protocol defaults to `TCP` [k8s-netpol].
//! - A caller reaches a callee through a Kubernetes Service, whose `targetPort` (a number or a
//!   container port name) is the port the pod receives [k8s-service-port]. Each Service port of the
//!   callee is checked, and the answer is [`Access::Allowed`] when the policies admit all of them,
//!   [`Access::Blocked`] when they admit none, and [`Access::Limited`] for some. When the ports are
//!   not known (no Service selects the callee, or a named `targetPort` matches no container port),
//!   a rule that lists ports gives [`Access::Limited`].
//! - A `namespaceSelector` (`matchLabels` and `matchExpressions`) is matched against the labels of
//!   the namespace objects Zeabur could read as the person. A namespace it could not read is
//!   matched only through the labels known without reading it (see below), and a selector on any
//!   other label gives [`Access::Limited`], never "allowed".
//!
//! # What is assumed
//!
//! - Namespaces carry the label `kubernetes.io/metadata.name` set to their name, which the API
//!   server has added to every namespace since Kubernetes 1.21 [k8s-ns-label]; it is the one label
//!   taken for granted when a namespace could not be read.
//! - The ingress controller is Traefik, pods labelled `app.kubernetes.io/name: traefik`, in one of
//!   two namespaces: `kube-system` (k3s's packaged Traefik [k3s-traefik]) or `traefik`, labelled
//!   [`PLATFORM_LABEL`]. The project cannot see which one, so when the two give different answers,
//!   the ingress controller is [`Access::Limited`].
//! - Cluster DNS runs in `kube-system`, pods labelled `k8s-app: kube-dns`, port 53 [k8s-dns].
//!
//! # What is not known
//!
//! Whether the policies are enforced at all: that is the network plugin's job, and a plugin
//! without NetworkPolicy support accepts the objects and enforces nothing [k8s-netpol]. k3s
//! enforces them with its embedded controller unless it was started with
//! `--disable-network-policy` [k3s-netpol]. Clients say so wherever they show reachability.
//!
//! [k8s-netpol]: https://kubernetes.io/docs/concepts/services-networking/network-policies/
//! [k8s-service-port]: https://kubernetes.io/docs/concepts/services-networking/service/#field-spec-ports
//! [k8s-ns-label]: https://kubernetes.io/docs/reference/labels-annotations-taints/#kubernetes-io-metadata-name
//! [k3s-traefik]: https://docs.k3s.io/networking/networking-services#traefik-ingress-controller
//! [k3s-netpol]: https://docs.k3s.io/networking/basic-network-options#embedded-network-policy-controller
//! [k8s-dns]: https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::Namespace;
use k8s_openapi::api::networking::v1::{
    NetworkPolicy, NetworkPolicyEgressRule, NetworkPolicyIngressRule, NetworkPolicyPeer,
    NetworkPolicyPort, NetworkPolicySpec,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_model::adapters::selector::{is_empty, matches};
use zeabur_model::kernel::isolation::{PLATFORM_LABEL, PROJECT_POLICY, project_policy};
use zeabur_model::{Citation, Fix, FixKind, Gap, Message, ObjectReference, Severity, WorkloadKind};

use crate::{Module, Read};

/// The module.
pub static MODULE: Module = Module {
    id: "network-policy",
    component: None,
    capability: "network-policy",
    reads: &[NETWORK_POLICIES],
    http: &[],
};

/// `networking.k8s.io/v1` `NetworkPolicy`, in the project's namespace.
pub const NETWORK_POLICIES: Read = Read {
    group: "networking.k8s.io",
    version: "v1",
    resource: "networkpolicies",
    kind: "NetworkPolicy",
};

/// The namespace label the API server sets to the namespace's name.
pub const NAMESPACE_NAME_LABEL: &str = "kubernetes.io/metadata.name";

/// A port of a pod: a number, or the name of a container port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortRef {
    /// A port number.
    Number(i32),
    /// The name of a container port.
    Name(String),
}

/// A container port of a pod template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerPort {
    /// Its name, when it has one.
    pub name: Option<String>,
    /// Its number.
    pub number: i32,
    /// `TCP`, `UDP` or `SCTP`.
    pub protocol: String,
}

/// A port of a Kubernetes Service that selects the pods: where it sends traffic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceTarget {
    /// The Service's `targetPort`: a number, or a container port name.
    pub target: PortRef,
    /// `TCP`, `UDP` or `SCTP`.
    pub protocol: String,
}

/// One service of the project, as reachability sees it: its pods' labels and ports.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Workload {
    /// Its id, `projects/<p>/services/<kind>/<name>`.
    pub id: String,
    /// Its pod template's labels.
    pub labels: BTreeMap<String, String>,
    /// The container ports its pod template declares.
    pub container_ports: Vec<ContainerPort>,
    /// The ports of the Services that select its pods; empty when none does.
    pub service_targets: Vec<ServiceTarget>,
}

/// How far a peer may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NetworkPolicyAccess)]
pub enum Access {
    /// Every port.
    Allowed,
    /// Some ports, or only when labels Zeabur cannot read match.
    Limited,
    /// Nothing.
    Blocked,
}

impl Access {
    /// The wider of two.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        self.min(other)
    }

    /// Both must allow.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        self.max(other)
    }
}

/// One service's reachability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NetworkPolicyService)]
pub struct ServiceReachability {
    /// The service's id.
    pub service: String,
    /// The policies that select its pods, by name.
    pub selected_by: Vec<String>,
    /// A policy limits what reaches it.
    pub ingress_isolated: bool,
    /// A policy limits where it goes.
    pub egress_isolated: bool,
    /// Services of the project that may reach it, with how far.
    pub from_services: Vec<Peer>,
    /// The ingress controller (Traefik).
    pub from_ingress_controller: Access,
    /// Pods of other namespaces, whatever their labels.
    pub from_other_namespaces: Access,
    /// Cluster DNS (port 53 in `kube-system`).
    pub to_dns: Access,
    /// Addresses outside the cluster's pods.
    pub to_outside: Access,
    /// The address ranges Zeabur's egress limit lets its pods reach; absent when no such limit
    /// selects them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub egress_limit: Option<Vec<String>>,
}

/// A service and how far it may reach another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NetworkPolicyPeer)]
pub struct Peer {
    /// The service's id.
    pub service: String,
    /// How far.
    pub access: Access,
    /// The policies, by name, that decide it: those whose rules admit it, on its way out or on the
    /// service's way in; when it is blocked, those that isolate the blocking side and admit
    /// nothing from it. Empty when no policy isolates either side.
    pub via: Vec<String>,
}

/// A connection the project shows (inferred from configuration), and whether the policies let it
/// through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NetworkPolicyConnection)]
pub struct Connection {
    /// The caller's id.
    pub from: String,
    /// The callee's id.
    pub to: String,
    /// The caller's egress and the callee's ingress together.
    pub access: Access,
    /// Where it is stopped, when [`Access::Blocked`]: `egress`, `ingress` or both.
    pub blocked_at: Vec<String>,
}

/// The project's reachability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NetworkPolicyReachability)]
pub struct Reachability {
    /// The project's policies, by name.
    pub policies: Vec<String>,
    /// The project has its own policy, [`PROJECT_POLICY`].
    pub project_policy: bool,
    /// The other namespaces a policy lets in whole, by `kubernetes.io/metadata.name`.
    pub allowed_namespaces: Vec<AllowedNamespace>,
    /// Every service, in the order given.
    pub services: Vec<ServiceReachability>,
    /// The connections given, in that order.
    pub connections: Vec<Connection>,
}

/// A namespace that a policy lets reach every pod of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NetworkPolicyAllowedNamespace)]
pub struct AllowedNamespace {
    /// The namespace.
    pub namespace: String,
    /// The policy that lets it in.
    pub policy: String,
}

/// The namespaces `policy` lets reach every pod of `namespace`, on every port. Only a policy of
/// this shape counts, as a person writes it with kubectl:
///
/// ```yaml
/// spec:
///   podSelector: {}
///   policyTypes: [Ingress]
///   ingress:
///     - from:
///         - namespaceSelector:
///             matchLabels: {kubernetes.io/metadata.name: <namespace>}
/// ```
fn allowed_namespaces(policy: &NetworkPolicy, namespace: &str) -> Vec<String> {
    let Some(spec) = &policy.spec else {
        return Vec::new();
    };
    let rules = spec.ingress.as_deref().unwrap_or_default();
    if !is_empty(&spec.pod_selector.clone().unwrap_or_default())
        || types(policy) != (true, false)
        || rules.is_empty()
    {
        return Vec::new();
    }
    let mut found = Vec::new();
    for rule in rules {
        if rule.ports.as_ref().is_some_and(|p| !p.is_empty()) {
            return Vec::new();
        }
        let peers = rule.from.as_deref().unwrap_or_default();
        if peers.is_empty() {
            return Vec::new();
        }
        for peer in peers {
            let name = peer
                .namespace_selector
                .as_ref()
                .filter(|_| peer.ip_block.is_none())
                .filter(|_| peer.pod_selector.as_ref().is_none_or(is_empty))
                .filter(|s| s.match_expressions.as_ref().is_none_or(Vec::is_empty))
                .and_then(|s| s.match_labels.as_ref())
                .filter(|labels| labels.len() == 1)
                .and_then(|labels| labels.get(NAMESPACE_NAME_LABEL));
            match name {
                Some(name) if name != namespace => found.push(name.clone()),
                _ => return Vec::new(),
            }
        }
    }
    found
}

/// What reachability is computed from.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// The project's namespace.
    pub namespace: &'a str,
    /// Its services.
    pub workloads: &'a [Workload],
    /// Its NetworkPolicy objects.
    pub policies: &'a [NetworkPolicy],
    /// The connections to check, `(from, to)` by service id.
    pub connections: &'a [(String, String)],
    /// The namespaces the person could read, for `namespaceSelector`.
    pub namespaces: &'a [Namespace],
}

/// A pod somewhere, as a rule's peer: its namespace's name and, where known, its labels.
struct Pod<'a> {
    namespace: &'a str,
    /// The namespace has [`PLATFORM_LABEL`]; `None`: not known. Used when `namespace_labels` is
    /// `None`.
    platform: Option<bool>,
    /// The labels of the namespace as read; `None`: it was not read.
    namespace_labels: Option<BTreeMap<String, String>>,
    /// `None`: any labels (unknown).
    labels: Option<&'a BTreeMap<String, String>>,
}

/// The policies sorted by name.
fn policies(objects: &[NetworkPolicy]) -> Vec<NetworkPolicy> {
    let mut out = objects.to_vec();
    out.sort_by(|a, b| a.metadata.name.cmp(&b.metadata.name));
    out
}

/// The policy types a policy has, with the documented defaults.
fn types(policy: &NetworkPolicy) -> (bool, bool) {
    let spec = policy.spec.as_ref();
    spec.and_then(|s| s.policy_types.as_ref()).map_or_else(
        || {
            (
                true,
                spec.and_then(|s| s.egress.as_ref())
                    .is_some_and(|e| !e.is_empty()),
            )
        },
        |types| {
            (
                types.iter().any(|t| t == "Ingress"),
                types.iter().any(|t| t == "Egress"),
            )
        },
    )
}

fn selects(policy: &NetworkPolicy, labels: &BTreeMap<String, String>) -> bool {
    policy
        .spec
        .as_ref()
        .is_some_and(|s| s.pod_selector.as_ref().is_none_or(|p| matches(p, labels)))
}

/// How far a rule's peers admit `pod`, evaluated in `namespace` (the policy's). A selector Zeabur
/// cannot evaluate (unknown labels) gives [`Access::Limited`].
fn peer_access(peers: Option<&Vec<NetworkPolicyPeer>>, namespace: &str, pod: &Pod<'_>) -> Access {
    let Some(peers) = peers.filter(|p| !p.is_empty()) else {
        return Access::Allowed;
    };
    let mut best = Access::Blocked;
    for peer in peers {
        if peer.ip_block.is_some() {
            continue;
        }
        let namespace_ok = match &peer.namespace_selector {
            None => Access::from(pod.namespace == namespace),
            // Any other namespace: an empty selector takes them all, another some of them.
            Some(selector) if pod.namespace.is_empty() => {
                if is_empty(selector) {
                    Access::Allowed
                } else {
                    Access::Limited
                }
            }
            Some(selector) if pod.namespace_labels.is_some() => {
                let mut labels = pod.namespace_labels.clone().unwrap_or_default();
                labels
                    .entry(NAMESPACE_NAME_LABEL.to_owned())
                    .or_insert_with(|| pod.namespace.to_owned());
                Access::from(matches(selector, &labels))
            }
            Some(selector) => {
                let mut labels =
                    BTreeMap::from([(NAMESPACE_NAME_LABEL.to_owned(), pod.namespace.to_owned())]);
                if pod.platform == Some(true) {
                    labels.insert(PLATFORM_LABEL.to_owned(), "true".to_owned());
                }
                let known = |key: &str| {
                    key == NAMESPACE_NAME_LABEL || (key == PLATFORM_LABEL && pod.platform.is_some())
                };
                if matches(selector, &labels) {
                    Access::Allowed
                } else if selector
                    .match_labels
                    .iter()
                    .flatten()
                    .all(|(k, _)| known(k))
                    && selector
                        .match_expressions
                        .iter()
                        .flatten()
                        .all(|e| known(&e.key))
                {
                    // Decided by the labels Zeabur knows: it does not match.
                    Access::Blocked
                } else {
                    Access::Limited
                }
            }
        };
        let pod_ok = match (&peer.pod_selector, pod.labels) {
            (None, _) => Access::Allowed,
            (Some(selector), _) if is_empty(selector) => Access::Allowed,
            (Some(selector), Some(labels)) => Access::from(matches(selector, labels)),
            (Some(_), None) => Access::Limited,
        };
        best = best.or(namespace_ok.and(pod_ok));
    }
    best
}

impl From<bool> for Access {
    fn from(allowed: bool) -> Self {
        if allowed {
            Self::Allowed
        } else {
            Self::Blocked
        }
    }
}

/// A port a connection arrives on at the destination pod.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    number: i32,
    protocol: String,
    /// The names of the destination pod's container ports with this number and protocol.
    names: Vec<String>,
}

/// The ports a rule's `ports` are checked against.
#[derive(Clone, Copy)]
enum Dest<'a> {
    /// Not known: a rule that lists ports gives [`Access::Limited`].
    Unknown,
    /// The ports of the destination, as the Services of the callee map them.
    Ports(&'a [Target]),
}

/// The ports `w` receives from its Services; `None` when they are not known: no Service selects
/// it, or a named `targetPort` matches no container port.
fn targets(w: &Workload) -> Option<Vec<Target>> {
    if w.service_targets.is_empty() {
        return None;
    }
    w.service_targets
        .iter()
        .map(|service| {
            let number = match &service.target {
                PortRef::Number(n) => *n,
                PortRef::Name(name) => {
                    w.container_ports
                        .iter()
                        .find(|c| c.name.as_ref() == Some(name) && c.protocol == service.protocol)?
                        .number
                }
            };
            Some(Target {
                number,
                protocol: service.protocol.clone(),
                names: w
                    .container_ports
                    .iter()
                    .filter(|c| c.number == number && c.protocol == service.protocol)
                    .filter_map(|c| c.name.clone())
                    .collect(),
            })
        })
        .collect()
}

/// The ports of cluster DNS, as k3s names them: 53/UDP `dns` and 53/TCP `dns-tcp` [k3s-coredns].
///
/// [k3s-coredns]: https://github.com/k3s-io/k3s/blob/master/manifests/coredns.yaml
fn dns_targets() -> [Target; 2] {
    let port = |protocol: &str, name: &str| Target {
        number: 53,
        protocol: protocol.to_owned(),
        names: vec![name.to_owned()],
    };
    [port("UDP", "dns"), port("TCP", "dns-tcp")]
}

/// The destination of a connection to a workload whose ports are `targets`.
fn dest_of(targets: Option<&[Target]>) -> Dest<'_> {
    targets.map_or(Dest::Unknown, Dest::Ports)
}

/// Whether one entry of a rule's `ports` covers `target`: the same protocol (default `TCP`), and
/// the number, the range from `port` to `endPort`, or the container port name [k8s-netpol].
///
/// [k8s-netpol]: https://kubernetes.io/docs/concepts/services-networking/network-policies/
fn covers(port: &NetworkPolicyPort, target: &Target) -> bool {
    if port.protocol.as_deref().unwrap_or("TCP") != target.protocol {
        return false;
    }
    match &port.port {
        None => true,
        Some(IntOrString::Int(first)) => port.end_port.map_or(*first == target.number, |last| {
            *first <= target.number && target.number <= last
        }),
        Some(IntOrString::String(name)) => {
            port.end_port.is_none() && target.names.iter().any(|n| n == name)
        }
    }
}

/// Whether a rule's ports cover every port (`Allowed`), none (`Blocked`) or some (`Limited`) of
/// `dest`.
fn port_access(ports: Option<&Vec<NetworkPolicyPort>>, dest: Dest<'_>) -> Access {
    let Some(ports) = ports.filter(|p| !p.is_empty()) else {
        return Access::Allowed;
    };
    match dest {
        Dest::Unknown => Access::Limited,
        Dest::Ports(targets) => aggregate(
            targets
                .iter()
                .map(|t| Access::from(ports.iter().any(|p| covers(p, t)))),
        ),
    }
}

/// The answer for several ports: the one they all give, otherwise [`Access::Limited`].
fn aggregate(mut each: impl Iterator<Item = Access>) -> Access {
    let Some(first) = each.next() else {
        return Access::Limited;
    };
    if each.all(|a| a == first) {
        first
    } else {
        Access::Limited
    }
}

/// The ports `dest` is judged on one by one: each target, or one slot when the ports are not
/// known.
fn slots(dest: Dest<'_>) -> Vec<Dest<'_>> {
    match dest {
        Dest::Ports(targets) if !targets.is_empty() => targets
            .iter()
            .map(|t| Dest::Ports(std::slice::from_ref(t)))
            .collect(),
        Dest::Ports(_) | Dest::Unknown => vec![Dest::Unknown],
    }
}

/// How far the rules of a policy admit a peer, port by port: each rule's peer access and ports.
/// Rules add up port by port, so one rule may admit a port and another a second port.
fn rules_access(
    rules: &[(Access, Option<&Vec<NetworkPolicyPort>>)],
    dest: Dest<'_>,
) -> Vec<Access> {
    slots(dest)
        .into_iter()
        .map(|slot| {
            rules.iter().fold(Access::Blocked, |best, &(peer, ports)| {
                best.or(peer.and(port_access(ports, slot)))
            })
        })
        .collect()
}

/// One side of a connection: how far the policies that isolate it admit the peer, port by port,
/// and which policies.
struct Side<'p> {
    /// Port by port, the union of what every isolating policy admits [k8s-netpol].
    ///
    /// [k8s-netpol]: https://kubernetes.io/docs/concepts/services-networking/network-policies/
    ports: Vec<Access>,
    /// The isolating policies, each with how far its own rules admit the peer, port by port.
    by: Vec<(&'p NetworkPolicy, Vec<Access>)>,
}

impl<'p> Side<'p> {
    fn new(dest: Dest<'_>, by: Vec<(&'p NetworkPolicy, Vec<Access>)>) -> Self {
        let fill = if by.is_empty() {
            Access::Allowed
        } else {
            Access::Blocked
        };
        let mut ports = vec![fill; slots(dest).len()];
        for (_, each) in &by {
            for (port, access) in ports.iter_mut().zip(each) {
                *port = port.or(*access);
            }
        }
        Self { ports, by }
    }

    fn access(&self) -> Access {
        aggregate(self.ports.iter().copied())
    }

    /// The policies that decide it: those that admit the peer on some port, or, when none does,
    /// every one that isolates it.
    fn deciding(&self) -> impl Iterator<Item = &'p NetworkPolicy> + '_ {
        let blocked = self.access() == Access::Blocked;
        self.by
            .iter()
            .filter(move |(_, each)| blocked || each.iter().any(|a| *a != Access::Blocked))
            .map(|(policy, _)| *policy)
    }
}

/// A connection needs both sides to admit the same port, so the sides join port by port before
/// the ports add up.
fn joined(out: &Side<'_>, into: &Side<'_>) -> Access {
    aggregate(out.ports.iter().zip(&into.ports).map(|(o, i)| o.and(*i)))
}

/// Ingress to `labels` (pods of `namespace`) from `pod`.
fn ingress_side<'p>(
    policies: &'p [NetworkPolicy],
    namespace: &str,
    labels: &BTreeMap<String, String>,
    pod: &Pod<'_>,
    dest: Dest<'_>,
) -> Side<'p> {
    Side::new(
        dest,
        policies
            .iter()
            .filter(|p| types(p).0 && selects(p, labels))
            .map(|policy| {
                let rules = policy
                    .spec
                    .iter()
                    .flat_map(|s| s.ingress.iter().flatten())
                    .map(|rule| {
                        (
                            peer_access(rule.from.as_ref(), namespace, pod),
                            rule.ports.as_ref(),
                        )
                    });
                (policy, rules_access(&rules.collect::<Vec<_>>(), dest))
            })
            .collect(),
    )
}

fn ingress(
    policies: &[NetworkPolicy],
    namespace: &str,
    labels: &BTreeMap<String, String>,
    pod: &Pod<'_>,
    dest: Dest<'_>,
) -> Access {
    ingress_side(policies, namespace, labels, pod, dest).access()
}

/// Egress from `labels`: to `pod`, or with `pod` `None` to the outside.
fn egress_side<'p>(
    policies: &'p [NetworkPolicy],
    namespace: &str,
    labels: &BTreeMap<String, String>,
    pod: Option<&Pod<'_>>,
    dest: Dest<'_>,
) -> Side<'p> {
    Side::new(
        dest,
        policies
            .iter()
            .filter(|p| types(p).1 && selects(p, labels))
            .map(|policy| {
                let rules = policy
                    .spec
                    .iter()
                    .flat_map(|s| s.egress.iter().flatten())
                    .map(|rule| {
                        let peers = pod.map_or_else(
                            || match rule.to.as_ref().filter(|t| !t.is_empty()) {
                                None => Access::Allowed,
                                Some(to) if to.iter().any(|p| p.ip_block.is_some()) => {
                                    Access::Allowed
                                }
                                Some(_) => Access::Blocked,
                            },
                            |pod| peer_access(rule.to.as_ref(), namespace, pod),
                        );
                        (peers, rule.ports.as_ref())
                    });
                (policy, rules_access(&rules.collect::<Vec<_>>(), dest))
            })
            .collect(),
    )
}

fn egress(
    policies: &[NetworkPolicy],
    namespace: &str,
    labels: &BTreeMap<String, String>,
    pod: Option<&Pod<'_>>,
    dest: Dest<'_>,
) -> Access {
    egress_side(policies, namespace, labels, pod, dest).access()
}

/// The labels of the namespace `name` among those read; `None` when it was not read.
fn namespace_labels(namespaces: &[Namespace], name: &str) -> Option<BTreeMap<String, String>> {
    namespaces
        .iter()
        .find(|n| n.metadata.name.as_deref() == Some(name))
        .map(|n| n.metadata.labels.clone().unwrap_or_default())
}

/// Egress of `from` and ingress of `to`, both pods of `namespace`.
fn between<'p>(
    policies: &'p [NetworkPolicy],
    namespace: &str,
    namespaces: &[Namespace],
    from: &Workload,
    to: &Workload,
) -> (Side<'p>, Side<'p>) {
    let ports = targets(to);
    let dest = dest_of(ports.as_deref());
    let out = egress_side(
        policies,
        namespace,
        &from.labels,
        Some(&Pod {
            namespace,
            platform: None,
            namespace_labels: namespace_labels(namespaces, namespace),
            labels: Some(&to.labels),
        }),
        dest,
    );
    let into = ingress_side(
        policies,
        namespace,
        &to.labels,
        &Pod {
            namespace,
            platform: None,
            namespace_labels: namespace_labels(namespaces, namespace),
            labels: Some(&from.labels),
        },
        dest,
    );
    (out, into)
}

/// Which sides stop a blocked connection, egress then ingress: each that blocks every port, or
/// both when each admits some port but no port is admitted by both.
fn stopped_at(out: &Side<'_>, into: &Side<'_>) -> [bool; 2] {
    let sides = [out.access(), into.access()].map(|a| a == Access::Blocked);
    if sides == [false, false] {
        [true, true]
    } else {
        sides
    }
}

/// The policies, by name, that decide a connection: when it is blocked, those of each side that
/// stops it; otherwise those that admit it on either side.
fn via(out: &Side<'_>, into: &Side<'_>) -> Vec<String> {
    let stops = if joined(out, into) == Access::Blocked {
        stopped_at(out, into)
    } else {
        [true, true]
    };
    let mut names: Vec<String> = [out, into]
        .into_iter()
        .zip(stops)
        .filter_map(|(side, stops)| stops.then_some(side))
        .flat_map(Side::deciding)
        .filter_map(|p| p.metadata.name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// One service's reachability among `workloads`.
fn service(policies: &[NetworkPolicy], input: Input<'_>, w: &Workload) -> ServiceReachability {
    let namespace = input.namespace;
    let isolated = |ingress_side: bool| {
        policies.iter().any(|p| {
            let (i, e) = types(p);
            (if ingress_side { i } else { e }) && selects(p, &w.labels)
        })
    };
    let traefik = BTreeMap::from([("app.kubernetes.io/name".to_owned(), "traefik".to_owned())]);
    let core_dns = BTreeMap::from([("k8s-app".to_owned(), "kube-dns".to_owned())]);
    let ports = targets(w);
    ServiceReachability {
        service: w.id.clone(),
        selected_by: policies
            .iter()
            .filter(|p| selects(p, &w.labels))
            .filter_map(|p| p.metadata.name.clone())
            .collect(),
        ingress_isolated: isolated(true),
        egress_isolated: isolated(false),
        from_services: input
            .workloads
            .iter()
            .filter(|other| other.id != w.id)
            .map(|other| {
                let (out, into) = between(policies, namespace, input.namespaces, other, w);
                Peer {
                    service: other.id.clone(),
                    access: joined(&out, &into),
                    via: via(&out, &into),
                }
            })
            .collect(),
        from_ingress_controller: {
            let from = |namespace_name, platform| {
                ingress(
                    policies,
                    namespace,
                    &w.labels,
                    &Pod {
                        namespace: namespace_name,
                        platform,
                        namespace_labels: namespace_labels(input.namespaces, namespace_name),
                        labels: Some(&traefik),
                    },
                    dest_of(ports.as_deref()),
                )
            };
            let (k3s, platform) = (from("kube-system", None), from("traefik", Some(true)));
            if k3s == platform {
                k3s
            } else {
                Access::Limited
            }
        },
        from_other_namespaces: ingress(
            policies,
            namespace,
            &w.labels,
            &Pod {
                namespace: "",
                platform: None,
                namespace_labels: None,
                labels: None,
            },
            dest_of(ports.as_deref()),
        ),
        to_dns: egress(
            policies,
            namespace,
            &w.labels,
            Some(&Pod {
                namespace: "kube-system",
                platform: None,
                namespace_labels: namespace_labels(input.namespaces, "kube-system"),
                labels: Some(&core_dns),
            }),
            Dest::Ports(&dns_targets()),
        ),
        to_outside: egress(policies, namespace, &w.labels, None, Dest::Unknown),
        egress_limit: egress_limit(policies, w),
    }
}

/// The `ipBlock` ranges of Zeabur's egress limit, `<workload>-egress-limit`, when it selects the
/// pods of `w`.
fn egress_limit(policies: &[NetworkPolicy], w: &Workload) -> Option<Vec<String>> {
    let workload = w.id.rsplit('/').next().unwrap_or_default();
    let name = format!("{workload}-egress-limit");
    let policy = policies
        .iter()
        .find(|p| p.metadata.name.as_deref() == Some(name.as_str()) && selects(p, &w.labels))?;
    Some(
        policy
            .spec
            .iter()
            .flat_map(|spec| spec.egress.iter().flatten())
            .flat_map(|rule| rule.to.iter().flatten())
            .filter_map(|peer| Some(peer.ip_block.as_ref()?.cidr.clone()))
            .collect(),
    )
}

/// The project's reachability.
#[must_use]
pub fn reachability(input: Input<'_>) -> Reachability {
    let policies = policies(input.policies);
    let services = input
        .workloads
        .iter()
        .map(|w| service(&policies, input, w))
        .collect();
    let by_id: BTreeMap<&str, &Workload> =
        input.workloads.iter().map(|w| (w.id.as_str(), w)).collect();
    let connections = input
        .connections
        .iter()
        .filter_map(|(from, to)| {
            let (Some(a), Some(b)) = (by_id.get(from.as_str()), by_id.get(to.as_str())) else {
                return None;
            };
            let (out, into) = between(&policies, input.namespace, input.namespaces, a, b);
            let access = joined(&out, &into);
            let blocked_at = if access == Access::Blocked {
                ["egress", "ingress"]
                    .into_iter()
                    .zip(stopped_at(&out, &into))
                    .filter(|&(_, stops)| stops)
                    .map(|(at, _)| at.to_owned())
                    .collect()
            } else {
                Vec::new()
            };
            Some(Connection {
                from: from.clone(),
                to: to.clone(),
                access,
                blocked_at,
            })
        })
        .collect();
    let mut allowed: Vec<AllowedNamespace> = policies
        .iter()
        .flat_map(|p| {
            let name = p.metadata.name.clone().unwrap_or_default();
            allowed_namespaces(p, input.namespace)
                .into_iter()
                .map(move |namespace| AllowedNamespace {
                    namespace,
                    policy: name.clone(),
                })
        })
        .collect();
    allowed.sort_by(|a, b| (&a.namespace, &a.policy).cmp(&(&b.namespace, &b.policy)));
    Reachability {
        policies: policies
            .iter()
            .filter_map(|p| p.metadata.name.clone())
            .collect(),
        project_policy: policies
            .iter()
            .any(|p| p.metadata.name.as_deref() == Some(PROJECT_POLICY)),
        allowed_namespaces: allowed,
        services,
        connections,
    }
}

/// What deleting one policy opens, compared with the project as it is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Opened {
    /// Services, by id, that the policy isolates for ingress and nothing else does.
    pub ingress: Vec<String>,
    /// Services, by id, that the policy isolates for egress and nothing else does.
    pub egress: Vec<String>,
    /// The connections given, `(from, to)` by service id, that reach further without it.
    pub connections: Vec<(String, String)>,
}

/// What deleting the policy `name` opens: reachability evaluated with and without it.
///
/// Rules of different policies add up and never subtract [k8s-netpol], so taking one away can
/// only narrow what is allowed for the pods it isolates, or, when it was the only policy that
/// selected them, lift their isolation altogether: those pods then accept (or send) everything.
///
/// [k8s-netpol]: https://kubernetes.io/docs/concepts/services-networking/network-policies/
#[must_use]
pub fn opened_without(input: Input<'_>, name: &str) -> Opened {
    let rest: Vec<NetworkPolicy> = input
        .policies
        .iter()
        .filter(|p| p.metadata.name.as_deref() != Some(name))
        .cloned()
        .collect();
    let before = reachability(input);
    let after = reachability(Input {
        policies: &rest,
        ..input
    });
    let services = || before.services.iter().zip(&after.services);
    Opened {
        ingress: services()
            .filter(|(was, now)| was.ingress_isolated && !now.ingress_isolated)
            .map(|(was, _)| was.service.clone())
            .collect(),
        egress: services()
            .filter(|(was, now)| was.egress_isolated && !now.egress_isolated)
            .map(|(was, _)| was.service.clone())
            .collect(),
        connections: before
            .connections
            .iter()
            .zip(&after.connections)
            .filter(|(was, now)| now.access < was.access)
            .map(|(was, _)| (was.from.clone(), was.to.clone()))
            .collect(),
    }
}

/// The policies that keep every connection from the internet off service `id`; `None` when no
/// policy isolates it for ingress, one may admit such a connection, or `id` is not a service of
/// `input`.
///
/// A connection to a `LoadBalancer` port comes from outside the cluster's pods or, through k3s
/// `ServiceLB`, from a pod in `kube-system` [k3s-servicelb]. So a rule admits it when it has no
/// `from`, an `ipBlock` peer, or a peer that may be a `kube-system` pod; a rule that names ports
/// counts as admitting.
///
/// [k3s-servicelb]: https://docs.k3s.io/networking/networking-services#how-the-service-lb-works
#[must_use]
pub fn blocks_internet(input: Input<'_>, id: &str) -> Option<Vec<String>> {
    let workload = input.workloads.iter().find(|w| w.id == id)?;
    let policies = policies(input.policies);
    let kube_system = Pod {
        namespace: "kube-system",
        platform: None,
        namespace_labels: namespace_labels(input.namespaces, "kube-system"),
        labels: None,
    };
    let isolating: Vec<&NetworkPolicy> = policies
        .iter()
        .filter(|p| types(p).0 && selects(p, &workload.labels))
        .collect();
    if isolating.is_empty() {
        return None;
    }
    let admits = isolating.iter().any(|policy| {
        policy
            .spec
            .iter()
            .flat_map(|s| s.ingress.iter().flatten())
            .any(|rule| {
                rule.from
                    .as_ref()
                    .is_none_or(|from| from.is_empty() || from.iter().any(|p| p.ip_block.is_some()))
                    || peer_access(rule.from.as_ref(), input.namespace, &kube_system)
                        != Access::Blocked
            })
    });
    if admits {
        return None;
    }
    Some(
        isolating
            .iter()
            .filter_map(|p| p.metadata.name.clone())
            .collect(),
    )
}

/// The connections the policies block: what the "blocked connection" gap reports.
#[must_use]
pub fn blocked_connections(reachability: &Reachability) -> Vec<&Connection> {
    reachability
        .connections
        .iter()
        .filter(|c| c.access == Access::Blocked)
        .collect()
}

/// The id of the rule [`gaps`] checks.
pub const BLOCKED_CONNECTION: &str = "blocked-connection";

/// The rule `blocked-connection`: a connection the project's own configuration implies (a variable
/// pointing at another service) that its NetworkPolicy objects block [k8s-netpol].
///
/// A warning, as the caller will fail at run time. The fix is a plan creating the
/// `allow-from-service` preset (see [`presets`]) when the callee's ingress stops it, otherwise a
/// policy that lets the caller reach the callee.
///
/// [k8s-netpol]: https://kubernetes.io/docs/concepts/services-networking/network-policies/
#[must_use]
pub fn gaps(namespace: &str, reachability: &Reachability, workloads: &[Workload]) -> Vec<Gap> {
    let find = |id: &str| workloads.iter().find(|w| w.id == id);
    blocked_connections(reachability)
        .into_iter()
        .filter_map(|connection| {
            let (from, to) = (find(&connection.from)?, find(&connection.to)?);
            let (_, from_name) = kind_and_name(&from.id)?;
            let (to_kind, to_name) = kind_and_name(&to.id)?;
            let egress = connection.blocked_at.iter().any(|at| at == "egress");
            let ingress = connection.blocked_at.iter().any(|at| at == "ingress");
            let at = match (egress, ingress) {
                (true, true) => "both",
                (true, false) => "egress",
                _ => "ingress",
            };
            let message = Message::new("gap.blockedConnection")
                .with("from", from_name)
                .with("to", to_name)
                .with("at", at);
            let fix = if egress {
                let object = policy(
                    namespace,
                    &policy_name(&format!("allow-to-{to_name}"), from),
                    NetworkPolicySpec {
                        pod_selector: Some(selector(&from.labels)),
                        policy_types: Some(vec!["Egress".to_owned()]),
                        egress: Some(vec![NetworkPolicyEgressRule {
                            to: Some(vec![pods_peer(selector(&to.labels))]),
                            ports: None,
                        }]),
                        ..NetworkPolicySpec::default()
                    },
                );
                Fix::new(FixKind::Plan, "networkPolicy.allowEgress")
                    .with("from", from.id.clone())
                    .with("to", to.id.clone())
                    .with("object", serde_json::to_string(&object).ok()?)
            } else {
                let preset = presets(namespace, to, std::slice::from_ref(from))
                    .into_iter()
                    .find(|p| p.from.as_deref() == Some(from.id.as_str()))?;
                Fix::new(FixKind::Plan, "networkPolicy.allowFrom")
                    .with("from", from.id.clone())
                    .with("to", to.id.clone())
                    .with("object", serde_json::to_string(&preset.object).ok()?)
            };
            Some(Gap {
                rule: BLOCKED_CONNECTION.to_owned(),
                severity: Severity::Warning,
                subject: ObjectReference::object(to_kind, to_name),
                service: Some(to.id.clone()),
                message,
                fix,
                citations: vec![Citation {
                    title: "Network Policies".to_owned(),
                    url:
                        "https://kubernetes.io/docs/concepts/services-networking/network-policies/"
                            .to_owned(),
                }],
            })
        })
        .collect()
}

/// Policy model only: a custom resolver may use another path.
#[must_use]
pub fn dns_gaps(reachability: &Reachability) -> Vec<Gap> {
    reachability
        .services
        .iter()
        .filter(|s| s.egress_isolated && s.to_dns == Access::Blocked)
        .filter_map(|s| {
            let (kind, name) = kind_and_name(&s.service)?;
            Some(Gap {
                rule: "dns-egress".to_owned(),
                severity: Severity::Advice,
                subject: ObjectReference::object(kind, name),
                service: Some(s.service.clone()),
                message: Message::new("gap.dnsEgress").with("name", name),
                fix: Fix::new(FixKind::Manual, "dns-egress"),
                citations: vec![Citation {
                    title: "Network Policies".to_owned(),
                    url:
                        "https://kubernetes.io/docs/concepts/services-networking/network-policies/"
                            .to_owned(),
                }],
            })
        })
        .collect()
}

/// How traffic from outside the project reaches its services, by service id.
#[derive(Debug, Clone, Copy, Default)]
pub struct Exposed<'a> {
    /// Services an Ingress or HTTPRoute sends traffic to, through the ingress controller.
    pub routed: &'a [String],
    /// Services behind a `NodePort` or `LoadBalancer` Service, reached from addresses
    /// NetworkPolicy reads as outside the cluster's pods.
    pub published: &'a [String],
}

/// The id of the rule [`unprotected`] checks.
pub const NO_NETWORK_POLICY: &str = "no-network-policy";

/// The rule `no-network-policy`: services of the project that no NetworkPolicy isolates for
/// ingress, each accepting connections from every pod of the cluster [k8s-isolation].
///
/// One finding per project, naming those services. The fix is one plan: the `isolate` preset for
/// each, and `allow-from-ingress-controller` for those an Ingress or HTTPRoute sends traffic to.
/// The plan is checked with [`reachability`], and what it would cut off is named in the message as
/// `cuts`. Always advice, as whether policies take effect depends on the cluster's network plugin.
/// No workloads, no finding.
///
/// [k8s-isolation]: https://kubernetes.io/docs/concepts/services-networking/network-policies/#the-two-sorts-of-pod-isolation
#[must_use]
pub fn unprotected(input: Input<'_>, exposed: Exposed<'_>) -> Option<Gap> {
    let before = reachability(input);
    let open: Vec<&Workload> = input
        .workloads
        .iter()
        .zip(&before.services)
        .filter(|(_, s)| !s.ingress_isolated)
        .map(|(w, _)| w)
        .collect();
    if open.is_empty() {
        return None;
    }
    let objects = vec![project_policy(input.namespace)];
    let mut applied = input.policies.to_vec();
    applied.extend(objects.iter().cloned());
    let after_input = Input {
        policies: &applied,
        ..input
    };
    let after = reachability(after_input);
    let names: Vec<&str> = open
        .iter()
        .filter_map(|w| w.id.rsplit('/').next())
        .collect();
    Some(Gap {
            rule: NO_NETWORK_POLICY.to_owned(),
            severity: Severity::Advice,
            subject: ObjectReference::object("Namespace", input.namespace),
            service: None,
            message: Message::new("gap.noNetworkPolicy")
                .with("services", names.join(","))
                .with(
                    "cuts",
                    cuts(&before, &after, &open, exposed, after_input).join(","),
                ),
            fix: Fix::new(FixKind::Plan, "networkPolicy.isolateProject")
                .with("objects", serde_json::to_string(&objects).unwrap_or_default()),
            citations: vec![
                Citation {
                    title: "Network Policies: the two sorts of pod isolation".to_owned(),
                    url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/#the-two-sorts-of-pod-isolation"
                        .to_owned(),
                },
                Citation {
                    title: "k3s: Network Policy Controller".to_owned(),
                    url: "https://docs.k3s.io/networking/networking-services#network-policy-controller"
                        .to_owned(),
                },
            ],
        })
}

/// What isolating `open` cuts off that is open today, `before` and `after` the plan:
/// `otherNamespaces` (pods of other namespaces reaching them), `outside` (their way out of the
/// cluster), `published` (`NodePort` and `LoadBalancer` traffic, which arrives from addresses
/// outside the cluster's pods) and `connections` (one of the project's connections; the
/// isolation admits every pod of the project, so the model keeps this off).
fn cuts(
    before: &Reachability,
    after: &Reachability,
    open: &[&Workload],
    exposed: Exposed<'_>,
    applied: Input<'_>,
) -> Vec<&'static str> {
    let cut = |field: fn(&ServiceReachability) -> Access| {
        before.services.iter().zip(&after.services).any(|(b, a)| {
            open.iter().any(|w| w.id == b.service)
                && field(b) == Access::Allowed
                && field(a) > field(b)
        })
    };
    [
        ("otherNamespaces", cut(|s| s.from_other_namespaces)),
        ("outside", cut(|s| s.to_outside)),
        (
            "published",
            open.iter().any(|w| {
                exposed.published.contains(&w.id) && blocks_internet(applied, &w.id).is_some()
            }),
        ),
        (
            "connections",
            before
                .connections
                .iter()
                .zip(&after.connections)
                .any(|(b, a)| b.access != Access::Blocked && a.access == Access::Blocked),
        ),
    ]
    .into_iter()
    .filter_map(|(word, cut)| cut.then_some(word))
    .collect()
}

/// The workload kind (`Deployment`) and name of a service id `projects/<p>/services/<kind>/<name>`.
fn kind_and_name(id: &str) -> Option<(&'static str, &str)> {
    let mut parts = id.rsplit('/');
    let name = parts.next()?;
    let kind = WorkloadKind::parse(parts.next()?)?;
    Some((kind.as_str(), name))
}

/// A ready-made policy for a service, to plan as a new object.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NetworkPolicyPreset)]
pub struct Preset {
    /// `isolate`, `allow-from-service` or `allow-from-ingress-controller`.
    pub kind: String,
    /// For `allow-from-service`, the caller's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The NetworkPolicy to create.
    #[schema(value_type = zeabur_model::object_schema::KubeObject)]
    pub object: NetworkPolicy,
}

fn selector(labels: &BTreeMap<String, String>) -> LabelSelector {
    LabelSelector {
        match_labels: Some(labels.clone()),
        match_expressions: None,
    }
}

fn label(key: &str, value: &str) -> LabelSelector {
    selector(&BTreeMap::from([(key.to_owned(), value.to_owned())]))
}

fn pods_peer(pods: LabelSelector) -> NetworkPolicyPeer {
    NetworkPolicyPeer {
        pod_selector: Some(pods),
        ..NetworkPolicyPeer::default()
    }
}

const fn peer(namespaces: LabelSelector, pods: LabelSelector) -> NetworkPolicyPeer {
    NetworkPolicyPeer {
        namespace_selector: Some(namespaces),
        pod_selector: Some(pods),
        ip_block: None,
    }
}

fn ingress_from(from: Vec<NetworkPolicyPeer>) -> Vec<NetworkPolicyIngressRule> {
    vec![NetworkPolicyIngressRule {
        from: Some(from),
        ports: None,
    }]
}

/// A name for a policy: `zeabur-<preset>-<workload name>`, cut to 63 characters.
fn policy_name(preset: &str, workload: &Workload) -> String {
    let name = workload.id.rsplit('/').next().unwrap_or_default();
    let mut out = format!("zeabur-{preset}-{name}");
    out.truncate(63);
    out.trim_end_matches('-').to_owned()
}

fn policy(namespace: &str, name: &str, spec: NetworkPolicySpec) -> NetworkPolicy {
    NetworkPolicy {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(namespace.to_owned()),
            labels: Some(BTreeMap::from([(
                "app.kubernetes.io/managed-by".to_owned(),
                "zeabur".to_owned(),
            )])),
            ..ObjectMeta::default()
        },
        spec: Some(spec),
    }
}

/// The presets for `target`:
///
/// - `isolate`: only the project's own pods reach it, and it reaches only the project and cluster
///   DNS (port 53, UDP and TCP). Without the DNS rule every name lookup fails;
/// - `allow-from-ingress-controller`: Traefik's pods may reach it, in `kube-system` (k3s) or in a
///   namespace labelled [`PLATFORM_LABEL`];
/// - `allow-from-service`, one per other service: that service's pods may reach it.
///
/// Allow rules add to an isolation; on their own they also isolate the service for ingress
/// (a policy that selects pods admits only what its rules allow).
#[must_use]
pub fn presets(namespace: &str, target: &Workload, others: &[Workload]) -> Vec<Preset> {
    let pods = selector(&target.labels);
    let types = |types: &[&str]| Some(types.iter().map(|t| (*t).to_owned()).collect());
    let dns = |protocol: &str| NetworkPolicyPort {
        protocol: Some(protocol.to_owned()),
        port: Some(IntOrString::Int(53)),
        end_port: None,
    };
    let traefik = || label("app.kubernetes.io/name", "traefik");
    let mut out = vec![
        Preset {
            kind: "isolate".to_owned(),
            from: None,
            object: policy(
                namespace,
                &policy_name("isolate", target),
                NetworkPolicySpec {
                    pod_selector: Some(pods.clone()),
                    policy_types: types(&["Ingress", "Egress"]),
                    ingress: Some(ingress_from(vec![pods_peer(LabelSelector::default())])),
                    egress: Some(vec![
                        NetworkPolicyEgressRule {
                            to: Some(vec![pods_peer(LabelSelector::default())]),
                            ports: None,
                        },
                        NetworkPolicyEgressRule {
                            to: Some(vec![peer(
                                label(NAMESPACE_NAME_LABEL, "kube-system"),
                                label("k8s-app", "kube-dns"),
                            )]),
                            ports: Some(vec![dns("UDP"), dns("TCP")]),
                        },
                    ]),
                },
            ),
        },
        Preset {
            kind: "allow-from-ingress-controller".to_owned(),
            from: None,
            object: policy(
                namespace,
                &policy_name("allow-ingress", target),
                NetworkPolicySpec {
                    pod_selector: Some(pods.clone()),
                    policy_types: types(&["Ingress"]),
                    ingress: Some(ingress_from(vec![
                        peer(label(NAMESPACE_NAME_LABEL, "kube-system"), traefik()),
                        peer(label(PLATFORM_LABEL, "true"), traefik()),
                    ])),
                    ..NetworkPolicySpec::default()
                },
            ),
        },
    ];
    for other in others.iter().filter(|o| o.id != target.id) {
        let from_name = other.id.rsplit('/').next().unwrap_or_default();
        out.push(Preset {
            kind: "allow-from-service".to_owned(),
            from: Some(other.id.clone()),
            object: policy(
                namespace,
                &policy_name(&format!("allow-{from_name}"), target),
                NetworkPolicySpec {
                    pod_selector: Some(pods.clone()),
                    policy_types: types(&["Ingress"]),
                    ingress: Some(ingress_from(vec![pods_peer(selector(&other.labels))])),
                    ..NetworkPolicySpec::default()
                },
            ),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn workload(name: &str, app: &str) -> Workload {
        Workload {
            id: format!("projects/shop/services/deployment/{name}"),
            labels: BTreeMap::from([("app".to_owned(), app.to_owned())]),
            ..Workload::default()
        }
    }

    fn object(value: Value) -> NetworkPolicy {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_isolate_preset_blocks_the_internet_until_a_rule_admits_an_ip_block() {
        let workloads = [workload("db", "db")];
        let isolate = presets("shop", &workloads[0], &workloads)
            .into_iter()
            .find(|p| p.kind == "isolate")
            .unwrap();
        let open = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "db-from-internet", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "db"}},
                "ingress": [{"from": [{"ipBlock": {"cidr": "0.0.0.0/0"}}], "ports": [{"port": 5432}]}]}
        }));
        let blocked = |policies: &[NetworkPolicy]| {
            blocks_internet(
                Input {
                    namespace: "shop",
                    workloads: &workloads,
                    policies,
                    connections: &[],
                    namespaces: &[],
                },
                &workloads[0].id,
            )
        };
        let isolated = [object(serde_json::to_value(isolate.object).unwrap())];
        assert_eq!(blocked(&isolated).map(|p| p.len()), Some(1));
        assert_eq!(blocked(&[isolated[0].clone(), open]), None);
        assert_eq!(blocked(&[]), None);
    }

    #[test]
    fn the_egress_limit_says_its_ranges_only_for_the_pods_it_selects() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let limit = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "web-egress-limit", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "web"}}, "policyTypes": ["Egress"],
                "egress": [{"to": [{"ipBlock": {"cidr": "10.0.0.0/8"}},
                    {"ipBlock": {"cidr": "203.0.113.7/32"}}]}]}
        }));
        let r = reachability(Input {
            namespace: "shop",
            workloads: &workloads,
            policies: &[limit],
            connections: &[],
            namespaces: &[],
        });
        assert_eq!(
            r.services[0].egress_limit,
            Some(vec!["10.0.0.0/8".to_owned(), "203.0.113.7/32".to_owned()])
        );
        assert_eq!(r.services[1].egress_limit, None);
    }

    #[test]
    fn the_isolate_preset_keeps_the_project_and_dns_reachable() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let preset = presets("shop", &workloads[1], &workloads)
            .into_iter()
            .find(|p| p.kind == "isolate")
            .unwrap();
        let r = reachability(Input {
            namespace: "shop",
            workloads: &workloads,
            policies: &[object(serde_json::to_value(preset.object).unwrap())],
            connections: &[(workloads[0].id.clone(), workloads[1].id.clone())],
            namespaces: &[],
        });
        let api = &r.services[1];
        assert_eq!(r.connections[0].access, Access::Allowed);
        assert_eq!(api.to_dns, Access::Allowed);
        assert_eq!(api.to_outside, Access::Blocked);
        assert_eq!(api.from_ingress_controller, Access::Blocked);
        assert_eq!(api.from_other_namespaces, Access::Blocked);
    }

    #[test]
    fn the_ingress_preset_admits_traefik_where_k3s_or_the_platform_runs_it() {
        let workloads = [workload("web", "web")];
        let preset = |kind: &str| {
            let found = presets("shop", &workloads[0], &workloads)
                .into_iter()
                .find(|p| p.kind == kind)
                .unwrap();
            object(serde_json::to_value(found.object).unwrap())
        };
        let from_traefik = |policies: &[NetworkPolicy]| {
            reachability(input(&workloads, policies, &[])).services[0].from_ingress_controller
        };
        let isolate = preset("isolate");
        assert_eq!(
            from_traefik(&[isolate.clone(), preset("allow-from-ingress-controller")]),
            Access::Allowed
        );
        let kube_system_only = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "web-from-k3s-traefik", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "web"}}, "ingress": [{"from": [{
                "namespaceSelector": {"matchLabels": {"kubernetes.io/metadata.name": "kube-system"}},
                "podSelector": {"matchLabels": {"app.kubernetes.io/name": "traefik"}},
            }]}]}
        }));
        assert_eq!(from_traefik(&[isolate, kube_system_only]), Access::Limited);
    }

    fn input<'a>(
        workloads: &'a [Workload],
        policies: &'a [NetworkPolicy],
        connections: &'a [(String, String)],
    ) -> Input<'a> {
        Input {
            namespace: "shop",
            workloads,
            policies,
            connections,
            namespaces: &[],
        }
    }

    fn deny(name: &str, selector: &Value) -> NetworkPolicy {
        object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": name, "namespace": "shop"},
            "spec": {"podSelector": selector}
        }))
    }

    #[test]
    fn deleting_the_only_policy_of_a_service_lifts_its_isolation_and_opens_its_connections() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let connections = [(workloads[0].id.clone(), workloads[1].id.clone())];
        let policies = [
            deny("deny-api", &json!({"matchLabels": {"app": "api"}})),
            deny("deny-all", &json!({})),
        ];
        // Another policy still isolates both: deleting one opens nothing.
        let opened = opened_without(input(&workloads, &policies, &connections), "deny-api");
        assert_eq!(opened, Opened::default());
        // The only one left: both services accept everything again, and web reaches api.
        let opened = opened_without(input(&workloads, &policies[1..], &connections), "deny-all");
        assert_eq!(
            opened.ingress,
            vec![workloads[0].id.clone(), workloads[1].id.clone()]
        );
        assert_eq!(opened.egress, Vec::<String>::new());
        assert_eq!(opened.connections, connections.to_vec());
    }

    #[test]
    fn deleting_an_allow_rule_opens_nothing() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let connections = [(workloads[0].id.clone(), workloads[1].id.clone())];
        let allow = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "allow-web", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "api"}},
                "ingress": [{"from": [{"podSelector": {"matchLabels": {"app": "web"}}}]}]}
        }));
        let policies = [
            deny("deny-api", &json!({"matchLabels": {"app": "api"}})),
            allow,
        ];
        let opened = opened_without(input(&workloads, &policies, &connections), "allow-web");
        assert_eq!(opened, Opened::default());
    }

    #[test]
    fn the_project_policy_lets_node_port_and_load_balancer_traffic_in() {
        // kube-proxy forwards a node port and a load balancer address the same way, from
        // addresses outside the cluster's pods, so one check covers both.
        let workloads = [workload("db", "db")];
        let applied = [project_policy("shop")];
        assert_eq!(
            blocks_internet(input(&workloads, &applied, &[]), &workloads[0].id),
            None
        );
        let isolated = [deny("deny-db", &json!({"matchLabels": {"app": "db"}}))];
        assert!(blocks_internet(input(&workloads, &isolated, &[]), &workloads[0].id).is_some());
    }

    #[test]
    fn a_project_without_policies_is_one_finding_whose_plan_keeps_what_works() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let connections = [(workloads[0].id.clone(), workloads[1].id.clone())];
        let gap = unprotected(
            input(&workloads, &[], &connections),
            Exposed {
                routed: std::slice::from_ref(&workloads[0].id),
                published: std::slice::from_ref(&workloads[1].id),
            },
        )
        .unwrap();
        assert_eq!(gap.rule, NO_NETWORK_POLICY);
        assert_eq!(gap.severity, Severity::Advice);
        assert_eq!(gap.subject, ObjectReference::object("Namespace", "shop"));
        assert_eq!(gap.message.params["services"], "web,api");
        // Only other projects lose access: the internet, egress and the ingress controller stay.
        assert_eq!(gap.message.params["cuts"], "otherNamespaces");
        assert_eq!(gap.fix.kind, FixKind::Plan);
        let applied: Vec<NetworkPolicy> = serde_json::from_str(&gap.fix.params["objects"]).unwrap();
        assert_eq!(applied, [project_policy("shop")]);
        let r = reachability(input(&workloads, &applied, &connections));
        assert!(r.project_policy);
        assert_eq!(r.connections[0].access, Access::Allowed);
        assert!(r.services.iter().all(|s| s.ingress_isolated
            && s.from_ingress_controller == Access::Allowed
            && s.from_other_namespaces != Access::Allowed
            && s.to_outside == Access::Allowed));
        assert!(
            unprotected(
                input(&workloads, &applied, &connections),
                Exposed::default()
            )
            .is_none()
        );
    }

    #[test]
    fn a_policy_selecting_every_pod_leaves_nothing_to_report() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let policies = [deny("default-deny", &json!({}))];
        assert!(unprotected(input(&workloads, &policies, &[]), Exposed::default()).is_none());
    }

    #[test]
    fn a_policy_selecting_some_pods_names_only_the_others() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let policies = [deny("deny-web", &json!({"matchLabels": {"app": "web"}}))];
        let gap = unprotected(input(&workloads, &policies, &[]), Exposed::default()).unwrap();
        assert_eq!(gap.message.params["services"], "api");
        let objects: Vec<NetworkPolicy> = serde_json::from_str(&gap.fix.params["objects"]).unwrap();
        assert_eq!(objects, [project_policy("shop")]);
    }

    fn allow_from(name: &str, from: &Value) -> NetworkPolicy {
        object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": name, "namespace": "shop"},
            "spec": {"podSelector": {}, "policyTypes": ["Ingress"], "ingress": [{"from": from}]}
        }))
    }

    #[test]
    fn a_policy_that_lets_a_namespace_in_whole_is_listed() {
        let workloads = [workload("api", "api")];
        let policies = [
            project_policy("shop"),
            allow_from(
                "zeabur-allow-from-blog",
                &json!([{"namespaceSelector": {"matchLabels": {NAMESPACE_NAME_LABEL: "blog"}}}]),
            ),
            // Only some pods of the namespace, or only one port: not the whole namespace.
            allow_from(
                "some-pods",
                &json!([{"namespaceSelector": {"matchLabels": {NAMESPACE_NAME_LABEL: "wiki"}},
                    "podSelector": {"matchLabels": {"app": "x"}}}]),
            ),
            allow_from(
                "by-team",
                &json!([{"namespaceSelector": {"matchLabels": {"team": "a"}}}]),
            ),
        ];
        let r = reachability(input(&workloads, &policies, &[]));
        assert!(r.project_policy);
        assert_eq!(
            r.allowed_namespaces,
            [AllowedNamespace {
                namespace: "blog".to_owned(),
                policy: "zeabur-allow-from-blog".to_owned(),
            }]
        );
    }

    #[test]
    fn an_egress_only_policy_does_not_protect_a_service() {
        let workloads = [workload("api", "api")];
        let policies = [object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "egress", "namespace": "shop"},
            "spec": {"podSelector": {}, "policyTypes": ["Egress"]}
        }))];
        let gap = unprotected(input(&workloads, &policies, &[]), Exposed::default()).unwrap();
        assert_eq!(gap.message.params["services"], "api");
    }

    #[test]
    fn no_workloads_no_finding() {
        assert!(unprotected(input(&[], &[], &[]), Exposed::default()).is_none());
    }

    #[test]
    fn a_namespace_selector_on_an_unknown_label_is_limited() {
        let workloads = [workload("api", "api")];
        let policy = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "team", "namespace": "shop"},
            "spec": {"podSelector": {}, "ingress": [{"from": [
                {"namespaceSelector": {"matchLabels": {"team": "payments"}}}
            ]}]}
        }));
        let r = reachability(Input {
            namespace: "shop",
            workloads: &workloads,
            policies: &[policy],
            connections: &[],
            namespaces: &[],
        });
        assert_eq!(r.services[0].from_other_namespaces, Access::Limited);
    }

    fn allow(name: &str, to: &str, from: &str, ports: Option<Value>) -> NetworkPolicy {
        let mut rule = json!({"from": [{"podSelector": {"matchLabels": {"app": from}}}]});
        if let Some(ports) = ports {
            rule["ports"] = ports;
        }
        object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": name, "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": to}}, "ingress": [rule]}
        }))
    }

    /// `via` of each peer of the service `of`, by the peer's name.
    fn via_of(r: &Reachability, of: usize) -> Vec<(&str, Access, Vec<&str>)> {
        r.services[of]
            .from_services
            .iter()
            .map(|p| {
                (
                    p.service.rsplit('/').next().unwrap(),
                    p.access,
                    p.via.iter().map(String::as_str).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn without_policies_no_peer_names_one() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let r = reachability(input(&workloads, &[], &[]));
        assert_eq!(via_of(&r, 1), [("web", Access::Allowed, vec![])]);
    }

    #[test]
    fn a_peer_names_the_policies_that_admit_it_or_all_that_block_it() {
        let workloads = [
            workload("web", "web"),
            workload("worker", "worker"),
            workload("cron", "cron"),
            workload("api", "api"),
        ];
        let policies = [
            deny("deny-api", &json!({"matchLabels": {"app": "api"}})),
            allow("allow-web", "api", "web", None),
            allow(
                "allow-worker",
                "api",
                "worker",
                Some(json!([{"port": 8080}])),
            ),
        ];
        let r = reachability(input(&workloads, &policies, &[]));
        assert_eq!(
            via_of(&r, 3),
            [
                ("web", Access::Allowed, vec!["allow-web"]),
                ("worker", Access::Limited, vec!["allow-worker"]),
                (
                    "cron",
                    Access::Blocked,
                    vec!["allow-web", "allow-worker", "deny-api"]
                ),
            ]
        );
    }

    #[test]
    fn a_peer_blocked_on_its_way_out_names_only_its_own_egress_policy() {
        let workloads = [workload("web", "web"), workload("api", "api")];
        let egress = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "web-out", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "web"}}, "policyTypes": ["Egress"],
                "egress": [{"to": [{"podSelector": {"matchLabels": {"app": "db"}}}]}]}
        }));
        let policies = [egress, allow("allow-web", "api", "web", None)];
        let r = reachability(input(&workloads, &policies, &[]));
        assert_eq!(via_of(&r, 1), [("web", Access::Blocked, vec!["web-out"])]);
        // Nothing isolates api's way out or web's way in.
        assert_eq!(via_of(&r, 0), [("api", Access::Allowed, vec![])]);
    }

    fn namespace(name: &str, labels: &[(&str, &str)]) -> Namespace {
        serde_json::from_value(json!({
            "apiVersion": "v1", "kind": "Namespace",
            "metadata": {"name": name, "labels": labels.iter().copied().collect::<BTreeMap<_, _>>()}
        }))
        .unwrap()
    }

    /// An `api` workload behind a Service port that sends traffic to `target`.
    fn api(target: PortRef, container_ports: &[(Option<&str>, i32)]) -> Workload {
        Workload {
            container_ports: container_ports
                .iter()
                .map(|(name, number)| ContainerPort {
                    name: name.map(str::to_owned),
                    number: *number,
                    protocol: "TCP".to_owned(),
                })
                .collect(),
            service_targets: vec![ServiceTarget {
                target,
                protocol: "TCP".to_owned(),
            }],
            ..workload("api", "api")
        }
    }

    fn ingress_from_web(ports: &Value) -> NetworkPolicy {
        object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "api-in", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "api"}}, "policyTypes": ["Ingress"],
                "ingress": [{"from": [{"podSelector": {"matchLabels": {"app": "web"}}}], "ports": ports}]}
        }))
    }

    /// The connection from web to `api` under `policy`.
    fn web_to(api: Workload, policy: NetworkPolicy) -> Access {
        let workloads = [workload("web", "web"), api];
        let connections = [(workloads[0].id.clone(), workloads[1].id.clone())];
        reachability(input(&workloads, &[policy], &connections)).connections[0].access
    }

    fn from_traefik(policy: &NetworkPolicy, namespaces: &[Namespace]) -> Access {
        let workloads = [workload("api", "api")];
        reachability(Input {
            namespaces,
            ..input(&workloads, std::slice::from_ref(policy), &[])
        })
        .services[0]
            .from_ingress_controller
    }

    #[test]
    fn a_namespace_selector_on_a_custom_label_matches_the_labels_read() {
        let policy = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "api-in", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "api"}}, "policyTypes": ["Ingress"],
                "ingress": [{"from": [{"namespaceSelector": {"matchLabels": {"team": "edge"}}}]}]}
        }));
        // Traefik may run in `kube-system` or `traefik`; the answer is definite when the labels
        // of both agree.
        let labelled = [
            namespace("kube-system", &[("team", "edge")]),
            namespace("traefik", &[("team", "edge")]),
        ];
        let unlabelled = [namespace("kube-system", &[]), namespace("traefik", &[])];
        assert_eq!(from_traefik(&policy, &labelled), Access::Allowed);
        assert_eq!(from_traefik(&policy, &unlabelled), Access::Blocked);
        // Not read: the label cannot be decided.
        assert_eq!(from_traefik(&policy, &[]), Access::Limited);
    }

    #[test]
    fn a_namespace_selector_with_match_expressions_reads_the_labels_too() {
        let policy = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "api-in", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "api"}}, "policyTypes": ["Ingress"],
                "ingress": [{"from": [{"namespaceSelector": {"matchExpressions": [
                    {"key": "tier", "operator": "In", "values": ["system", "edge"]}]}}]}]}
        }));
        let namespaces = [
            namespace("kube-system", &[("tier", "system")]),
            namespace("traefik", &[("tier", "other")]),
        ];
        // One of the two places Traefik may run is admitted, the other is not.
        assert_eq!(from_traefik(&policy, &namespaces), Access::Limited);
        let both = [
            namespace("kube-system", &[("tier", "edge")]),
            namespace("traefik", &[("tier", "system")]),
        ];
        assert_eq!(from_traefik(&policy, &both), Access::Allowed);
    }

    #[test]
    fn a_named_port_matches_the_container_port_of_that_name() {
        let by_name = json!([{"port": "http"}]);
        let open = api(PortRef::Number(8080), &[(Some("http"), 8080)]);
        assert_eq!(web_to(open, ingress_from_web(&by_name)), Access::Allowed);
        // The name is on another port: the policy does not admit 8080.
        let other = api(PortRef::Number(8080), &[(Some("http"), 9090)]);
        assert_eq!(web_to(other, ingress_from_web(&by_name)), Access::Blocked);
    }

    #[test]
    fn a_service_target_port_by_name_resolves_through_the_container_ports() {
        let service = api(PortRef::Name("web".to_owned()), &[(Some("web"), 3000)]);
        assert_eq!(
            web_to(service.clone(), ingress_from_web(&json!([{"port": 3000}]))),
            Access::Allowed
        );
        assert_eq!(
            web_to(service, ingress_from_web(&json!([{"port": 80}]))),
            Access::Blocked
        );
        // No container port of that name: the port is not known.
        let unresolved = api(PortRef::Name("web".to_owned()), &[]);
        assert_eq!(
            web_to(unresolved, ingress_from_web(&json!([{"port": 3000}]))),
            Access::Limited
        );
    }

    #[test]
    fn an_end_port_admits_the_range_and_not_the_ports_outside_it() {
        let range = ingress_from_web(&json!([{"port": 8000, "endPort": 8100}]));
        assert_eq!(
            web_to(api(PortRef::Number(8080), &[]), range.clone()),
            Access::Allowed
        );
        assert_eq!(
            web_to(api(PortRef::Number(8101), &[]), range),
            Access::Blocked
        );
    }

    #[test]
    fn the_policy_sees_the_target_port_not_the_service_port() {
        // The Service listens on 80 and sends to 8080: the policy lists the pod's port.
        let policy = ingress_from_web(&json!([{"port": 8080}]));
        assert_eq!(
            web_to(api(PortRef::Number(8080), &[]), policy.clone()),
            Access::Allowed
        );
        assert_eq!(
            web_to(api(PortRef::Number(80), &[]), policy),
            Access::Blocked
        );
    }

    #[test]
    fn the_protocol_defaults_to_tcp() {
        let udp = json!([{"port": 8080, "protocol": "UDP"}]);
        assert_eq!(
            web_to(api(PortRef::Number(8080), &[]), ingress_from_web(&udp)),
            Access::Blocked
        );
    }

    #[test]
    fn a_service_with_several_ports_is_limited_when_the_policy_admits_some() {
        let mut service = api(PortRef::Number(8080), &[]);
        service.service_targets.push(ServiceTarget {
            target: PortRef::Number(9090),
            protocol: "TCP".to_owned(),
        });
        assert_eq!(
            web_to(service.clone(), ingress_from_web(&json!([{"port": 8080}]))),
            Access::Limited
        );
        // Two rules, one port each, add up.
        let policy = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "api-in", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "api"}}, "policyTypes": ["Ingress"],
                "ingress": [
                    {"ports": [{"port": 8080}]},
                    {"ports": [{"port": 9090}]}]}
        }));
        assert_eq!(web_to(service, policy), Access::Allowed);
    }

    #[test]
    fn ports_of_a_callee_no_service_selects_stay_limited() {
        let policy = ingress_from_web(&json!([{"port": 8080}]));
        assert_eq!(web_to(workload("api", "api"), policy), Access::Limited);
    }

    /// `api` behind Service ports 80 and 443.
    fn api_on_two_ports() -> Workload {
        Workload {
            service_targets: [80, 443]
                .map(|n| ServiceTarget {
                    target: PortRef::Number(n),
                    protocol: "TCP".to_owned(),
                })
                .to_vec(),
            ..workload("api", "api")
        }
    }

    fn port(n: i32) -> Value {
        json!([{"port": n}])
    }

    #[test]
    fn two_ingress_policies_on_different_ports_add_up() {
        let mut second = ingress_from_web(&port(443));
        second.metadata.name = Some("api-in-tls".to_owned());
        let workloads = [workload("web", "web"), api_on_two_ports()];
        let connections = [(workloads[0].id.clone(), workloads[1].id.clone())];
        let r = reachability(input(
            &workloads,
            &[ingress_from_web(&port(80)), second],
            &connections,
        ));
        assert_eq!(r.connections[0].access, Access::Allowed);
    }

    #[test]
    fn egress_and_ingress_on_different_ports_block_the_connection_at_both() {
        let egress = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "web-out", "namespace": "shop"},
            "spec": {"podSelector": {"matchLabels": {"app": "web"}}, "policyTypes": ["Egress"],
                "egress": [{"to": [{"podSelector": {"matchLabels": {"app": "api"}}}], "ports": [{"port": 80}]}]}
        }));
        let workloads = [workload("web", "web"), api_on_two_ports()];
        let connections = [(workloads[0].id.clone(), workloads[1].id.clone())];
        let r = reachability(input(
            &workloads,
            &[egress, ingress_from_web(&port(443))],
            &connections,
        ));
        assert_eq!(r.connections[0].access, Access::Blocked);
        assert_eq!(r.connections[0].blocked_at, ["egress", "ingress"]);
        assert_eq!(r.services[1].from_services[0].via, ["api-in", "web-out"]);
        assert_eq!(gaps("shop", &r, &workloads).len(), 1);
    }

    #[test]
    fn warn_only_when_policy_blocks_the_standard_dns_path() {
        let workloads = [workload("web", "web")];
        let policy = object(
            json!({"apiVersion":"networking.k8s.io/v1","kind":"NetworkPolicy","metadata":{"name":"deny","namespace":"shop"},"spec":{"podSelector":{},"policyTypes":["Egress"]}}),
        );
        let mut r = reachability(input(&workloads, &[policy], &[]));
        assert_eq!(dns_gaps(&r)[0].rule, "dns-egress");
        for access in [Access::Limited, Access::Allowed] {
            r.services[0].to_dns = access;
            assert_eq!(dns_gaps(&r), []);
        }
    }

    fn dns_egress(ports: &Value) -> Access {
        let policy = object(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
            "metadata": {"name": "web-dns", "namespace": "shop"},
            "spec": {"podSelector": {}, "policyTypes": ["Egress"],
                "egress": [{"ports": ports}]}
        }));
        let workloads = [workload("web", "web")];
        reachability(input(&workloads, &[policy], &[])).services[0].to_dns
    }

    #[test]
    fn dns_needs_port_53_on_udp_and_tcp() {
        assert_eq!(
            dns_egress(&json!([{"port": 53, "protocol": "UDP"}, {"port": 53}])),
            Access::Allowed
        );
        assert_eq!(
            dns_egress(&json!([{"port": 53, "protocol": "UDP"}])),
            Access::Limited
        );
        assert_eq!(
            dns_egress(&json!([{"port": 53, "protocol": "SCTP"}])),
            Access::Blocked
        );
        assert_eq!(
            dns_egress(&json!([{"port": "dns", "protocol": "UDP"}, {"port": "dns-tcp"}])),
            Access::Allowed
        );
    }
}
