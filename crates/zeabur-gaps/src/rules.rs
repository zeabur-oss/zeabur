//! Gap rules: what a project is missing, each finding citing the guidance it rests on.
//!
//! A rule is a [`Rule`]: an id, its citations, and a check over an [`Input`]. The built-in rules
//! are [`BUILTIN`]. A module finds its gaps from its own reads and passes them to [`evaluate`],
//! so the core never depends on a module.

use std::collections::{BTreeMap, BTreeSet};

use zeabur_graph::{OwnerGraph, Snapshot, ingress_backends};
use zeabur_model::http_route::{ConditionStatus, HttpRoute};
use zeabur_model::kernel::isolation::{PROJECT_POLICY, StoreFence, project_policy};
use zeabur_model::kernel::names::GatewayRef;
use zeabur_model::kernel::quantity;
use zeabur_model::{
    Citation, Container, Fix, Gap, GapRule, HttpRouteExt, Message, ObjectReference, ParentKey,
    PodSecurityLevel, Project, ReadinessValues, ResourceList, ResourceValues, Service, Severity,
    WorkloadKind, WorkloadRef, accepted, starting,
};

/// What a rule may look at.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// The project, as projected.
    pub project: &'a Project,
    /// The namespace's objects as read: what a route names may belong to no service, so it is
    /// not in the projection.
    pub snapshot: &'a Snapshot,
    /// The namespace's `HTTPRoutes`.
    pub http_routes: &'a [HttpRoute],
    /// Whether the namespace's Services could be listed. When they could not,
    /// `snapshot.services` is empty because the read was refused, not because there are none,
    /// and no rule says a Service is missing.
    pub services_readable: bool,
    /// Facts about the cluster the project runs in.
    pub cluster: &'a ClusterTraits,
}

/// Facts about the cluster that rules depend on, found by whoever builds the [`Input`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClusterTraits {
    /// Skip negative selector checks if pods or workload templates are unreadable.
    pub workloads_incomplete: bool,
    /// Classes known to require a first consumer before binding.
    pub delayed_classes: BTreeSet<String>,
    /// Ingress classes whose controller is retired, such as ingress-nginx's `nginx`.
    pub retired_ingress_classes: BTreeSet<String>,
    /// The Gateways of every namespace; `None` when they could not be listed, and then no rule
    /// says a Gateway is missing.
    pub gateways: Option<Vec<GatewayRef>>,
}

/// One gap rule.
pub trait Rule: Sync {
    /// The stable id, such as `resource-limits`.
    fn id(&self) -> GapRule;
    /// The guidance it rests on.
    fn citations(&self) -> Vec<Citation>;
    /// Its findings in `input`.
    fn check(&self, input: &Input<'_>) -> Vec<Gap>;
}

/// The rules Zeabur always runs.
pub static BUILTIN: [&dyn Rule; 22] = [
    &ResourceLimits,
    &crate::durability::EphemeralData,
    &HealthChecks,
    &IngressToHttpRoute,
    &DanglingRoute,
    &crate::operations::DENOMINATOR,
    &crate::operations::METRIC,
    &crate::operations::CAPPED,
    &crate::operations::CONFLICT,
    &crate::operations::BUDGET,
    &crate::operations::OVERLAP,
    &crate::operations::UNMATCHED,
    &crate::operations::MISSING,
    &crate::operations::PORT,
    &crate::operations::GOVERNING,
    &crate::operations::MOUNT,
    &crate::operations::ROLLOUT,
    &crate::operations::BINDING,
    &crate::operations::SCHEDULE,
    &crate::operations::PAUSED,
    &crate::operations::PROBE,
    &crate::operations::LOST,
];

/// Every finding of `rules` in `input`, and the gaps the modules `found` from their own reads:
/// warnings first, then by rule, subject and service.
///
/// A Job that another object controls has none: its settings are those of that object, such as the
/// `CronJob` of a run.
#[must_use]
pub fn evaluate(rules: &[&dyn Rule], input: &Input<'_>, found: Vec<Gap>) -> Vec<Gap> {
    let services = input.project.services.iter();
    let runs: BTreeSet<&str> = services
        .filter(|service| OwnerGraph::is_owned_job(&service.workload))
        .map(|service| service.id.as_str())
        .collect();
    let mut gaps: Vec<Gap> = rules
        .iter()
        .flat_map(|rule| rule.check(input))
        .chain(found)
        .filter(|gap| gap.service.as_deref().is_none_or(|id| !runs.contains(id)))
        .collect();
    gaps.sort_by(|a, b| {
        (a.severity, &a.rule, &a.subject, &a.service)
            .cmp(&(b.severity, &b.rule, &b.subject, &b.service))
    });
    gaps
}

fn cite(title: &str, url: &str) -> Citation {
    Citation {
        title: title.to_owned(),
        url: url.to_owned(),
    }
}

/// The workload whose page and plans change `service`.
pub(crate) fn workload_of(service: &Service) -> WorkloadRef {
    WorkloadRef {
        kind: service.workload.kind,
        name: service.workload.name.clone(),
    }
}

/// The larger of two memory amounts; `amount` when `least` is not set.
fn at_least(least: Option<&str>, amount: &str) -> String {
    least
        .filter(|least| quantity::bytes(least) > quantity::bytes(amount))
        .unwrap_or(amount)
        .to_owned()
}

/// `start`, or the limit when that is less: Kubernetes refuses a request above it.
fn at_most(limit: Option<&str>, start: &str, amount: fn(&str) -> Option<u64>) -> String {
    limit
        .filter(|limit| amount(limit) < amount(start))
        .unwrap_or(start)
        .to_owned()
}

/// The [`starting`] values for the requests and limits that the container does not set, except the
/// CPU limit, which stays unset. The person sees them in the plan before anything is written.
fn starting_resources(container: &Container) -> ResourceValues {
    let set = container.resources.clone().unwrap_or_default();
    let missing = |list: &ResourceList, starts: &[(&str, &str)]| -> BTreeMap<String, String> {
        starts
            .iter()
            .filter(|(name, _)| list.get(name).is_none())
            .map(|(name, start)| ((*name).to_owned(), (*start).to_owned()))
            .collect()
    };
    ResourceValues {
        container: container.name.clone(),
        requests: missing(
            &set.requests,
            &[
                (
                    "cpu",
                    &at_most(set.limits.get("cpu"), starting::CPU, quantity::millicores),
                ),
                (
                    "memory",
                    &at_most(set.limits.get("memory"), starting::MEMORY, quantity::bytes),
                ),
            ],
        ),
        // Kubernetes refuses a limit below the request.
        limits: missing(
            &set.limits,
            &[(
                "memory",
                &at_least(set.requests.get("memory"), starting::MEMORY_LIMIT),
            )],
        ),
        memory_used_bytes: None,
    }
}

const MIB: u64 = 1 << 20;

/// Memory amounts are suggested in steps of this many MiB.
const MEMORY_STEP: u64 = 64;

/// Rests the memory that [`ResourceLimits`] suggests on what the containers use: room for twice
/// that as the limit, and the use as the request. The values that were suggested without it are
/// the least.
///
/// `used` gives the bytes a container of a workload uses now, when it is measured.
pub fn suggest_memory_by_use(gaps: &mut [Gap], used: impl Fn(&WorkloadRef, &str) -> Option<u64>) {
    let raise = |amount: &mut String, used: u64| {
        let steps = used.div_ceil(MEMORY_STEP * MIB);
        *amount = at_least(Some(amount), &format!("{}Mi", steps * MEMORY_STEP));
    };
    for gap in gaps {
        let Fix::SetResources { workload, values } = &mut gap.fix else {
            continue;
        };
        let Some(most) = used(workload, &values.container) else {
            continue;
        };
        values.memory_used_bytes = Some(most);
        // Without a limit to suggest, a request by use can be more than the limit that is set.
        let Some(limit) = values.limits.get_mut("memory") else {
            continue;
        };
        raise(limit, most.saturating_mul(2));
        if let Some(request) = values.requests.get_mut("memory") {
            raise(request, most);
        }
    }
}

/// Seconds between the checks of a readiness probe Zeabur proposes.
const READINESS_PERIOD_SECONDS: i32 = 10;

/// A TCP readiness check on the first numeric port the service's Kubernetes Services send
/// traffic to. It holds traffic back until the process listens, without guessing an HTTP path.
/// `None` when no port is a number: a person must choose.
fn tcp_readiness(
    project: &Project,
    service: &Service,
    container: &Container,
) -> Option<ReadinessValues> {
    let port = project
        .endpoints_of(service)
        .flat_map(|endpoint| &endpoint.ports)
        .find_map(|port| {
            port.target_port
                .as_deref()
                .map_or(Some(port.port), |target| target.parse().ok())
        })?;
    Some(ReadinessValues {
        container: container.name.clone(),
        port,
        period_seconds: READINESS_PERIOD_SECONDS,
    })
}

/// `fix`, which changes a container of `service`, or where to make the change when a plan cannot.
fn container_fix(service: &Service, fix: Fix) -> Fix {
    let workload = workload_of(service);
    match (service.workload.provenance.tool, workload.kind) {
        (Some(tool), _) => Fix::EditInTool { tool, workload },
        (None, WorkloadKind::Job) => Fix::RecreateJob { workload },
        (None, _) => fix,
    }
}

/// Long-running workloads: what a Service routes traffic to and the kubelet keeps restarting.
const fn long_running(service: &Service) -> bool {
    matches!(
        service.workload.kind,
        WorkloadKind::Deployment | WorkloadKind::StatefulSet | WorkloadKind::DaemonSet
    )
}

// ── Resource limits ─────────────────────────────────────────────────────────────────────────────

/// A container without CPU and memory requests, or without a memory limit.
///
/// Requests are what the scheduler reserves; a container without them may land on a full node.
/// A memory limit bounds what one container can take from its neighbours before the kernel kills
/// it [k8s-resources]. A pod whose containers set none of them is `BestEffort`, the first evicted
/// under node pressure [k8s-qos], so that case is a warning; a partial setting is advice.
///
/// [k8s-resources]: https://kubernetes.io/docs/concepts/configuration/manage-resources-containers/
/// [k8s-qos]: https://kubernetes.io/docs/concepts/workloads/pods/pod-qos/
#[derive(Debug, Clone, Copy)]
pub struct ResourceLimits;

impl Rule for ResourceLimits {
    fn id(&self) -> GapRule {
        GapRule::ResourceLimits
    }

    fn citations(&self) -> Vec<Citation> {
        vec![
            cite(
                "Resource Management for Pods and Containers",
                "https://kubernetes.io/docs/concepts/configuration/manage-resources-containers/",
            ),
            cite(
                "Pod Quality of Service Classes",
                "https://kubernetes.io/docs/concepts/workloads/pods/pod-qos/",
            ),
        ]
    }

    fn check(&self, input: &Input<'_>) -> Vec<Gap> {
        let mut gaps = Vec::new();
        for service in &input.project.services {
            for container in service.containers.iter().filter(|c| !c.init) {
                let resources = container.resources.clone().unwrap_or_default();
                let missing: Vec<&str> = [
                    ("requests.cpu", resources.requests.get("cpu").is_none()),
                    (
                        "requests.memory",
                        resources.requests.get("memory").is_none(),
                    ),
                    ("limits.memory", resources.limits.get("memory").is_none()),
                ]
                .into_iter()
                .filter_map(|(field, absent)| absent.then_some(field))
                .collect();
                if missing.is_empty() {
                    continue;
                }
                let none = container.resources.is_none();
                gaps.push(Gap {
                    rule: self.id(),
                    severity: if none {
                        Severity::Warning
                    } else {
                        Severity::Advice
                    },
                    subject: container.origin.clone(),
                    service: Some(service.id.clone()),
                    message: Message::new(if none {
                        "gap.resourceLimits.none"
                    } else {
                        "gap.resourceLimits.partial"
                    })
                    .with("container", &container.name)
                    .with("missing", missing.join(",")),
                    fix: container_fix(
                        service,
                        Fix::SetResources {
                            workload: workload_of(service),
                            values: starting_resources(container),
                        },
                    ),
                    citations: self.citations(),
                });
            }
        }
        gaps
    }
}

// ── Health checks ───────────────────────────────────────────────────────────────────────────────

/// A long-running container behind a Kubernetes Service without a readiness probe.
///
/// Without one, a pod receives traffic as soon as its containers start, before the application
/// can answer, and keeps receiving it while it cannot [k8s-probes] [k8s-probes-task]. Jobs and
/// workloads no Service selects are left out: nothing routes to them.
///
/// [k8s-probes]: https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/#container-probes
/// [k8s-probes-task]: https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/
#[derive(Debug, Clone, Copy)]
pub struct HealthChecks;

impl Rule for HealthChecks {
    fn id(&self) -> GapRule {
        GapRule::HealthChecks
    }

    fn citations(&self) -> Vec<Citation> {
        vec![
            cite(
                "Pod Lifecycle: Container probes",
                "https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/#container-probes",
            ),
            cite(
                "Configure Liveness, Readiness and Startup Probes",
                "https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/",
            ),
        ]
    }

    fn check(&self, input: &Input<'_>) -> Vec<Gap> {
        let mut gaps = Vec::new();
        for service in input
            .project
            .services
            .iter()
            .filter(|s| long_running(s) && !s.endpoint_names.is_empty())
        {
            for container in service.containers.iter().filter(|c| !c.init) {
                let probes = container.probes.clone().unwrap_or_default();
                if probes.readiness.is_some() {
                    continue;
                }
                gaps.push(Gap {
                    rule: self.id(),
                    severity: Severity::Warning,
                    subject: container.origin.clone(),
                    service: Some(service.id.clone()),
                    message: Message::new(if probes.liveness.is_some() {
                        "gap.healthChecks.livenessOnly"
                    } else {
                        "gap.healthChecks.none"
                    })
                    .with("container", &container.name),
                    fix: container_fix(
                        service,
                        Fix::AddReadinessCheck {
                            workload: workload_of(service),
                            values: tcp_readiness(input.project, service, container),
                        },
                    ),
                    citations: self.citations(),
                });
            }
        }
        gaps
    }
}

// ── Ingress to HTTPRoute ────────────────────────────────────────────────────────────────────────

/// An Ingress whose class belongs to a retired controller.
///
/// The Ingress API is frozen; new routing features go to Gateway API [k8s-ingress]. ingress-nginx
/// stopped receiving releases and security fixes in March 2026 [ingress-nginx-retirement], so its
/// Ingresses are a warning that links to Gateway API's migration guide [gateway-migrating].
///
/// [k8s-ingress]: https://kubernetes.io/docs/concepts/services-networking/ingress/
/// [ingress-nginx-retirement]: https://kubernetes.io/blog/2025/11/11/ingress-nginx-retirement/
/// [gateway-migrating]: https://gateway-api.sigs.k8s.io/guides/getting-started/migrating-from-ingress/
#[derive(Debug, Clone, Copy)]
pub struct IngressToHttpRoute;

impl Rule for IngressToHttpRoute {
    fn id(&self) -> GapRule {
        GapRule::IngressToHttproute
    }

    fn citations(&self) -> Vec<Citation> {
        vec![
            cite(
                "Ingress",
                "https://kubernetes.io/docs/concepts/services-networking/ingress/",
            ),
            cite(
                "Ingress NGINX Retirement: What You Need to Know",
                "https://kubernetes.io/blog/2025/11/11/ingress-nginx-retirement/",
            ),
            cite(
                "Migrating from Ingress",
                "https://gateway-api.sigs.k8s.io/guides/getting-started/migrating-from-ingress/",
            ),
        ]
    }

    fn check(&self, input: &Input<'_>) -> Vec<Gap> {
        let mut seen = BTreeSet::new();
        let mut gaps = Vec::new();
        for service in &input.project.services {
            for route in input.project.routes_of(service) {
                // An Ingress shared by services is one finding.
                if !seen.insert(route.name.clone()) {
                    continue;
                }
                let Some(class) = route
                    .class
                    .as_ref()
                    .filter(|class| input.cluster.retired_ingress_classes.contains(*class))
                else {
                    continue;
                };
                gaps.push(Gap {
                    rule: self.id(),
                    severity: Severity::Warning,
                    subject: ObjectReference::object("Ingress", &route.name),
                    service: None,
                    message: Message::new("gap.ingressToHttpRoute.retired")
                        .with("ingress", &route.name)
                        .with("class", class),
                    fix: Fix::MoveToHttpRoute {
                        ingress: route.name.clone(),
                    },
                    citations: self.citations(),
                });
            }
        }
        gaps
    }
}

// ── Routes that lead nowhere ────────────────────────────────────────────────────────────────────

/// An Ingress or `HTTPRoute` whose traffic cannot arrive anywhere. A project-level finding: such a
/// route reaches no workload, so it belongs to no service.
///
/// - **No Service.** An Ingress sends to the Services of its default backend and its rules' paths
///   [k8s-ingress]; an `HTTPRoute` to its `backendRefs`, of kind `Service` in the core group and
///   the route's namespace unless they say otherwise [gateway-backendref]. A backend no Service of
///   the namespace has is a finding, one per route naming every such Service. A backend of weight 0
///   is left out: "no traffic should be forwarded for this entry" [gateway-httpbackendref]. Not
///   checked when the Services could not be listed ([`Input::services_readable`]).
/// - **No Gateway.** A `parentRef` names a Gateway (group `gateway.networking.k8s.io` and kind
///   `Gateway` when absent) in the route's namespace unless it names another
///   [gateway-parentreference]. One no namespace has is a finding, said only when the Gateways
///   could be listed ([`ClusterTraits::gateways`]); a parent of another kind, such as a mesh's
///   Service, is not checked.
/// - **Not accepted.** A controller adds an entry to `status.parents` for each parent it manages,
///   and a parent that rejects the route sets `Accepted` to `False` [gateway-routeparentstatus].
///   With no entry, or every entry refused, nothing serves the route; a missing or `Unknown`
///   `Accepted` is not a refusal, and a missing Gateway is the cause that is reported instead. Only
///   entries for a Gateway `spec.parentRefs` names now count
///   ([`HttpRouteExt::gateway_parent_statuses`]). A condition whose `observedGeneration` is older
///   than `metadata.generation` is "out of date with respect to the current state of the instance"
///   [k8s-condition], and is read as it stands.
/// - **No parent.** A route with no `parentRefs` attaches to nothing
///   (`gap.danglingRoute.noParent`).
///
/// [k8s-ingress]: https://kubernetes.io/docs/concepts/services-networking/ingress/
/// [k8s-condition]: https://github.com/kubernetes/apimachinery/blob/v0.34.0/pkg/apis/meta/v1/types.go
/// [gateway-backendref]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#backendref
/// [gateway-httpbackendref]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#httpbackendref
/// [gateway-parentreference]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#parentreference
/// [gateway-routeparentstatus]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#routeparentstatus
#[derive(Debug, Clone, Copy)]
pub struct DanglingRoute;

impl Rule for DanglingRoute {
    fn id(&self) -> GapRule {
        GapRule::DanglingRoute
    }

    fn citations(&self) -> Vec<Citation> {
        vec![
            cite(
                "Ingress",
                "https://kubernetes.io/docs/concepts/services-networking/ingress/",
            ),
            cite(
                "HTTPRoute",
                "https://gateway-api.sigs.k8s.io/reference/api-types/httproute/",
            ),
            cite(
                "Gateway API reference: RouteParentStatus",
                "https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#routeparentstatus",
            ),
        ]
    }

    fn check(&self, input: &Input<'_>) -> Vec<Gap> {
        // `None`: the Services could not be listed, so none is known to be missing.
        let services: Option<BTreeSet<&str>> = input.services_readable.then(|| {
            input
                .snapshot
                .services
                .iter()
                .filter_map(|s| s.metadata.name.as_deref())
                .collect()
        });
        let services = services.as_ref();
        let mut gaps: Vec<Gap> = input
            .snapshot
            .ingresses
            .iter()
            .filter_map(|ingress| {
                let name = ingress.metadata.name.as_deref().unwrap_or_default();
                let backends = ingress_backends(ingress)
                    .into_iter()
                    .map(|(service, path)| (path, service));
                self.no_service("Ingress", name, backends, services)
            })
            .collect();
        for route in input.http_routes {
            let name = route.route_name();
            gaps.extend(self.no_service("HTTPRoute", name, route.local_service_refs(), services));
            let namespace = route
                .metadata
                .namespace
                .as_deref()
                .unwrap_or(&input.project.namespace);
            gaps.extend(
                self.no_gateway(route, namespace, input.cluster.gateways.as_deref())
                    .or_else(|| self.not_accepted(route)),
            );
        }
        gaps
    }
}

fn edit_route(kind: &str, route: &str) -> Fix {
    Fix::EditRoute {
        kind: kind.to_owned(),
        route: route.to_owned(),
    }
}

impl DanglingRoute {
    fn gap(self, subject: ObjectReference, message: Message, fix: Fix) -> Gap {
        Gap {
            rule: self.id(),
            severity: Severity::Warning,
            subject,
            service: None,
            message,
            fix,
            citations: self.citations(),
        }
    }

    /// The finding for `backends` (field path, Service name) of the route `kind`/`name` that no
    /// Service in `services` has; the subject is the first of them. Nothing when the Services are
    /// unknown (`None`).
    fn no_service<'a>(
        self,
        kind: &str,
        name: &str,
        backends: impl Iterator<Item = (String, &'a str)>,
        services: Option<&BTreeSet<&str>>,
    ) -> Option<Gap> {
        let services = services?;
        let mut first = None;
        let mut missing: Vec<&str> = Vec::new();
        for (path, service) in backends.filter(|(_, s)| !services.contains(s)) {
            first.get_or_insert(path);
            if !missing.contains(&service) {
                missing.push(service);
            }
        }
        let path = first?;
        Some(
            self.gap(
                ObjectReference::field(kind, name, path),
                Message::new("gap.danglingRoute.noService")
                    .with("kind", kind)
                    .with("route", name)
                    .with("services", missing.join(",")),
                edit_route(kind, name),
            ),
        )
    }

    /// The finding for the Gateways `route` names that are not among `gateways`; nothing when
    /// they could not be listed.
    fn no_gateway(
        self,
        route: &HttpRoute,
        namespace: &str,
        gateways: Option<&[GatewayRef]>,
    ) -> Option<Gap> {
        let gateways = gateways?;
        let mut first = None;
        let mut missing: Vec<String> = Vec::new();
        for (index, parent) in route.spec.parent_refs.iter().flatten().enumerate() {
            let Some((ns, name)) = ParentKey::from(parent).gateway(namespace) else {
                continue;
            };
            if gateways.iter().any(|g| g.namespace == ns && g.name == name) {
                continue;
            }
            first.get_or_insert(index);
            // A Gateway of the route's own namespace by its name, another by `namespace/name`.
            let shown = if ns == namespace {
                name.to_owned()
            } else {
                format!("{ns}/{name}")
            };
            if !missing.contains(&shown) {
                missing.push(shown);
            }
        }
        let index = first?;
        Some(
            self.gap(
                ObjectReference::field(
                    "HTTPRoute",
                    route.route_name(),
                    format!("spec.parentRefs[{index}]"),
                ),
                Message::new("gap.danglingRoute.noGateway")
                    .with("route", route.route_name())
                    .with("gateways", missing.join(",")),
                edit_route("HTTPRoute", route.route_name()),
            ),
        )
    }

    /// The finding when the route names no parent at all, or names a Gateway parent and none
    /// lists it, or every one that does refused it.
    fn not_accepted(self, route: &HttpRoute) -> Option<Gap> {
        let parents: Vec<_> = if route
            .spec
            .parent_refs
            .as_ref()
            .is_some_and(|p| !p.is_empty())
        {
            route.gateway_parents().next()?;
            route.gateway_parent_statuses().collect()
        } else {
            return Some(self.gap(
                ObjectReference::field(
                    "HTTPRoute",
                    route.route_name(),
                    "spec.parentRefs".to_owned(),
                ),
                Message::new("gap.danglingRoute.noParent").with("route", route.route_name()),
                edit_route("HTTPRoute", route.route_name()),
            ));
        };
        let refused: Vec<&str> = parents
            .iter()
            .filter_map(|p| accepted(p).filter(|c| c.status == ConditionStatus::False))
            .map(|c| c.reason.as_deref().unwrap_or_default())
            .collect();
        if !parents.is_empty() && refused.len() < parents.len() {
            return None;
        }
        let mut message =
            Message::new("gap.danglingRoute.notAccepted").with("route", route.route_name());
        if let Some(reason) = refused.first().filter(|r| !r.is_empty()) {
            message = message.with("reason", *reason);
        }
        Some(self.gap(
            ObjectReference::field("HTTPRoute", route.route_name(), "status.parents".to_owned()),
            message,
            edit_route("HTTPRoute", route.route_name()),
        ))
    }
}

// ── Pod Security warnings ───────────────────────────────────────────────────────────────────────

/// The rule `pod-security-warn`: a project namespace without the Pod Security `warn` label.
///
/// With `warn: restricted`, kube-apiserver answers a write of a workload that breaks the
/// `restricted` level with a warning that names the fields [k8s-psa-labels], and a plan's dry run
/// shows it. A new project has the label; a namespace made before Zeabur wrote it, or adopted,
/// may not. Any value means someone chose a level, so only a missing label is a finding. Its fix
/// plans the label.
///
/// [k8s-psa-labels]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
#[must_use]
pub fn pod_security_warn(namespace: &str, labels: &BTreeMap<String, String>) -> Option<Gap> {
    if labels.contains_key(PodSecurityLevel::WARN) {
        return None;
    }
    Some(Gap {
        rule: GapRule::PodSecurityWarn,
        severity: Severity::Advice,
        subject: ObjectReference::object("Namespace", namespace),
        service: None,
        message: Message::new("gap.podSecurityWarn").with("namespace", namespace),
        fix: Fix::WarnRestricted,
        citations: vec![
            cite(
                "Pod Security Admission: labels for namespaces",
                "https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces",
            ),
            cite(
                "Pod Security Standards",
                "https://kubernetes.io/docs/concepts/security/pod-security-standards/",
            ),
        ],
    })
}

// ── Cluster ─────────────────────────────────────────────────────────────────────────────────────

/// IngressClass controllers whose project is retired: ingress-nginx, retired in March 2026
/// [ingress-nginx-retirement].
///
/// [ingress-nginx-retirement]: https://kubernetes.io/blog/2025/11/11/ingress-nginx-retirement/
pub const RETIRED_INGRESS_CONTROLLERS: [&str; 1] = ["k8s.io/ingress-nginx"];

/// An IngressClass, as the cluster rules read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngressClassFact {
    /// Its name.
    pub name: String,
    /// `spec.controller`.
    pub controller: String,
}

/// The names of `classes` whose controller is retired, for
/// [`ClusterTraits::retired_ingress_classes`].
#[must_use]
pub fn retired_classes(classes: &[IngressClassFact]) -> BTreeSet<String> {
    classes
        .iter()
        .filter(|c| RETIRED_INGRESS_CONTROLLERS.contains(&c.controller.as_str()))
        .map(|c| c.name.clone())
        .collect()
}

/// A namespace, as the cluster rules read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamespaceFact {
    /// Its name.
    pub name: String,
    /// It carries `LABEL_PROJECT`.
    pub project: bool,
    /// It carries [`PLATFORM_LABEL`](zeabur_model::kernel::isolation::PLATFORM_LABEL).
    pub platform: bool,
    /// What the cluster reports about the project policy.
    pub project_policy: ProjectPolicy,
}

/// Presence alone cannot prove that the network plugin enforces a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectPolicy {
    /// The network plugin ignores policies even if one exists.
    Unenforced,
    /// No policy named [`PROJECT_POLICY`] was found.
    Missing,
    /// The object exists. Enforcement has not been tested.
    Present,
}

/// The guidance behind the rule `project-without-network-policy`.
fn project_policy_citations() -> Vec<Citation> {
    vec![
        Citation {
            title: "RKE2 CIS 1.12 self-assessment, 5.3.2: every namespace has NetworkPolicies"
                .to_owned(),
            url: "https://docs.rke2.io/security/cis_self_assessment112".to_owned(),
        },
        Citation {
            title: "Kubernetes: Network Policies".to_owned(),
            url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/"
                .to_owned(),
        },
    ]
}

/// A store from Zeabur Catalog that is installed and whose policy is not, so every pod can
/// query it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenStore {
    /// The store and the policy that would fence it.
    pub fence: StoreFence,
}

/// The guidance behind the rule `store-open`.
fn store_citations() -> Vec<Citation> {
    vec![Citation {
        title: "Kubernetes: Network Policies".to_owned(),
        url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/".to_owned(),
    }]
}

/// The rule `network-policy-not-enforced`: the network plugin of the cluster ignores
/// NetworkPolicies, so none protects the project `namespace`.
#[must_use]
pub fn policies_not_enforced(namespace: &str) -> Gap {
    Gap {
        rule: GapRule::NetworkPolicyNotEnforced,
        severity: Severity::Warning,
        subject: ObjectReference::object("Namespace", namespace),
        service: None,
        message: Message::new("gap.networkPolicyNotEnforced").with("namespace", namespace),
        fix: Fix::EnforceNetworkPolicies,
        citations: project_policy_citations(),
    }
}

/// What the cluster itself is missing, apart from any project:
///
/// - An IngressClass served by a retired controller. Its fix is to install a maintained controller
///   from the catalogue.
/// - A network plugin known to ignore policies. Only an administrator can enable enforcement.
/// - A project namespace without [`PROJECT_POLICY`], when some namespace carries
///   [`PLATFORM_LABEL`](zeabur_model::kernel::isolation::PLATFORM_LABEL). Without that label
///   nothing tells which namespaces the platform runs in, and the policy would lock them out, so no
///   gap is reported. Its fix plans the policy.
/// - An [`OpenStore`]. Its fix plans the store's policy.
#[must_use]
pub fn cluster_gaps(
    classes: &[IngressClassFact],
    namespaces: &[NamespaceFact],
    open_stores: &[OpenStore],
) -> Vec<Gap> {
    let rule = IngressToHttpRoute;
    let mut gaps: Vec<Gap> = classes
        .iter()
        .filter(|c| RETIRED_INGRESS_CONTROLLERS.contains(&c.controller.as_str()))
        .map(|class| Gap {
            rule: GapRule::RetiredIngressController,
            severity: Severity::Warning,
            subject: ObjectReference::object("IngressClass", &class.name),
            service: None,
            message: Message::new("gap.retiredIngressController")
                .with("class", &class.name)
                .with("controller", &class.controller),
            fix: Fix::InstallComponent {
                component: "traefik".to_owned(),
            },
            citations: rule.citations(),
        })
        .collect();
    gaps.extend(
        namespaces
            .iter()
            .filter(|n| n.project && !n.platform && n.project_policy == ProjectPolicy::Unenforced)
            .map(|namespace| policies_not_enforced(&namespace.name)),
    );
    if namespaces.iter().any(|n| n.platform) {
        gaps.extend(
            namespaces
                .iter()
                .filter(|n| n.project && !n.platform && n.project_policy == ProjectPolicy::Missing)
                .map(|namespace| Gap {
                    rule: GapRule::ProjectWithoutNetworkPolicy,
                    severity: Severity::Warning,
                    subject: ObjectReference::object("Namespace", &namespace.name),
                    service: None,
                    message: Message::new("gap.projectWithoutNetworkPolicy")
                        .with("namespace", &namespace.name)
                        .with("policy", PROJECT_POLICY),
                    fix: Fix::CreatePolicies {
                        policies: vec![project_policy(&namespace.name)],
                    },
                    citations: project_policy_citations(),
                }),
        );
    }
    gaps.extend(open_stores.iter().map(|OpenStore { fence }| {
        Gap {
            rule: GapRule::StoreOpen,
            severity: Severity::Warning,
            subject: ObjectReference::complete(
                "v1",
                "Service",
                Some(fence.namespace),
                fence.service,
            ),
            service: None,
            message: Message::new("gap.storeOpen")
                .with("namespace", fence.namespace)
                .with("service", fence.service),
            fix: Fix::FenceStore {
                store: fence.policy.to_owned(),
            },
            citations: store_citations(),
        }
    }));
    gaps.sort_by(|a, b| a.subject.cmp(&b.subject));
    gaps
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_model::Tool;

    use super::*;

    #[test]
    fn a_retired_controllers_class_is_a_cluster_gap_with_an_install_fix() {
        let classes = [
            IngressClassFact {
                name: "nginx".to_owned(),
                controller: "k8s.io/ingress-nginx".to_owned(),
            },
            IngressClassFact {
                name: "traefik".to_owned(),
                controller: "traefik.io/ingress-controller".to_owned(),
            },
        ];
        let gaps = cluster_gaps(&classes, &[], &[]);
        assert_eq!(gaps.len(), 1);
        assert_eq!(
            gaps[0].subject,
            ObjectReference::object("IngressClass", "nginx")
        );
        assert_eq!(
            gaps[0].fix,
            Fix::InstallComponent {
                component: "traefik".to_owned(),
            }
        );
        assert_eq!(
            retired_classes(&classes).into_iter().collect::<Vec<_>>(),
            ["nginx"]
        );
    }

    fn namespace(name: &str, project: bool, platform: bool, project_policy: bool) -> NamespaceFact {
        NamespaceFact {
            name: name.to_owned(),
            project,
            platform,
            project_policy: if project_policy {
                ProjectPolicy::Present
            } else {
                ProjectPolicy::Missing
            },
        }
    }

    #[test]
    fn a_project_without_its_policy_is_a_cluster_gap_once_the_platform_is_labelled() {
        let namespaces = [
            namespace("shop", true, false, false),
            namespace("blog", true, false, true),
            namespace("scratch", false, false, false),
        ];
        // No namespace names the platform: nothing to let in, so no gap.
        assert_eq!(cluster_gaps(&[], &namespaces, &[]), Vec::<Gap>::new());
        let mut labelled = namespaces.to_vec();
        labelled.push(namespace("traefik", false, true, false));
        let gaps = cluster_gaps(&[], &labelled, &[]);
        let subjects: Vec<&ObjectReference> = gaps.iter().map(|g| &g.subject).collect();
        assert_eq!(subjects, [&ObjectReference::object("Namespace", "shop")]);
        assert_eq!(
            gaps[0].fix,
            Fix::CreatePolicies {
                policies: vec![project_policy("shop")],
            }
        );
    }

    #[test]
    fn only_a_project_without_a_warn_label_is_advised_to_add_one() {
        let labels = |warn: Option<&str>| {
            warn.map(|level| {
                (
                    "pod-security.kubernetes.io/warn".to_owned(),
                    level.to_owned(),
                )
            })
            .into_iter()
            .collect::<BTreeMap<_, _>>()
        };
        let gap = pod_security_warn("shop", &labels(None)).unwrap();
        assert_eq!(gap.subject, ObjectReference::object("Namespace", "shop"));
        assert_eq!(gap.severity, Severity::Advice);
        assert_eq!(gap.fix, Fix::WarnRestricted);
        assert_eq!(pod_security_warn("shop", &labels(Some("baseline"))), None);
        assert_eq!(pod_security_warn("shop", &labels(Some("restricted"))), None);
    }

    #[test]
    fn every_builtin_rule_cites_https_sources_and_has_a_unique_id() {
        let mut ids = BTreeSet::new();
        for rule in BUILTIN {
            assert!(ids.insert(rule.id()), "duplicate id {}", rule.id());
            let citations = rule.citations();
            assert!(!citations.is_empty(), "{} cites nothing", rule.id());
            for citation in citations {
                assert!(citation.url.starts_with("https://"), "{}", citation.url);
                assert_ne!(citation.title, "");
            }
        }
    }

    /// A module's gaps reach the list as they are.
    #[test]
    fn a_module_gap_is_listed_beside_the_builtin_ones() {
        let found = Gap {
            rule: GapRule::VolumeWithoutBackup,
            severity: Severity::Advice,
            subject: ObjectReference::object("PersistentVolumeClaim", "data"),
            service: None,
            message: Message::new("gap.module"),
            fix: Fix::Manual,
            citations: vec![cite("x", "https://example.test")],
        };
        let project = Project {
            namespace: "demo".to_owned(),
            services: Vec::new(),
            endpoints: Vec::new(),
            routes: Vec::new(),
            resources: Vec::new(),
            connections: Vec::new(),
            page_server: None,
            owners: Vec::new(),
        };
        let cluster = ClusterTraits::default();
        let gaps = evaluate(
            &BUILTIN,
            &Input {
                project: &project,
                snapshot: &Snapshot::default(),
                http_routes: &[],
                services_readable: true,
                cluster: &cluster,
            },
            vec![found.clone()],
        );
        assert_eq!(gaps, [found]);
    }

    /// The gaps `rule` finds in a Deployment `api` with one container `app` set as `container`,
    /// behind a Service with `ports`.
    fn found(rule: &dyn Rule, container: &Value, ports: &Value) -> Vec<Gap> {
        let mut app = json!({"name": "app", "image": "api:1"});
        if let (Some(app), Some(set)) = (app.as_object_mut(), container.as_object()) {
            app.extend(set.clone());
        }
        let deployment = json!({"apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "api"},
            "spec": {"selector": {"matchLabels": {"app": "api"}},
                "template": {"metadata": {"labels": {"app": "api"}},
                    "spec": {"containers": [app]}}}});
        let service = json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": "api"},
            "spec": {"selector": {"app": "api"}, "ports": ports}});
        found_in(rule, [deployment, service])
    }

    fn found_in(rule: &dyn Rule, objects: impl IntoIterator<Item = Value>) -> Vec<Gap> {
        let mut snapshot = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        for object in objects {
            snapshot.insert(object).unwrap();
        }
        let project = zeabur_graph::project(&snapshot);
        let input = Input {
            project: &project,
            snapshot: &snapshot,
            http_routes: &[],
            services_readable: true,
            cluster: &ClusterTraits::default(),
        };
        evaluate(&[rule], &input, Vec::new())
    }

    #[test]
    fn what_a_plan_cannot_change_says_where_to_change_it() {
        let template = json!({"metadata": {"labels": {"app": "x"}}, "spec": {
            "restartPolicy": "Never", "containers": [{"name": "app", "image": "app:1"}]}});
        let fix = |api_version: &str, kind: &str, labels: Value| {
            let object = json!({"apiVersion": api_version, "kind": kind,
                "metadata": {"name": "x", "labels": labels},
                "spec": {"selector": {"matchLabels": {"app": "x"}}, "template": template}});
            found_in(&ResourceLimits, [object]).remove(0).fix
        };
        let helm = json!({"app.kubernetes.io/managed-by": "Helm"});
        let workload = |kind| WorkloadRef {
            kind,
            name: "x".to_owned(),
        };
        assert!(matches!(
            fix("apps/v1", "Deployment", json!({})),
            Fix::SetResources { .. }
        ));
        assert_eq!(
            fix("batch/v1", "Job", json!({})),
            Fix::RecreateJob {
                workload: workload(WorkloadKind::Job)
            }
        );
        // The tool makes the Job again, so the tool is the place.
        for (api_version, kind, named) in [
            ("apps/v1", "Deployment", WorkloadKind::Deployment),
            ("batch/v1", "Job", WorkloadKind::Job),
        ] {
            assert_eq!(
                fix(api_version, kind, helm.clone()),
                Fix::EditInTool {
                    tool: Tool::Helm,
                    workload: workload(named)
                }
            );
        }
    }

    #[test]
    fn a_run_of_a_schedule_has_no_suggestions_of_its_own() {
        let template = json!({"spec": {"restartPolicy": "Never",
            "containers": [{"name": "report", "image": "report:1"}]}});
        let schedule = json!({"apiVersion": "batch/v1", "kind": "CronJob",
            "metadata": {"name": "report", "uid": "1"},
            "spec": {"schedule": "0 2 * * *", "jobTemplate": {"spec": {"template": template}}}});
        let run = json!({"apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": "report-29331480", "ownerReferences": [{"apiVersion": "batch/v1",
                "kind": "CronJob", "name": "report", "uid": "1", "controller": true}]},
            "spec": {"template": template}});
        let gaps = found_in(&ResourceLimits, [schedule, run]);
        let about: Vec<_> = gaps.iter().map(|gap| gap.service.as_deref()).collect();
        assert_eq!(about, [Some("projects/shop/services/cronjob/report")]);
    }

    fn api() -> WorkloadRef {
        WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "api".to_owned(),
        }
    }

    #[test]
    fn a_resources_fix_names_only_the_amounts_that_the_container_does_not_set() {
        let amounts = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let set = |requests: &[(&str, &str)], limits: &[(&str, &str)]| Fix::SetResources {
            workload: api(),
            values: ResourceValues {
                container: "app".to_owned(),
                requests: amounts(requests),
                limits: amounts(limits),
                memory_used_bytes: None,
            },
        };
        let none = found(&ResourceLimits, &json!({}), &json!([{"port": 80}]));
        assert_eq!(
            none[0].fix,
            set(
                &[("cpu", "20m"), ("memory", "128Mi")],
                &[("memory", "256Mi")]
            )
        );
        let own = found(
            &ResourceLimits,
            &json!({"resources": {"requests": {"memory": "1Gi"}, "limits": {"cpu": "2"}}}),
            &json!([{"port": 80}]),
        );
        assert_eq!(own[0].fix, set(&[("cpu", "20m")], &[("memory", "1Gi")]));
        // Requests stay within small limits.
        let small = found(
            &ResourceLimits,
            &json!({"resources": {"limits": {"cpu": "10m", "memory": "64Mi"}}}),
            &json!([{"port": 80}]),
        );
        assert_eq!(
            small[0].fix,
            set(&[("cpu", "10m"), ("memory", "64Mi")], &[])
        );
    }

    #[test]
    fn a_memory_limit_leaves_room_above_the_use_and_never_moves_a_set_value() {
        let suggested = |container: &Value, used: Option<u64>| {
            let mut gaps = found(&ResourceLimits, container, &json!([{"port": 80}]));
            suggest_memory_by_use(&mut gaps, |_, _| used);
            let Fix::SetResources { values, .. } = gaps.remove(0).fix else {
                panic!("resource limits are set");
            };
            let memory = |of: &BTreeMap<String, String>| of.get("memory").cloned();
            (
                memory(&values.requests),
                memory(&values.limits),
                values.memory_used_bytes,
            )
        };
        let amounts = |request: Option<&str>, limit: Option<&str>, used| {
            (request.map(str::to_owned), limit.map(str::to_owned), used)
        };
        let used = Some(410 << 20);
        assert_eq!(
            suggested(&json!({}), None),
            amounts(Some("128Mi"), Some("256Mi"), None)
        );
        assert_eq!(
            suggested(&json!({}), used),
            amounts(Some("448Mi"), Some("832Mi"), used)
        );
        let set = json!({"resources": {"limits": {"memory": "500Mi"}}});
        assert_eq!(suggested(&set, used), amounts(Some("128Mi"), None, used));
        // The limit is never below the request that is set.
        let set = json!({"resources": {"requests": {"memory": "2Gi"}}});
        assert_eq!(suggested(&set, used), amounts(None, Some("2Gi"), used));
    }

    #[test]
    fn a_readiness_fix_checks_the_first_numeric_port_and_sets_nothing_without_one() {
        let readiness = |port: Option<i32>| Fix::AddReadinessCheck {
            workload: api(),
            values: port.map(|port| ReadinessValues {
                container: "app".to_owned(),
                port,
                period_seconds: 10,
            }),
        };
        let named = found(
            &HealthChecks,
            &json!({}),
            &json!([{"port": 80, "targetPort": "http"}]),
        );
        assert_eq!(named[0].fix, readiness(None));
        let numeric = found(
            &HealthChecks,
            &json!({}),
            &json!([{"name": "a", "port": 80, "targetPort": "http"},
                {"name": "b", "port": 443, "targetPort": 8443}]),
        );
        assert_eq!(numeric[0].fix, readiness(Some(8443)));
        // Without a targetPort, the Service sends to its own port.
        let same = found(&HealthChecks, &json!({}), &json!([{"port": 8080}]));
        assert_eq!(same[0].fix, readiness(Some(8080)));
    }
}
