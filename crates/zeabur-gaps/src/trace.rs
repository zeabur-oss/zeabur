//! The way traffic travels to a service, hop by hop: for each domain an Ingress or `HTTPRoute`
//! routes to it, and for the private address of each of its Services.
//!
//! A domain's hops, in the order a request takes them:
//!
//! 1. **DNS.** The domain resolves, looked up from where Zeabur runs. A name that does not resolve
//!    there is unknown, not failed: split-horizon DNS and resolvers that cannot reach the public
//!    internet answer differently from the browsers that use the domain.
//! 2. **Address.** A working alias chain contains the displayed CNAME target, or an address matches
//!    one of the displayed records. The admin's records override the Ingress status [k8s-ingress].
//!    A CDN can hide both, so a mismatch is inconclusive.
//! 3. **Controller.** The controller of the Ingress's class has a ready replica (see
//!    [`crate::Causes`]); an `ingressClassName` no IngressClass has fails.
//! 4. **Certificate.** For a host `spec.tls` lists or covers with a wildcard: cert-manager's
//!    `Certificate` for its `secretName` is `Ready` [cert-manager-certificate]; one still being
//!    issued is unknown, not failed. Without such a `Certificate`, the Secret is not checked
//!    further, and a missing one is unknown too: the controller then serves its default
//!    certificate, which may be a valid wildcard Zeabur cannot read.
//! 5. **Route.** An Ingress is taken up once its controller writes an address into its status; an
//!    `HTTPRoute` once a Gateway sets `Accepted` (and `ResolvedRefs` is not `False`) for its
//!    present generation [gateway-route-status]. Ingress controllers that never write status leave
//!    this unknown.
//! 6. **Service.** The Service the route names exists, has the port it names, and selects this
//!    service's pods [k8s-service].
//! 7. **Target port.** The Service's `targetPort` is a port of the containers, as the diagnosis
//!    reads it. A number that no container declares is unknown, not failed.
//! 8. **Ready.** At least one pod is ready; a Service sends only to ready pods.
//!
//! A domain with a host also gets a [`DomainCheck`]: the address its DNS should point to, whether
//! it does, and its certificate, for a page that says what to set up rather than which hop failed.
//!
//! The private address `<service>.<namespace>.svc.cluster.local` has the last three. Whether the
//! program listens on all interfaces rather than `127.0.0.1` is not traced: it can only be seen
//! from inside the container.
//!
//! [k8s-ingress]: https://kubernetes.io/docs/reference/kubernetes-api/service-resources/ingress-v1/#IngressStatus
//! [cert-manager-certificate]: https://cert-manager.io/docs/usage/certificate/
//! [gateway-route-status]: https://gateway-api.sigs.k8s.io/reference/spec/#routeconditiontype
//! [k8s-service]: https://kubernetes.io/docs/concepts/services-networking/service/

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{Service as KubeService, ServicePort};
use k8s_openapi::api::networking::v1::{Ingress, IngressServiceBackend};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde::Deserialize;
use zeabur_graph::Snapshot;
use zeabur_model::http_route::HttpRoute;
use zeabur_model::readiness::{self, Condition, GenericStatus, Readiness};
use zeabur_model::{
    AddressKind, AddressState, CertificateCheck, Diagnosis, DiagnosisKind, DiagnosisReason,
    DiagnosisSeverity, DnsRecord, DnsState, DomainCheck, DomainSetup, Evidence, Health, Hop,
    HopStatus, HopStep, HttpRouteExt, Message, ObjectReference, RouteTrace, Service, is_sslip,
    reads_as_address, tls_entry,
};

use crate::diagnose::fault::{diagnosis, unreachable};
use crate::diagnose::traffic::{TargetPort, declared, describe, target_of, target_port};
use crate::{Component, ComponentKind, IngressClassFact};

/// What looking up a name gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// Its addresses.
    Addresses(Vec<String>),
    /// A working CNAME chain and its final addresses.
    Aliased {
        /// Intermediate and final CNAME targets.
        aliases: Vec<String>,
        /// Only IP addresses, for display.
        addresses: Vec<String>,
    },
    /// The name has no address, with the resolver's words.
    NotFound(String),
    /// No answer in time, the lookup failed, or it was not made.
    Unknown,
}

impl Resolved {
    const fn ips(&self) -> Option<&Vec<String>> {
        match self {
            Self::Addresses(ips) | Self::Aliased { addresses: ips, .. } if !ips.is_empty() => {
                Some(ips)
            }
            Self::Addresses(_) | Self::Aliased { .. } | Self::NotFound(_) | Self::Unknown => None,
        }
    }

    /// Compare a working answer with the configured records. Separate lookups of
    /// the same load-balanced hostname need not return overlapping addresses.
    #[must_use]
    pub fn check(
        answer: Option<&Self>,
        records: &[DnsRecord],
        wanted: &BTreeSet<String>,
    ) -> (DnsState, Vec<String>) {
        // These are application states, not DNS response codes. Missing means the
        // resolver answered that there is no address; a lookup that failed is
        // Unknown, since it says nothing about the record.
        let Some(ips) = answer.and_then(Self::ips) else {
            return (
                if matches!(answer, Some(Self::NotFound(_))) {
                    DnsState::Missing
                } else {
                    DnsState::Unknown
                },
                Vec::new(),
            );
        };
        // RFC 1034 §§3.1, 3.6.2: compare the configured name with each
        // target along the actual CNAME path. Normalize the optional root
        // dot and ignore ASCII case per RFC 4343 §3. A suffix alone is
        // insufficient: the entire target name must match.
        let alias = matches!(answer, Some(Self::Aliased { aliases, .. }) if records.iter()
            .filter(|r| r.kind.eq_ignore_ascii_case("CNAME"))
            .filter_map(DnsRecord::host)
            .any(|host| aliases.iter().any(|a| a.trim_end_matches('.').eq_ignore_ascii_case(&host))));
        // RFC 7871 §1 describes why a name can yield different addresses.
        // Zeabur accepts either a matching path or any shared IP, including
        // different names on the same address. This is a routing hint, not
        // an RFC definition of equivalence or proof of HTTP origin identity
        // (RFC 9110 §4.3.3). Without either match or comparison addresses,
        // we cannot conclude that the domain points elsewhere.
        let state = if alias || ips.iter().any(|ip| wanted.contains(ip)) {
            DnsState::PointsHere
        } else if wanted.is_empty() {
            DnsState::Unknown
        } else {
            DnsState::Elsewhere
        };
        (state, ips.clone())
    }
}

/// cert-manager's `Certificates` of the namespace, as far as they were read.
#[derive(Debug, Clone, Copy)]
pub enum Certificates<'a> {
    /// Listed.
    Listed(&'a [Certificate]),
    /// cert-manager is not installed.
    NotInstalled,
    /// The person may not list them.
    Unreadable,
}

/// What a trace reads besides the service.
#[derive(Debug, Clone, Copy)]
pub struct TraceInput<'a> {
    /// The namespace as read.
    pub snapshot: &'a Snapshot,
    /// Its `HTTPRoutes`.
    pub http_routes: &'a [HttpRoute],
    /// The `IngressClasses`; `None` when they could not be listed.
    pub classes: Option<&'a [IngressClassFact]>,
    /// The cluster's components; `None` when their workloads could not be listed.
    pub components: Option<&'a [Component]>,
    /// The namespace's Certificates.
    pub certificates: Certificates<'a>,
    /// The namespace's ACME `Challenges`; empty when none is under way or they were not read.
    pub challenges: &'a [Challenge],
    /// The records the cluster's admin set for every domain; empty: they come from the Ingresses'
    /// status.
    pub public_records: &'a [DnsRecord],
    /// Whether the Services could be listed.
    pub services_readable: bool,
    /// Whether the Secrets could be listed.
    pub secrets_readable: bool,
}

/// The names a trace of `service` looks up: its domains, and the host names its records point
/// to (the admin's, else its Ingresses' status).
#[must_use]
pub fn names_to_resolve(input: &TraceInput<'_>, service: &Service) -> Vec<String> {
    let targets = targets(service);
    let mut out = BTreeSet::new();
    for ingress in &input.snapshot.ingresses {
        let routes = ingress_routes(ingress, &targets);
        if routes.is_empty() {
            continue;
        }
        out.extend(
            routes
                .into_iter()
                .filter_map(|r| r.host)
                .filter(|h| !h.contains('*')),
        );
        out.extend(
            records_for(input, ingress)
                .iter()
                .filter_map(DnsRecord::host),
        );
    }
    for route in input.http_routes {
        if route.local_services().any(|s| targets.contains(s)) {
            out.extend(
                route
                    .spec
                    .hostnames
                    .iter()
                    .flatten()
                    .filter(|h| !h.contains('*'))
                    .cloned(),
            );
        }
    }
    out.into_iter().collect()
}

/// The names a route to `service` may use: its Services', and its workload's for a backend whose
/// Service is missing.
fn targets(service: &Service) -> BTreeSet<&str> {
    service
        .endpoint_names
        .iter()
        .map(String::as_str)
        .chain([service.workload.name.as_str()])
        .collect()
}

/// One host of an Ingress and the backend it sends to.
struct IngressRoute<'a> {
    host: Option<String>,
    backend: &'a IngressServiceBackend,
    field: String,
}

fn ingress_routes<'a>(ingress: &'a Ingress, targets: &BTreeSet<&str>) -> Vec<IngressRoute<'a>> {
    let Some(spec) = ingress.spec.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // By port too: each port of one Service can be wrong on its own.
    let mut seen = Vec::new();
    let mut new = |host: Option<&String>, backend: &'a IngressServiceBackend| {
        let key = (host.cloned(), backend);
        let new = !seen.contains(&key);
        if new {
            seen.push(key);
        }
        new
    };
    for (index, rule) in spec.rules.iter().flatten().enumerate() {
        for (path, entry) in rule.http.iter().flat_map(|h| h.paths.iter().enumerate()) {
            let Some(backend) = entry.backend.service.as_ref() else {
                continue;
            };
            if targets.contains(backend.name.as_str()) && new(rule.host.as_ref(), backend) {
                out.push(IngressRoute {
                    host: rule.host.clone(),
                    backend,
                    field: format!("spec.rules[{index}].http.paths[{path}].backend.service"),
                });
            }
        }
    }
    if let Some(backend) = spec
        .default_backend
        .as_ref()
        .and_then(|b| b.service.as_ref())
        && targets.contains(backend.name.as_str())
        && new(None, backend)
    {
        out.push(IngressRoute {
            host: None,
            backend,
            field: "spec.defaultBackend.service".to_owned(),
        });
    }
    out
}

fn load_balancer(ingress: &Ingress) -> Vec<String> {
    ingress
        .status
        .as_ref()
        .and_then(|s| s.load_balancer.as_ref())
        .and_then(|lb| lb.ingress.as_ref())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ip.clone().or_else(|| entry.hostname.clone()))
        .collect()
}

fn class_of(ingress: &Ingress) -> Option<String> {
    ingress
        .spec
        .as_ref()
        .and_then(|s| s.ingress_class_name.clone())
        .or_else(|| {
            ingress
                .metadata
                .annotations
                .as_ref()?
                .get("kubernetes.io/ingress.class")
                .cloned()
        })
}

/// The addresses a domain of `ingress` should point to: its own status, or, until its controller
/// writes one, the status of the namespace's other Ingresses of the same class.
fn entry(input: &TraceInput<'_>, ingress: &Ingress) -> Vec<String> {
    let own = load_balancer(ingress);
    if !own.is_empty() {
        return own;
    }
    let class = class_of(ingress);
    let out: BTreeSet<String> = input
        .snapshot
        .ingresses
        .iter()
        .filter(|other| class_of(other) == class)
        .flat_map(load_balancer)
        .collect();
    out.into_iter().collect()
}

/// The records a domain not added yet should have: `public` when the cluster's admin set them,
/// else made from the addresses the namespace's Ingresses are served on.
#[must_use]
pub fn ingress_records(snapshot: &Snapshot, public: &[DnsRecord]) -> Vec<DnsRecord> {
    if !public.is_empty() {
        return public.to_vec();
    }
    let addresses: Vec<String> = snapshot
        .ingresses
        .iter()
        .flat_map(load_balancer)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    DnsRecord::for_addresses(&addresses)
}

/// Zeabur policy: admin overrides replace the entire Ingress-derived set.
/// The status check and UI must consume the same records. DNS RFCs define
/// how to interpret them, not which Kubernetes configuration takes priority.
fn records_for(input: &TraceInput<'_>, ingress: &Ingress) -> Vec<DnsRecord> {
    if input.public_records.is_empty() {
        DnsRecord::for_addresses(&entry(input, ingress))
    } else {
        input.public_records.to_vec()
    }
}

/// The addresses of `records`: their A and AAAA values, and the addresses their host name
/// values resolved to.
#[must_use]
pub fn public_addresses(
    records: &[DnsRecord],
    resolved: &BTreeMap<String, Resolved>,
) -> BTreeSet<String> {
    // RFC 1035 §3.4.1 and RFC 3596 §2.2 define the address values.
    // Flatten direct addresses and resolved host targets into a set so
    // answer order and duplicates cannot affect the overlap test.
    let mut out = BTreeSet::new();
    for record in records {
        out.extend(record.address());
        if let Some(more) = record
            .host()
            .and_then(|h| resolved.get(&h))
            .and_then(Resolved::ips)
        {
            out.extend(more.iter().cloned());
        }
    }
    out
}

/// What setting up `host` needs, for a host that is not a wildcard.
fn domain_check(
    input: &TraceInput<'_>,
    ingress: &Ingress,
    host: &str,
    certificate: Option<&CertificateCheck>,
) -> Option<DomainCheck> {
    if host.contains('*') {
        return None;
    }
    let dns = DnsState::Unknown;
    Some(DomainCheck {
        records: records_for(input, ingress),
        dns,
        resolved: Vec::new(),
        certificate: certificate.cloned(),
        setup: DomainSetup::of(dns, certificate.map(|c| c.health)),
        shared: is_sslip(host),
        read_as_address: reads_as_address(host),
    })
}

fn hop(step: HopStep, status: HopStatus, variant: &str) -> Hop {
    Hop {
        step,
        status,
        expected: None,
        saw: None,
        message: Message::new(&format!("trace.{}.{variant}", step_key(step))),
        evidence: Vec::new(),
        reason: None,
    }
}

const fn step_key(step: HopStep) -> &'static str {
    match step {
        HopStep::Dns => "dns",
        HopStep::Address => "address",
        HopStep::Controller => "controller",
        HopStep::Certificate => "certificate",
        HopStep::Route => "route",
        HopStep::Service => "service",
        HopStep::TargetPort => "targetPort",
        HopStep::Ready => "ready",
    }
}

trait HopExt {
    fn with(self, name: &str, value: impl Into<String>) -> Self;
    fn expected(self, value: impl Into<String>) -> Self;
    fn saw(self, value: impl Into<String>) -> Self;
    fn evidence(self, origin: impl Into<Evidence>) -> Self;
    fn because(self, reason: DiagnosisReason) -> Self;
}

impl HopExt for Hop {
    fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.message = self.message.with(name, value);
        self
    }
    fn expected(mut self, value: impl Into<String>) -> Self {
        self.expected = Some(value.into());
        self
    }
    fn saw(mut self, value: impl Into<String>) -> Self {
        self.saw = Some(value.into());
        self
    }
    fn evidence(mut self, origin: impl Into<Evidence>) -> Self {
        self.evidence.push(origin.into());
        self
    }
    fn because(mut self, reason: DiagnosisReason) -> Self {
        self.reason = Some(reason);
        self
    }
}

/// The ways to a service before its domains are looked up. A lookup can take seconds, and this
/// needs nothing of the project any more.
#[derive(Debug)]
pub struct Unresolved(Vec<RouteTrace>);

/// Every way to `service`: its domains first, by route and host, then its private addresses.
#[must_use]
pub fn trace(input: &TraceInput<'_>, service: &Service) -> Unresolved {
    let targets = targets(service);
    let mut out = Vec::new();
    for ingress in &input.snapshot.ingresses {
        let name = ingress.metadata.name.as_deref().unwrap_or_default();
        for route in ingress_routes(ingress, &targets) {
            let host = route.host.clone();
            let certified = host.as_deref().and_then(|h| certificate(input, ingress, h));
            let domain = host
                .as_deref()
                .and_then(|h| domain_check(input, ingress, h, certified.as_ref().map(|(_, c)| c)));
            let lb = load_balancer(ingress);
            let mut hops = Vec::new();
            if domain.is_none() {
                hops.push(address(name, &lb, None));
            }
            hops.push(controller(input, ingress));
            hops.extend(certified.map(|(hop, _)| hop));
            hops.push(if lb.is_empty() {
                hop(HopStep::Route, HopStatus::Unknown, "noStatus").with("route", name)
            } else {
                hop(HopStep::Route, HopStatus::Ok, "ok")
                    .with("route", name)
                    .saw(lb.join(", "))
            });
            let origin = ObjectReference::field("Ingress", name, route.field.clone());
            let port = route.backend.port.as_ref().map(|p| {
                p.number
                    .map_or_else(|| p.name.clone().unwrap_or_default(), |n| n.to_string())
            });
            backend_hops(
                input,
                service,
                &route.backend.name,
                port.as_deref(),
                &origin,
                &mut hops,
            );
            let mut trace = finish(
                AddressKind::Domain,
                host.unwrap_or_else(|| "*".to_owned()),
                ObjectReference::object("Ingress", name),
                hops,
            );
            trace.domain = domain;
            out.push(trace);
        }
    }
    for route in input.http_routes {
        let backends: BTreeSet<(&str, Option<i32>)> = route
            .local_service_ports()
            .filter(|(service, _)| targets.contains(service))
            .collect();
        if backends.is_empty() {
            continue;
        }
        let name = route.route_name().to_owned();
        let hostnames = route.spec.hostnames.as_deref().unwrap_or_default();
        let hosts: Vec<Option<String>> = if hostnames.is_empty() {
            vec![None]
        } else {
            hostnames.iter().cloned().map(Some).collect()
        };
        for host in hosts {
            for &(backend, port) in &backends {
                let mut hops = vec![accepted(route)];
                let origin = ObjectReference::field("HTTPRoute", &name, "spec.rules".to_owned());
                let port = port.map(|port| port.to_string());
                backend_hops(input, service, backend, port.as_deref(), &origin, &mut hops);
                out.push(finish(
                    AddressKind::Domain,
                    host.clone().unwrap_or_else(|| "*".to_owned()),
                    ObjectReference::object("HTTPRoute", &name),
                    hops,
                ));
            }
        }
    }
    for endpoint in &service.endpoint_names {
        let mut hops = Vec::new();
        let origin = ObjectReference::object("Service", endpoint);
        backend_hops(input, service, endpoint, None, &origin, &mut hops);
        out.push(finish(
            AddressKind::Private,
            format!("{endpoint}.{}.svc.cluster.local", input.snapshot.namespace),
            origin,
            hops,
        ));
    }
    Unresolved(out)
}

impl Unresolved {
    /// The ways to `service`, now that the names in [`names_to_resolve`] are `resolved`.
    #[must_use]
    pub fn conclude(
        self,
        service: &Service,
        resolved: &BTreeMap<String, Resolved>,
    ) -> Vec<RouteTrace> {
        let Self(mut traces) = self;
        for trace in &mut traces {
            if trace.kind == AddressKind::Domain && !trace.address.contains('*') {
                look_up(trace, resolved);
            }
            trace.status = status_of(&trace.hops);
        }
        conclude(&mut traces, service);
        traces
    }
}

/// Puts what the lookup of its domain says before the other hops of `trace`.
fn look_up(trace: &mut RouteTrace, resolved: &BTreeMap<String, Resolved>) {
    let answer = resolved.get(&trace.address);
    let mut first = vec![dns(answer, &trace.address)];
    if let Some(domain) = &mut trace.domain {
        let wanted = public_addresses(&domain.records, resolved);
        (domain.dns, domain.resolved) = Resolved::check(answer, &domain.records, &wanted);
        let certificate = domain.certificate.as_ref().map(|c| c.health);
        domain.setup = DomainSetup::of(domain.dns, certificate);
        let records: Vec<String> = domain.records.iter().map(|r| r.value.clone()).collect();
        first.push(address(&trace.via.name, &records, Some(domain)));
    }
    trace.hops.splice(..0, first);
}

/// Says how each of `traces` stands. Of several ways of one domain through one route, the one with
/// a problem comes first, since it speaks for the domain.
fn conclude(traces: &mut [RouteTrace], service: &Service) {
    for trace in traces.iter_mut() {
        trace.state = state(trace, service);
        trace.health = trace.state.health();
        trace.problem = problem(trace, service);
    }
    let ways: Vec<_> = traces
        .iter()
        .map(|t| (t.address.clone(), t.via.clone()))
        .collect();
    traces.sort_by_key(|t| {
        let way = ways.iter().position(|w| w.0 == t.address && w.1 == t.via);
        let severity = t.problem.as_ref().map(|p| p.severity);
        (way, severity.is_none(), severity, t.status == HopStatus::Ok)
    });
}

/// How `trace` stands. While no replica is ready, that is what to say, unless a hop before it
/// failed.
fn state(trace: &RouteTrace, service: &Service) -> AddressState {
    let replicas = service.workload.replicas;
    match trace.first_failure().map(|hop| hop.step) {
        Some(HopStep::Ready) if !service.diagnoses.is_empty() => AddressState::WaitsForService,
        Some(HopStep::Ready) if replicas.is_some_and(|r| r.desired == 0) => AddressState::Stopped,
        Some(HopStep::Ready) | None if none_ready(service) => AddressState::NoReplica,
        _ => AddressState::of(trace.status, trace.domain.as_ref()),
    }
}

fn none_ready(service: &Service) -> bool {
    let replicas = service.workload.replicas;
    replicas.is_some_and(|r| r.desired > 0 && r.ready <= 0)
}

fn status_of(hops: &[Hop]) -> HopStatus {
    if hops.iter().any(|h| h.status == HopStatus::Failed) {
        HopStatus::Failed
    } else if hops.iter().any(|h| h.status == HopStatus::Unknown) {
        HopStatus::Unknown
    } else {
        HopStatus::Ok
    }
}

const fn finish(
    kind: AddressKind,
    address: String,
    via: ObjectReference,
    hops: Vec<Hop>,
) -> RouteTrace {
    RouteTrace {
        kind,
        address,
        via,
        hops,
        status: HopStatus::Unknown,
        state: AddressState::Unknown,
        health: Health::Idle,
        problem: None,
        domain: None,
    }
}

/// The DNS hop of a non-wildcard host.
fn dns(answer: Option<&Resolved>, host: &str) -> Hop {
    match answer {
        Some(answer) if let Some(addresses) = answer.ips() => {
            hop(HopStep::Dns, HopStatus::Ok, "ok")
                .with("host", host)
                .saw(addresses.join(", "))
        }
        Some(Resolved::NotFound(error)) => hop(HopStep::Dns, HopStatus::Unknown, "notFound")
            .with("host", host)
            .saw(error.clone()),
        _ => hop(HopStep::Dns, HopStatus::Unknown, "unknown").with("host", host),
    }
}

// Reuse the domain verdict for the trace. Rechecking only the IPs here
// would contradict a valid CNAME match when the edge rotates addresses.
fn address(name: &str, lb: &[String], domain: Option<&DomainCheck>) -> Hop {
    let evidence =
        ObjectReference::field("Ingress", name, "status.loadBalancer.ingress".to_owned());
    if lb.is_empty() {
        return hop(HopStep::Address, HopStatus::Unknown, "noStatus")
            .with("route", name)
            .evidence(evidence);
    }
    let Some(domain) = domain.filter(|d| !d.resolved.is_empty()) else {
        return hop(HopStep::Address, HopStatus::Unknown, "unresolved")
            .with("route", name)
            .expected(lb.join(", "))
            .evidence(evidence);
    };

    let base = |status, variant| {
        hop(HopStep::Address, status, variant)
            .with("route", name)
            .expected(lb.join(", "))
            .saw(domain.resolved.join(", "))
            .evidence(evidence.clone())
    };
    if domain.dns == DnsState::PointsHere {
        base(HopStatus::Ok, "ok")
    } else {
        base(HopStatus::Unknown, "elsewhere")
    }
}

fn controller(input: &TraceInput<'_>, ingress: &Ingress) -> Hop {
    let name = ingress.metadata.name.as_deref().unwrap_or_default();
    let class = class_of(ingress);
    let evidence = ObjectReference::field("Ingress", name, "spec.ingressClassName".to_owned());
    let controller_name = match (&class, input.classes) {
        (_, None) => {
            return hop(HopStep::Controller, HopStatus::Unknown, "classesUnreadable")
                .with("route", name);
        }
        (Some(class), Some(classes)) => match classes.iter().find(|c| &c.name == class) {
            Some(found) => Some(found.controller.clone()),
            None => {
                return hop(HopStep::Controller, HopStatus::Failed, "classMissing")
                    .because(DiagnosisReason::IngressClassMissing)
                    .with("route", name)
                    .with("class", class)
                    .expected(class.clone())
                    .saw(
                        classes
                            .iter()
                            .map(|c| c.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    )
                    .evidence(evidence);
            }
        },
        (None, Some(_)) => None,
    };
    let Some(components) = input.components else {
        return hop(HopStep::Controller, HopStatus::Unknown, "unreadable").with("route", name);
    };
    let serving: Vec<&Component> = components
        .iter()
        .filter(|c| c.kind == ComponentKind::IngressController)
        .filter(|c| {
            controller_name
                .as_ref()
                .is_none_or(|wanted| c.ingress_controllers.iter().any(|x| x == wanted))
        })
        .collect();
    if serving.is_empty() {
        return hop(HopStep::Controller, HopStatus::Unknown, "notRecognised")
            .with("route", name)
            .with("controller", controller_name.unwrap_or_default());
    }
    let ready = serving.iter().find(|c| !c.down());
    let Some(shown) = ready.copied().or_else(|| serving.first().copied()) else {
        return hop(HopStep::Controller, HopStatus::Unknown, "notRecognised").with("route", name);
    };
    let message = |status, variant| {
        hop(HopStep::Controller, status, variant)
            .with("route", name)
            .with("workload", &shown.workload.name)
            .with(
                "namespace",
                shown.workload.namespace.clone().unwrap_or_default(),
            )
            .expected("1")
            .saw(format!("{}/{}", shown.ready, shown.desired))
            .evidence(
                shown
                    .workload
                    .clone()
                    .with_field("status.readyReplicas".to_owned())
                    .with_value(shown.ready.to_string()),
            )
    };
    if ready.is_some() {
        message(HopStatus::Ok, "ok")
    } else {
        message(HopStatus::Failed, "down").because(DiagnosisReason::ControllerDown)
    }
}

const fn not_checked() -> CertificateCheck {
    CertificateCheck {
        health: Health::Idle,
        name: None,
        readiness: None,
        conditions: Vec::new(),
        reason: None,
        message: None,
        not_after: None,
        rate_limited: false,
    }
}

/// The fields of a cert-manager `cert-manager.io/v1` `Certificate` the trace reads. An object that
/// does not read reads as the default: no Secret, no conditions.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Certificate {
    metadata: ObjectMeta,
    spec: CertificateSpec,
    status: CertificateStatus,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CertificateSpec {
    secret_name: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CertificateStatus {
    #[serde(flatten)]
    generic: GenericStatus,
    not_after: Option<String>,
}

/// The fields of a cert-manager `acme.cert-manager.io/v1` `Challenge` the trace reads. An object
/// that does not read reads as the default: no DNS name, so no host.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Challenge {
    spec: ChallengeSpec,
    status: ChallengeStatus,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ChallengeSpec {
    dns_name: String,
    wildcard: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ChallengeStatus {
    state: String,
    reason: String,
}

impl Certificate {
    /// Whether its `Ready` condition is `True`.
    #[must_use]
    pub fn ready(&self) -> bool {
        status(self.condition("Ready")) == "True"
    }

    /// The condition `kind` about the certificate as it is now. One whose `observedGeneration` is
    /// not `metadata.generation` "is out of date with respect to the current state of the
    /// Certificate" [cert-manager-condition]; one without it is kept.
    ///
    /// [cert-manager-condition]: https://github.com/cert-manager/cert-manager/blob/v1.21.3/pkg/apis/certmanager/v1/types_certificate.go
    fn condition(&self, kind: &str) -> Option<&Condition> {
        self.status
            .generic
            .conditions
            .iter()
            .find(|c| c.type_ == kind)
            .filter(|c| {
                c.observed_generation.is_none() || c.observed_generation == self.metadata.generation
            })
    }

    /// Its kstatus readiness. cert-manager writes the generation on each condition and not on the
    /// status, so the one of `Ready` stands for it.
    fn readiness(&self) -> Readiness {
        let ready = self
            .status
            .generic
            .conditions
            .iter()
            .find(|c| c.type_ == "Ready");
        let status = GenericStatus {
            observed_generation: ready.and_then(|c| c.observed_generation),
            conditions: self.status.generic.conditions.clone(),
        };
        readiness::generic(&self.metadata, &status).readiness
    }
}

fn status(condition: Option<&Condition>) -> &str {
    condition.map_or("", |c| c.status.as_str())
}

fn reason_and_message(condition: Option<&Condition>) -> (String, String) {
    condition.map_or_else(Default::default, |c| {
        (
            c.reason.clone().unwrap_or_default(),
            c.message.clone().unwrap_or_default(),
        )
    })
}

/// The ACME challenge cert-manager runs for `host`, if one is under way. For a wildcard, `dnsName`
/// is "the non-wildcard domain, e.g., for `*.example.com`, it must be `example.com`" and `wildcard`
/// is set [cert-manager-challenge].
///
/// [cert-manager-challenge]: https://github.com/cert-manager/cert-manager/blob/v1.21.3/pkg/apis/acme/v1/types_challenge.go
fn challenge<'a>(input: &TraceInput<'a>, host: &str) -> Option<&'a Challenge> {
    let parent = host.split_once('.').map(|(_, parent)| parent);
    let of = |name: Option<&str>, wildcard: bool| {
        input
            .challenges
            .iter()
            .find(|c| c.spec.wildcard == wildcard && Some(c.spec.dns_name.as_str()) == name)
    };
    of(Some(host), false).or_else(|| of(parent, true))
}

/// The certificate hop of `host` and how its certificate stands, when `ingress` lists the host
/// for HTTPS.
///
/// cert-manager sets `Issuing` while it requests a certificate and `Ready` once one is valid; a
/// failed request leaves `Issuing` `False` with reason `Failed` until it retries
/// [cert-manager-conditions]. While it issues, the ACME `Challenge` for the host says what it
/// waits for, such as an HTTP-01 self check the domain does not pass yet.
///
/// [cert-manager-conditions]: https://cert-manager.io/docs/reference/api-docs/#cert-manager.io/v1.CertificateCondition
#[expect(
    clippy::too_many_lines,
    reason = "one hop, each state of cert-manager in turn"
)]
fn certificate(
    input: &TraceInput<'_>,
    ingress: &Ingress,
    host: &str,
) -> Option<(Hop, CertificateCheck)> {
    let name = ingress.metadata.name.as_deref().unwrap_or_default();
    let (index, tls) = tls_entry(ingress.spec.as_ref()?.tls.as_deref()?, host)?;
    let field = format!("spec.tls[{index}].secretName");
    let Some(secret) = tls.secret_name.as_deref() else {
        return Some((
            hop(
                HopStep::Certificate,
                HopStatus::Unknown,
                "defaultCertificate",
            )
            .with("host", host)
            .with("route", name)
            .evidence(ObjectReference::field("Ingress", name, field)),
            not_checked(),
        ));
    };
    let base = |status, variant| {
        hop(HopStep::Certificate, status, variant)
            .with("host", host)
            .with("route", name)
            .with("secret", secret)
    };
    if let Certificates::Listed(certificates) = input.certificates
        && let Some(certificate) = certificates
            .iter()
            .find(|c| c.spec.secret_name.as_deref() == Some(secret))
    {
        let certificate_name = certificate.metadata.name.as_deref().unwrap_or_default();
        let ready = certificate.condition("Ready");
        let issuing = certificate.condition("Issuing");
        let origin = ObjectReference::complete(
            "cert-manager.io/v1",
            "Certificate",
            Some(&input.snapshot.namespace),
            certificate_name,
        )
        .with_field("status.conditions[type=Ready]".to_owned());
        let not_after: Option<Timestamp> = certificate
            .status
            .not_after
            .as_deref()
            .and_then(|t| t.parse().ok());
        let readiness = certificate.readiness();
        let check = |health, reason: String, message: String| CertificateCheck {
            health,
            name: Some(certificate_name.to_owned()),
            readiness: Some(readiness),
            conditions: certificate.status.generic.conditions.clone(),
            reason: (!reason.is_empty()).then_some(reason),
            rate_limited: health == Health::Fail && CertificateCheck::says_rate_limited(&message),
            message: (!message.is_empty()).then_some(message),
            not_after,
        };
        let challenge = challenge(input, host);
        let challenged = challenge.is_some();
        let ChallengeStatus {
            state: challenge_state,
            reason: challenge_reason,
        } = challenge.cloned().unwrap_or_default().status;
        let challenge_failed = matches!(challenge_state.as_str(), "invalid" | "errored");
        let issuing_now = status(issuing) == "True";
        let (hop, check) = if status(ready) == "True" {
            (
                base(HopStatus::Ok, "ok")
                    .with("until", not_after.map_or_default(|t| t.to_string()))
                    .saw("True"),
                check(Health::Ok, String::new(), String::new()),
            )
        } else if issuing_now && challenge_failed {
            (
                base(HopStatus::Failed, "notReady")
                    .because(DiagnosisReason::CertificateNotReady)
                    .with("certificate", certificate_name)
                    .with("reason", &challenge_state)
                    .expected("True")
                    .saw(format!("{challenge_state}: {challenge_reason}")),
                check(Health::Fail, challenge_state, challenge_reason),
            )
        } else if issuing_now {
            let (reason, message) = if challenged {
                (challenge_state, challenge_reason)
            } else {
                reason_and_message(issuing)
            };
            (
                base(HopStatus::Unknown, "issuing").with("certificate", certificate_name),
                check(Health::Progress, reason, message),
            )
        } else if status(ready) == "False" {
            let source = if status(issuing) == "False" {
                issuing
            } else {
                ready
            };
            let (reason, message) = reason_and_message(source);
            (
                base(HopStatus::Failed, "notReady")
                    .because(DiagnosisReason::CertificateNotReady)
                    .with("certificate", certificate_name)
                    .with("reason", &reason)
                    .expected("True")
                    .saw(format!("False: {message}")),
                check(Health::Fail, reason, message),
            )
        } else {
            (
                base(HopStatus::Unknown, "pending").with("certificate", certificate_name),
                check(Health::Progress, String::new(), String::new()),
            )
        };
        return Some((hop.evidence(origin.with_value(status(ready))), check));
    }
    if !input.secrets_readable {
        return Some((base(HopStatus::Unknown, "unreadable"), not_checked()));
    }
    let present = input
        .snapshot
        .secrets
        .iter()
        .any(|s| s.metadata.name.as_deref() == Some(secret));
    Some(if present {
        (
            base(HopStatus::Unknown, "notChecked")
                .evidence(ObjectReference::object("Secret", secret)),
            not_checked(),
        )
    } else {
        (
            base(HopStatus::Unknown, "secretMissing")
                .expected(secret)
                .evidence(ObjectReference::field("Ingress", name, field)),
            not_checked(),
        )
    })
}

fn accepted(route: &HttpRoute) -> Hop {
    let name = route.route_name();
    let evidence = ObjectReference::field("HTTPRoute", name, "status.parents".to_owned());
    if let Some(refused) = route.refusal() {
        return hop(HopStep::Route, HopStatus::Failed, "notAccepted")
            .with("route", name)
            .with("condition", refused.r#type.as_str())
            .with("reason", refused.reason.as_deref().unwrap_or_default())
            .expected("True")
            .saw(format!(
                "False: {}",
                refused.message.as_deref().unwrap_or_default()
            ))
            .evidence(evidence);
    }
    if route.is_served() {
        hop(HopStep::Route, HopStatus::Ok, "accepted").with("route", name)
    } else {
        hop(HopStep::Route, HopStatus::Unknown, "noStatus")
            .with("route", name)
            .evidence(evidence)
    }
}

fn kube_service<'a>(input: &TraceInput<'a>, name: &str) -> Option<&'a KubeService> {
    input
        .snapshot
        .services
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(name))
}

/// The Service, target port and readiness hops of a route sending to `backend` (on `port`, when
/// the route names one).
fn backend_hops(
    input: &TraceInput<'_>,
    service: &Service,
    backend: &str,
    port: Option<&str>,
    via: &ObjectReference,
    hops: &mut Vec<Hop>,
) {
    let base = |status, variant| {
        hop(HopStep::Service, status, variant)
            .with("endpoint", backend)
            .with("service", &service.workload.name)
    };
    let object = kube_service(input, backend);
    let ports: Vec<_> = object
        .and_then(|s| s.spec.as_ref())
        .and_then(|s| s.ports.as_ref())
        .into_iter()
        .flatten()
        .collect();
    let selects = service.endpoint_names.iter().any(|n| n == backend);
    let chosen: Vec<_> = if !input.services_readable {
        hops.push(base(HopStatus::Unknown, "unreadable"));
        Vec::new()
    } else if object.is_none() {
        hops.push(
            base(HopStatus::Failed, "missing")
                .because(DiagnosisReason::NoService)
                .expected(backend)
                .evidence(via.clone()),
        );
        Vec::new()
    } else if let Some(wanted) = port.filter(|wanted| {
        !ports
            .iter()
            .any(|p| p.port.to_string() == *wanted || p.name.as_deref() == Some(*wanted))
    }) {
        hops.push(
            base(HopStatus::Failed, "portMissing")
                .because(DiagnosisReason::BackendPortMissing)
                .with("port", wanted)
                .expected(wanted)
                .saw(
                    ports
                        .iter()
                        .map(|p| p.port.to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                )
                .evidence(via.clone()),
        );
        Vec::new()
    } else if !selects {
        // The service's own diagnosis read every pod: it says whether the Service has any.
        let none = service.diagnoses.iter().any(|d| {
            d.reason == Some(DiagnosisReason::SelectsNone)
                && d.cause.params.get("endpoint").map(String::as_str) == Some(backend)
        });
        let reason = if none {
            DiagnosisReason::SelectsNone
        } else {
            DiagnosisReason::SelectsOther
        };
        let selector = ObjectReference::field("Service", backend, "spec.selector".to_owned());
        hops.push(
            base(HopStatus::Failed, reason.as_str())
                .because(reason)
                .evidence(selector),
        );
        Vec::new()
    } else {
        hops.push(base(HopStatus::Ok, "ok").evidence(ObjectReference::object("Service", backend)));
        object
            .map_or_else(Vec::new, |o| zeabur_graph::endpoint(o).ports)
            .into_iter()
            .zip(ports)
            .filter(|(p, _)| {
                port.is_none_or(|wanted| {
                    p.port.to_string() == wanted || p.name.as_deref() == Some(wanted)
                })
            })
            .collect()
    };
    hops.push(target_port_hop(input, service, backend, &chosen));
    hops.push(ready(service));
}

fn target_port_hop(
    input: &TraceInput<'_>,
    service: &Service,
    backend: &str,
    chosen: &[(zeabur_model::Port, &ServicePort)],
) -> Hop {
    let workload = zeabur_graph::workloads(input.snapshot)
        .into_iter()
        .find(|w| w.kind() == service.workload.kind && w.name() == service.workload.name);
    let Some(workload) = workload else {
        return hop(HopStep::TargetPort, HopStatus::Unknown, "unknown").with("endpoint", backend);
    };
    if chosen.is_empty() {
        return hop(HopStep::TargetPort, HopStatus::Unknown, "notReached")
            .with("endpoint", backend);
    }
    let mut declared = declared(workload);
    let ports = describe(&declared);
    let mut undeclared = Vec::new();
    for (port, raw) in chosen {
        match target_port(workload, raw) {
            // A sidecar's port is named once a Service port sends to it.
            TargetPort::Declared(found) => {
                if !declared.contains(&found) {
                    declared.push(found);
                }
            }
            TargetPort::Undeclared => undeclared.push(target_of(port)),
            TargetPort::Missing => {
                let target = target_of(port);
                return hop(HopStep::TargetPort, HopStatus::Failed, "mismatch")
                    .because(DiagnosisReason::TargetPort)
                    .with("endpoint", backend)
                    .with("targetPort", &target)
                    .with("ports", &ports)
                    .expected(ports)
                    .saw(target)
                    .evidence(port.origin.clone());
            }
        }
    }
    let targets: Vec<String> = chosen.iter().map(|(p, _)| target_of(p)).collect();
    if !undeclared.is_empty() {
        return hop(HopStep::TargetPort, HopStatus::Unknown, "undeclared")
            .with("endpoint", backend)
            .with("targetPort", undeclared.join(", "))
            .with("ports", ports)
            .saw(targets.join(", "));
    }
    hop(HopStep::TargetPort, HopStatus::Ok, "ok")
        .with("endpoint", backend)
        .expected(describe(&declared))
        .saw(targets.join(", "))
}

fn ready(service: &Service) -> Hop {
    let ready = service.pods.iter().filter(|p| p.ready).count();
    let total = service.pods.len();
    let desired = service.workload.replicas.map(|r| r.desired);
    let base = |status, variant| {
        hop(HopStep::Ready, status, variant)
            .with("service", &service.workload.name)
            .with("ready", ready.to_string())
            .with("pods", total.to_string())
            .saw(format!("{ready}/{total}"))
    };
    if desired == Some(0) {
        return base(HopStatus::Failed, "scaledToZero").expected("1");
    }
    if ready > 0 {
        return base(HopStatus::Ok, "ok");
    }
    if service.status.health == Health::Progress {
        return base(HopStatus::Unknown, "starting");
    }
    base(HopStatus::Failed, "noneReady").expected("1")
}

/// What keeps `trace` from working: its first failed hop, else its domain's DNS. A hop that could
/// not be checked is never one.
fn problem(trace: &RouteTrace, service: &Service) -> Option<Diagnosis> {
    trace.first_failure().map_or_else(
        || domain_problem(trace, service),
        |hop| failed_hop(trace, hop, service),
    )
}

/// What keeps the addresses of `service` from working, worst first.
///
/// Each problem is told once. One the service's own diagnoses already tell is left out, and so is
/// an address that only waits for a ready replica: why none is ready is told of the service.
#[must_use]
pub fn diagnoses(traces: &[RouteTrace], service: &Service) -> Vec<Diagnosis> {
    let mut out: Vec<Diagnosis> = Vec::new();
    for found in traces.iter().filter_map(|t| t.problem.as_ref()) {
        if !service
            .diagnoses
            .iter()
            .chain(&out)
            .any(|told| same_problem(told, found))
        {
            out.push(found.clone());
        }
    }
    out.sort_by_key(|d| d.severity);
    out
}

/// Whether two diagnoses tell one problem: the same cause, whose values differ in nothing but the
/// address it was found on. A domain's DNS is a problem of that domain alone.
fn same_problem(a: &Diagnosis, b: &Diagnosis) -> bool {
    let shared = a.kind != DiagnosisKind::Domain;
    a.kind == b.kind
        && a.reason == b.reason
        && a.cause.params.iter().all(|(name, value)| {
            (shared && name == "address")
                || b.cause.params.get(name).is_none_or(|other| other == value)
        })
}

/// The diagnosis of the hop where `trace` stops; none for the replicas' readiness, which is the
/// service's.
fn failed_hop(trace: &RouteTrace, hop: &Hop, service: &Service) -> Option<Diagnosis> {
    let with = |message: Message| {
        let params = hop.message.params.iter();
        params.fold(about(message, trace, service), |message, (name, value)| {
            message.with(name, value.clone())
        })
    };
    let mut found = if hop.step == HopStep::Route {
        let sentence =
            |part: &str| with(Message::new(&format!("diagnosis.routeNotAccepted.{part}")));
        let sentences = (sentence("cause"), sentence("why"), sentence("fix"));
        diagnosis(DiagnosisKind::RouteNotAccepted, sentences)
    } else {
        unreachable(hop.reason?, with)
    };
    found.evidence.clone_from(&hop.evidence);
    Some(found)
}

/// A domain without a DNS record, or with one that points elsewhere, which a CDN or a proxy in
/// front also does. With no replica ready nothing would answer there, so it is not told yet.
fn domain_problem(trace: &RouteTrace, service: &Service) -> Option<Diagnosis> {
    let domain = trace.domain.as_ref()?;
    if none_ready(service) {
        return None;
    }
    let (severity, variant) = match (domain.dns, domain.setup) {
        (DnsState::Missing, _) => (DiagnosisSeverity::Fail, "missing"),
        (_, DomainSetup::Elsewhere) if domain.shared && domain.read_as_address => {
            (DiagnosisSeverity::Warn, "readAsAddress")
        }
        (_, DomainSetup::Elsewhere) => (DiagnosisSeverity::Warn, "elsewhere"),
        _ => return None,
    };
    let records: Vec<String> = domain
        .records
        .iter()
        .map(|record| format!("{} {}", record.kind, record.value))
        .collect();
    let sentence = |part: &str| {
        let key = format!("diagnosis.domain.{part}.{variant}");
        about(Message::new(&key), trace, service)
            .with("resolved", domain.resolved.join(", "))
            .with("records", records.join(", "))
    };
    let sentences = (sentence("cause"), sentence("why"), sentence("fix"));
    Some(Diagnosis {
        severity,
        evidence: vec![trace.via.clone().into()],
        browser_check: Some(trace.address.clone()),
        ..diagnosis(DiagnosisKind::Domain, sentences)
    })
}

fn about(message: Message, trace: &RouteTrace, service: &Service) -> Message {
    message
        .with("service", &service.workload.name)
        .with("address", &trace.address)
}

#[cfg(test)]
mod tests;
