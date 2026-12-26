//! Whether traffic can reach a long-running service, read from its Services, its pods and the
//! `HTTPRoutes` to it.
//!
//! - **No Service.** Only a Service gives a workload's pods an address other pods and an Ingress or
//!   `HTTPRoute` can send to [k8s-service]. A declared container port is no sign one is wanted: the
//!   list is "primarily informational" [k8s-container-ports], and workers, controllers and
//!   exporters declare metrics and health ports that a scraper reaches on the pod's own IP. So it
//!   is said only when something sends to the workload by its name and no Service has that name: an
//!   Ingress or `HTTPRoute` backend, or another workload's variable naming it as a host, as
//!   [`zeabur_graph::connections`] reads one. The name is the workload's, since a chart names a
//!   workload and its Service alike (`helm create`'s `<chart>.fullname`) [helm-create].
//! - **Selects no pod.** The Service with the workload's name has a selector that matches no pod
//!   and no pod template of the namespace, so it has nowhere to send. One that selects another
//!   workload's pods sends to those, as in a blue-green release. Labels can be added to a running
//!   pod, so it is said only when a pod of the workload is there to read.
//! - **Replicas without names.** Each replica of a `StatefulSet` has a DNS name only through its
//!   governing Service (`spec.serviceName`), which has to exist and select it [k8s-stable-id]. One
//!   replica alone needs none, and a Service without a selector can have its endpoints from
//!   elsewhere.
//! - **`targetPort`.** A Service sends to its `targetPort` (its `port` when unset). A name must be
//!   the name of a container port on the Service's protocol, or the Service has nowhere to send
//!   [k8s-service-ports]. Restartable init containers can supply it [k8s-find-port]. A number
//!   reaches any port the program listens on, declared or not [k8s-container-ports], so it is not
//!   told.
//!
//! A Service with no ready pod is not told here: what keeps the pods from being ready is.
//!
//! - **Route not accepted.** A Gateway accepts an `HTTPRoute`, and resolves its backends, per
//!   parent; `Accepted` or `ResolvedRefs` set to `False` means its requests do not reach the
//!   Service [gateway-route-status]. A condition about an earlier generation of the route is not
//!   read.
//!
//! [k8s-service]: https://kubernetes.io/docs/concepts/services-networking/service/
//! [k8s-container-ports]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/#ports
//! [helm-create]: https://helm.sh/docs/helm/helm_create/
//! [k8s-stable-id]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#stable-network-id
//! [k8s-service-ports]: https://kubernetes.io/docs/concepts/services-networking/service/#field-spec-ports
//! [k8s-find-port]: https://github.com/kubernetes/kubernetes/blob/v1.36.0/staging/src/k8s.io/endpointslice/utils.go#L377-L409
//! [gateway-route-status]: https://gateway-api.sigs.k8s.io/reference/spec/#routeconditiontype

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{ContainerPort, Pod, Service as KubeService, ServicePort};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_graph::{Snapshot, Workload, endpoint, env, ingress_backends, named_hosts};
use zeabur_model::http_route::HttpRoute;
use zeabur_model::{
    DiagnosisKind, Endpoint, Evidence, HttpRouteExt, Message, ObjectReference, Service,
    WorkloadKind,
};

use super::{Found, truncate};

/// The labels a Service's selector is matched against, one set for each pod or pod template.
type Labels = BTreeMap<String, String>;

/// What sends to what in a namespace, read once for all its services: its Services, the Ingress and
/// `HTTPRoute` backends, and the hosts the workloads' variables name.
#[derive(Debug)]
pub(super) struct Traffic<'a> {
    /// The Services by name as endpoints, the first of each name. A service names its own
    /// ([`Service::endpoint_names`]); they are looked up here.
    /// The original Kubernetes ports are kept in declaration order.
    endpoints: BTreeMap<&'a str, (Endpoint, &'a KubeService)>,
    /// The labels of every pod and pod template of the namespace.
    labels: Vec<&'a Labels>,
    /// Whether the workloads and pods could be listed; when not, `labels` can lack some.
    workloads_readable: bool,
    /// Whether the Services could be listed
    /// ([`Namespace::services_readable`](super::Namespace::services_readable)); when not,
    /// `endpoints` is empty and none is known to be missing.
    services_readable: bool,
    /// By backend name, the Ingresses that send to it and the field that says so, in the order
    /// of the Ingresses and their backends.
    ingresses: BTreeMap<&'a str, Vec<(String, ObjectReference)>>,
    /// The `HTTPRoutes`, as given.
    routes: &'a [HttpRoute],
    /// By Service name, the positions in `routes` of those that send to it
    /// ([`HttpRouteExt::local_services`]).
    routed: BTreeMap<String, BTreeSet<usize>>,
    /// By workload name, the workloads whose variables name it as a host
    /// ([`zeabur_graph::names_host`]) and the variable's field, in the order of the workloads,
    /// their containers and their variables.
    hosts: BTreeMap<String, Vec<(WorkloadKind, &'a str, ObjectReference)>>,
}

impl<'a> Traffic<'a> {
    /// `workloads` are the snapshot's, sorted as [`zeabur_graph::workloads`] sorts them.
    pub(super) fn new(
        snapshot: &'a Snapshot,
        workloads: &[Workload<'a>],
        http_routes: &'a [HttpRoute],
    ) -> Self {
        let mut ingresses: BTreeMap<&str, Vec<(String, ObjectReference)>> = BTreeMap::new();
        for ingress in &snapshot.ingresses {
            let ingress_name = ingress.metadata.name.as_deref().unwrap_or_default();
            for (backend, path) in ingress_backends(ingress) {
                ingresses.entry(backend).or_default().push((
                    ingress_name.to_owned(),
                    ObjectReference::field("Ingress", ingress_name, path),
                ));
            }
        }
        let mut routed: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for (position, route) in http_routes.iter().enumerate() {
            for backend in route.local_services() {
                routed
                    .entry(backend.to_owned())
                    .or_default()
                    .insert(position);
            }
        }
        // Only a workload's name is ever looked up, so each value is read once against them.
        let names: BTreeMap<&str, &str> = workloads.iter().map(|w| (w.name(), w.name())).collect();
        let mut hosts: BTreeMap<String, Vec<(WorkloadKind, &str, ObjectReference)>> =
            BTreeMap::new();
        for &other in workloads {
            let containers = other.pod_spec().into_iter().flat_map(|spec| {
                spec.init_containers
                    .iter()
                    .flatten()
                    .chain(&spec.containers)
            });
            for container in containers {
                for variable in env(other, &container.name).into_iter().flatten() {
                    let Some(value) = variable.value.as_deref() else {
                        continue;
                    };
                    for host in named_hosts(value, &snapshot.namespace, &names) {
                        hosts.entry(host.to_owned()).or_default().push((
                            other.kind(),
                            other.name(),
                            variable.origin.clone(),
                        ));
                    }
                }
            }
        }
        let mut endpoints = BTreeMap::new();
        for object in &snapshot.services {
            if let Some(name) = object.metadata.name.as_deref() {
                endpoints
                    .entry(name)
                    .or_insert_with(|| (endpoint(object), object));
            }
        }
        Self {
            endpoints,
            labels: workloads
                .iter()
                .filter_map(|w| template_labels(*w))
                .chain(snapshot.pods.iter().filter_map(pod_labels))
                .collect(),
            workloads_readable: true,
            services_readable: true,
            ingresses,
            routes: http_routes,
            routed,
            hosts,
        }
    }

    /// Forgets the Services read: they could not be listed, so none is known to be missing.
    pub(super) const fn services_unreadable(&mut self) {
        self.services_readable = false;
    }

    /// Some workloads or pods could not be listed, so no Service is known to select none.
    pub(super) const fn workloads_unreadable(&mut self) {
        self.workloads_readable = false;
    }

    /// The selector of the Service with the name of `workload`, when it matches no pod and no pod
    /// template of the namespace.
    fn selects_none(&self, workload: Workload<'_>) -> Option<&Labels> {
        let (_, object) = self.endpoints.get(workload.name())?;
        let selector = selector_of(object)?;
        // Its own template first: nearly every Service matches there.
        let mut labels = template_labels(workload)
            .into_iter()
            .chain(self.labels.iter().copied());
        let none = self.workloads_readable && !labels.any(|l| matches(selector, l));
        none.then_some(selector)
    }

    /// What sends to `workload` by its name while no Service has that name: Ingress and
    /// `HTTPRoute` backends, then other workloads' variables naming it as a host. Each with the
    /// name of what sends and the field that says so. None when the Services could not be
    /// listed.
    fn senders(&self, workload: Workload<'_>) -> Vec<(String, ObjectReference)> {
        let name = workload.name();
        if !self.services_readable || self.endpoints.contains_key(name) {
            return Vec::new();
        }
        let mut out = self.ingresses.get(name).cloned().unwrap_or_default();
        out.extend(self.routes_to([name]).into_iter().map(|route| {
            let route_name = route.metadata.name.as_deref().unwrap_or_default();
            (
                route_name.to_owned(),
                ObjectReference::field("HTTPRoute", route_name, "spec.rules".to_owned()),
            )
        }));
        out.extend(
            self.hosts
                .get(name)
                .into_iter()
                .flatten()
                .filter(|(kind, other, _)| !(*kind == workload.kind() && *other == name))
                .map(|(_, other, origin)| ((*other).to_owned(), origin.clone())),
        );
        out
    }

    /// The `HTTPRoutes` that send to one of `names`, each once, in the order given.
    fn routes_to<'n>(&self, names: impl IntoIterator<Item = &'n str>) -> Vec<&'a HttpRoute> {
        let positions: BTreeSet<usize> = names
            .into_iter()
            .filter_map(|name| self.routed.get(name))
            .flatten()
            .copied()
            .collect();
        positions
            .into_iter()
            .filter_map(|position| self.routes.get(position))
            .collect()
    }
}

/// Where a Service port sends: its `targetPort`, else its `port`.
pub(crate) fn target_of(port: &zeabur_model::Port) -> String {
    port.target_port
        .clone()
        .unwrap_or_else(|| port.port.to_string())
}

/// What a Service port's target is in the containers of a workload.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TargetPort<'a> {
    /// A port that a container declares.
    Declared(&'a ContainerPort),
    /// A number that no container declares. A program can listen on it.
    Undeclared,
    /// A name that no container port of the Service's protocol has. The Service sends nowhere.
    Missing,
}

/// Looks up the target of `port` as Kubernetes does: in the containers, then in the restartable
/// init containers, by name and protocol [k8s-find-port].
///
/// [k8s-find-port]: https://github.com/kubernetes/kubernetes/blob/v1.36.0/staging/src/k8s.io/endpointslice/utils.go#L377-L409
#[must_use]
pub fn target_port<'a>(workload: Workload<'a>, port: &ServicePort) -> TargetPort<'a> {
    let sidecars = workload
        .pod_spec()
        .into_iter()
        .flat_map(|spec| spec.init_containers.iter().flatten())
        .filter(|c| c.restart_policy.as_deref() == Some("Always"))
        .flat_map(|c| c.ports.iter().flatten());
    let target = port.target_port.as_ref();
    let found = declared(workload).into_iter().chain(sidecars).find(|p| {
        same_protocol(p, port)
            && match target {
                Some(IntOrString::String(name)) => p.name.as_ref() == Some(name),
                Some(IntOrString::Int(number)) => p.container_port == *number,
                None => p.container_port == port.port,
            }
    });
    match (found, target) {
        (Some(declared), _) => TargetPort::Declared(declared),
        (None, Some(IntOrString::String(_))) => TargetPort::Missing,
        (None, Some(IntOrString::Int(_)) | None) => TargetPort::Undeclared,
    }
}

/// Whether a container port and a Service port have the same protocol; absent is TCP.
#[must_use]
pub fn same_protocol(container: &ContainerPort, service: &ServicePort) -> bool {
    container.protocol.as_deref().unwrap_or("TCP") == service.protocol.as_deref().unwrap_or("TCP")
}

/// The declared `ports`, as a reader names them: `http (8080), 9090, dns (53/UDP)`.
pub(crate) fn describe(ports: &[&ContainerPort]) -> String {
    ports
        .iter()
        .map(|port| {
            let number = match port.protocol.as_deref() {
                None | Some("TCP") => port.container_port.to_string(),
                Some(protocol) => format!("{}/{protocol}", port.container_port),
            };
            port.name
                .as_ref()
                .map_or_else(|| number.clone(), |name| format!("{name} ({number})"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The ports that a workload's containers declare.
pub(crate) fn declared(workload: Workload<'_>) -> Vec<&ContainerPort> {
    workload
        .pod_spec()
        .into_iter()
        .flat_map(|spec| &spec.containers)
        .flat_map(|container| container.ports.iter().flatten())
        .collect()
}

fn template_labels(workload: Workload<'_>) -> Option<&Labels> {
    workload.pod_template()?.metadata.as_ref()?.labels.as_ref()
}

const fn pod_labels(pod: &Pod) -> Option<&Labels> {
    pod.metadata.labels.as_ref()
}

/// The selector of `object`. None without one, whose endpoints something else can write, and for
/// an `ExternalName`, which ignores it.
pub(crate) fn selector_of(object: &KubeService) -> Option<&Labels> {
    let spec = object.spec.as_ref()?;
    let selector = spec.selector.as_ref().filter(|s| !s.is_empty())?;
    (spec.type_.as_deref() != Some("ExternalName")).then_some(selector)
}

/// Whether a pod with `labels` has every label of `selector`.
pub(crate) fn matches(selector: &Labels, labels: &Labels) -> bool {
    selector.iter().all(|(k, v)| labels.get(k) == Some(v))
}

/// `selector` as a reader writes it: `app=api, tier=web`.
pub(crate) fn written(selector: &Labels) -> String {
    pairs(selector).join(", ")
}

fn pairs(selector: &Labels) -> Vec<String> {
    selector.iter().map(|(k, v)| format!("{k}={v}")).collect()
}

/// The Service that gives the replicas of `workload` their DNS names, when more than one replica
/// is wanted.
pub(crate) fn governing(workload: Workload<'_>) -> Option<&str> {
    let Workload::StatefulSet(set) = workload else {
        return None;
    };
    let spec = set.spec.as_ref()?;
    let name = spec.service_name.as_deref().filter(|n| !n.is_empty())?;
    (spec.replicas.unwrap_or(1) > 1).then_some(name)
}

/// The replicas of `workload` have no DNS names: its governing Service is missing, or selects none
/// of `pods`, its own.
pub(super) fn nameless(
    found: &mut Found,
    traffic: &Traffic<'_>,
    workload: Workload<'_>,
    pods: &[&Pod],
) {
    let Some(governing) = governing(workload).filter(|_| traffic.services_readable) else {
        return;
    };
    let (cause, evidence) = match traffic.endpoints.get(governing) {
        None => {
            let field = "spec.serviceName".to_owned();
            let origin = ObjectReference::field("StatefulSet", workload.name(), field);
            ("noGoverning", origin.with_value(governing))
        }
        Some((_, object)) => {
            let Some(selector) = selector_of(object) else {
                return;
            };
            let labels = pods.iter().filter_map(|pod| pod_labels(pod));
            if pods.is_empty()
                || labels
                    .chain(template_labels(workload))
                    .any(|l| matches(selector, l))
            {
                return;
            }
            let origin = ObjectReference::field("Service", governing, "spec.selector".to_owned());
            (
                "governingSelectsOther",
                origin.with_value(written(selector)),
            )
        }
    };
    let sentence = |part: &str| {
        Message::new(&format!("diagnosis.unreachable.{part}.{cause}"))
            .with("service", workload.name())
            .with("endpoint", governing)
    };
    found.add(
        DiagnosisKind::Unreachable,
        "",
        "",
        (sentence("cause"), sentence("why"), sentence("fix")),
        vec![evidence],
        None,
    );
}

/// What keeps traffic from `workload`, whose pods are `pods`. True when it tells that the Service
/// with the workload's name is missing or selects no pod.
pub(super) fn unreachable(
    found: &mut Found,
    service: &Service,
    traffic: &Traffic<'_>,
    workload: Workload<'_>,
    pods: &[&Pod],
) -> bool {
    let kind = workload.kind();
    if matches!(kind, WorkloadKind::Job | WorkloadKind::CronJob) {
        return false;
    }
    let name = workload.name();
    let mut add = |cause: &str, params: &[(&str, String)], evidence: Vec<Evidence>| {
        let sentence = |part: &str| {
            params.iter().fold(
                Message::new(&format!("diagnosis.unreachable.{part}.{cause}"))
                    .with("service", name),
                |message, (key, value)| message.with(key, value.clone()),
            )
        };
        found.add(
            DiagnosisKind::Unreachable,
            "",
            "",
            (sentence("cause"), sentence("why"), sentence("fix")),
            evidence,
            None,
        );
    };

    let dead = traffic.selects_none(workload).filter(|_| !pods.is_empty());
    if let Some(selector) = dead {
        add(
            "selectsNone",
            &[
                ("endpoint", name.to_owned()),
                ("selector", pairs(selector).join(",")),
            ],
            vec![
                ObjectReference::field("Service", name, "spec.selector".to_owned())
                    .with_value(written(selector)),
            ],
        );
    }

    let endpoints: Vec<_> = service
        .endpoint_names
        .iter()
        .filter_map(|name| traffic.endpoints.get(name.as_str()))
        .collect();
    if endpoints.is_empty() {
        let senders = traffic.senders(workload);
        if let Some((from, _)) = senders.first() {
            add(
                "noService",
                &[("from", from.clone())],
                senders
                    .into_iter()
                    .map(|(_, origin)| origin.into())
                    .collect(),
            );
            return true;
        }
        return dead.is_some();
    }

    for (endpoint, object) in &endpoints {
        let service_ports = object.spec.iter().flat_map(|s| s.ports.iter().flatten());
        for (port, raw) in endpoint.ports.iter().zip(service_ports) {
            if target_port(workload, raw) == TargetPort::Missing {
                add(
                    "targetPort",
                    &[
                        ("endpoint", endpoint.name.clone()),
                        ("targetPort", target_of(port)),
                        ("ports", describe(&declared(workload))),
                    ],
                    vec![port.origin.clone().into()],
                );
            }
        }
    }

    for route in traffic.routes_to(service.endpoint_names.iter().map(String::as_str)) {
        refused_route(found, name, route);
    }
    dead.is_some()
}

/// An `HTTPRoute` to the service that no Gateway serves, because one refuses it or a backend.
fn refused_route(found: &mut Found, service: &str, route: &HttpRoute) {
    let route_name = route.metadata.name.as_deref().unwrap_or_default();
    if let Some(condition) = route.refusal() {
        // The controller's message names what it could not resolve ("service port 8081 not
        // found"); some leave it empty.
        let message = condition.message.as_deref().unwrap_or_default();
        let origin = ObjectReference::field("HTTPRoute", route_name, "status.parents".to_owned());
        let sentence = |part: &str| {
            Message::new(&format!("diagnosis.routeNotAccepted.{part}"))
                .with("service", service)
                .with("route", route_name)
                .with("condition", condition.r#type.as_str())
                .with("reason", condition.reason.as_deref().unwrap_or_default())
        };
        found.add(
            DiagnosisKind::RouteNotAccepted,
            "",
            "",
            (sentence("cause"), sentence("why"), sentence("fix")),
            vec![if message.is_empty() {
                origin.into()
            } else {
                origin.with_value(truncate(message))
            }],
            condition
                .last_transition_time
                .as_deref()
                .and_then(|time| time.parse().ok()),
        );
    }
}
