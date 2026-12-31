//! Gap rules: what a project is missing, each finding citing the guidance it rests on.
//!
//! A rule is a [`Rule`]: an id, its citations, and a check over an [`Input`]. The built-in rules
//! are [`BUILTIN`]. A module finds its gaps from its own reads and passes them to [`evaluate`],
//! so the core never depends on a module.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{Service as KubeService, ServiceSpec};
use k8s_openapi::api::networking::v1::{Ingress, IngressBackend, ServiceBackendPort};
use zeabur_graph::{Snapshot, ingress_backends};
use zeabur_model::http_route::{ConditionStatus, HttpRoute};
use zeabur_model::kernel::isolation::{PROJECT_POLICY, StoreFence};
use zeabur_model::kernel::names::GatewayRef;
use zeabur_model::{
    Citation, DiagnosisKind, Fix, Gap, GapRule, HttpRouteExt, Message, ObjectReference, ParentKey,
    PodSecurityLevel, Project, Severity, accepted,
};

use crate::{Namespace, has_problems};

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
    /// The Gateways of every namespace; `None` when they could not be listed, and then no rule
    /// says a Gateway is missing.
    pub gateways: Option<Vec<GatewayRef>>,
}

/// One gap rule.
pub trait Rule: Sync {
    /// The stable id, such as `dangling-route`.
    fn id(&self) -> GapRule;
    /// The guidance it rests on.
    fn citations(&self) -> Vec<Citation>;
    /// Its findings in `input`.
    fn check(&self, input: &Input<'_>) -> Vec<Gap>;
}

/// The rules Zeabur always runs.
///
/// Each is about something that a person loses or that does not work: a setting that is only
/// missing is on the page of that setting. What the diagnosis of a service says is not said here.
pub static BUILTIN: [&dyn Rule; 6] = [
    &crate::durability::EphemeralData,
    &DanglingRoute,
    &crate::operations::METRIC,
    &crate::operations::UNMATCHED,
    &crate::operations::PAUSED,
    &crate::operations::LOST,
];

/// Every finding of `rules` in `input`, and the gaps the modules `found` from their own reads:
/// warnings first, then by rule, subject and service.
#[must_use]
pub fn evaluate(rules: &[&dyn Rule], input: &Input<'_>, found: Vec<Gap>) -> Vec<Gap> {
    let mut gaps: Vec<Gap> = rules
        .iter()
        .flat_map(|rule| rule.check(input))
        .chain(found)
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
/// - **No port.** An Ingress names a port of the Service by its number or its name; a Service
///   without it gets no traffic from the Ingress [k8s-ingress]. An `ExternalName` Service declares
///   none and is left out. For an `HTTPRoute` the controller says it (`ResolvedRefs`), and the
///   service's diagnosis reports that.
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
///   ([`HttpRouteExt::gateway_parent_statuses`]). A condition whose `observedGeneration` is not
///   `metadata.generation` is "out of date with respect to the current state of the instance"
///   [k8s-condition], and is no refusal. A route that every Gateway refused is a finding only when
///   no service has it as a problem ([`DiagnosisKind::RouteNotAccepted`]).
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
                    .or_else(|| self.no_port(ingress, &input.snapshot.services))
            })
            .collect();
        let told = refused_routes_of_services(input);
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
                    .or_else(|| self.not_accepted(route, &told)),
            );
        }
        gaps
    }
}

/// The names of the refused `HTTPRoutes` that a service has as a problem.
fn refused_routes_of_services(input: &Input<'_>) -> BTreeSet<String> {
    if input.http_routes.iter().all(|r| r.refusal().is_none()) {
        return BTreeSet::new();
    }
    let namespace = Namespace::new(input.snapshot, &[], input.http_routes);
    let services = input.project.services.iter();
    services
        .filter(|service| has_problems(service))
        .flat_map(|service| namespace.diagnose(service))
        .filter(|diagnosis| diagnosis.kind == DiagnosisKind::RouteNotAccepted)
        .flat_map(|diagnosis| diagnosis.evidence)
        .map(|evidence| evidence.object.name)
        .collect()
}

fn edit_route(kind: &str, route: &str) -> Fix {
    Fix::EditRoute {
        kind: kind.to_owned(),
        route: route.to_owned(),
    }
}

fn backend_port(
    backend: &IngressBackend,
    path: String,
) -> Option<(&str, &ServiceBackendPort, String)> {
    let service = backend.service.as_ref()?;
    Some((service.name.as_str(), service.port.as_ref()?, path))
}

/// The Service, the port and the field path of each backend of `ingress`.
fn ingress_ports(ingress: &Ingress) -> Vec<(&str, &ServiceBackendPort, String)> {
    let Some(spec) = &ingress.spec else {
        return Vec::new();
    };
    let default = spec
        .default_backend
        .iter()
        .filter_map(|backend| backend_port(backend, "spec.defaultBackend.service".to_owned()));
    let rules = spec.rules.iter().flatten().enumerate();
    let paths = rules.flat_map(|(i, rule)| {
        let paths = rule
            .http
            .iter()
            .flat_map(|http| http.paths.iter().enumerate());
        paths.filter_map(move |(j, path)| {
            backend_port(
                &path.backend,
                format!("spec.rules[{i}].http.paths[{j}].backend.service"),
            )
        })
    });
    default.chain(paths).collect()
}

/// Whether a Service with `spec` does not have `port`. An `ExternalName` declares none.
fn lacks_port(spec: &ServiceSpec, port: &ServiceBackendPort) -> bool {
    spec.type_.as_deref() != Some("ExternalName")
        && !spec
            .ports
            .iter()
            .flatten()
            .any(|p| port.number == Some(p.port) || port.name.is_some() && p.name == port.name)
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

    /// The finding for the first port that `ingress` names and its Service does not have.
    fn no_port(self, ingress: &Ingress, services: &[KubeService]) -> Option<Gap> {
        let name = ingress.metadata.name.as_deref().unwrap_or_default();
        let (backend, port, path) =
            ingress_ports(ingress)
                .into_iter()
                .find(|(backend, port, _)| {
                    services
                        .iter()
                        .filter(|s| s.metadata.name.as_deref() == Some(backend))
                        .filter_map(|s| s.spec.as_ref())
                        .any(|spec| lacks_port(spec, port))
                })?;
        let wanted = port
            .name
            .clone()
            .or_else(|| port.number.map(|number| number.to_string()))?;
        Some(
            self.gap(
                ObjectReference::field("Ingress", name, path),
                Message::new("gap.danglingRoute.noPort")
                    .with("route", name)
                    .with("service", backend)
                    .with("port", wanted),
                edit_route("Ingress", name),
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
    /// lists it, or every one that does refused it. A refusal that a service is `told` is not one.
    fn not_accepted(self, route: &HttpRoute, told: &BTreeSet<String>) -> Option<Gap> {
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
            .filter_map(|p| accepted(route, p).filter(|c| c.status == ConditionStatus::False))
            .map(|c| c.reason.as_deref().unwrap_or_default())
            .collect();
        if !parents.is_empty()
            && (refused.len() < parents.len() || told.contains(route.route_name()))
        {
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
    /// The policies could not be read.
    Unknown,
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

/// A store from Zeabur Catalog that is installed without the policy Zeabur writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenStore {
    /// The store and the policy that would fence it.
    pub fence: StoreFence,
    /// Whether a policy of that name exists, with other content. Without one, every pod can query
    /// the store.
    pub other_policy: bool,
}

/// The guidance behind the rules `store-open` and `store-policy`.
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

/// One suggestion for all projects that lack the controller's role.
#[must_use]
pub fn builds_permission(role: &str, projects: &BTreeSet<&str>, everywhere: bool) -> Option<Gap> {
    if projects.is_empty() {
        return None;
    }
    let (severity, message) = if everywhere {
        (Severity::Advice, Message::new("gap.buildsEverywhere"))
    } else {
        let names = projects
            .iter()
            .take(10)
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        (
            Severity::Warning,
            Message::new("gap.buildsPermission").with("projects", names),
        )
    };
    Some(Gap {
        rule: GapRule::BuildsPermission,
        severity,
        subject: ObjectReference::object("ClusterRole", role),
        service: None,
        message: message.with("count", projects.len().to_string()),
        fix: Fix::AllowBuilds,
        citations: Vec::new(),
    })
}

fn store_gap(
    OpenStore {
        fence,
        other_policy,
    }: &OpenStore,
) -> Gap {
    let (rule, message, fix) = if *other_policy {
        (GapRule::StorePolicy, "gap.storePolicy", Fix::Manual)
    } else {
        let store = fence.policy.to_owned();
        (
            GapRule::StoreOpen,
            "gap.storeOpen",
            Fix::FenceStore { store },
        )
    };
    Gap {
        rule,
        severity: Severity::Warning,
        subject: ObjectReference::complete("v1", "Service", Some(fence.namespace), fence.service),
        service: None,
        message: Message::new(message)
            .with("namespace", fence.namespace)
            .with("service", fence.service)
            .with("policy", fence.policy),
        fix,
        citations: store_citations(),
    }
}

/// A setting that can use another server.
#[derive(Debug, Clone, Copy)]
pub struct ServerSetting {
    /// Catalog component.
    pub component: &'static str,
    /// Input in the component's release.
    pub input: &'static str,
    /// The finding on the cluster page.
    pub rule: GapRule,
    /// Values for two and three or more servers.
    pub targets: [i64; 2],
}

/// One copy per eligible server, up to the rule's limit.
pub const SERVER_SETTINGS: [ServerSetting; 2] = [
    ServerSetting {
        component: "longhorn",
        input: "defaultReplicaCount",
        rule: GapRule::LonghornCopies,
        targets: [2, 3],
    },
    ServerSetting {
        component: "traefik",
        input: "replicas",
        rule: GapRule::TraefikReplicas,
        targets: [2, 2],
    },
];

impl ServerSetting {
    /// The increase, if any, for this many eligible servers.
    #[must_use]
    pub const fn target(self, current: i64, servers: usize) -> Option<i64> {
        let [two, more] = self.targets;
        let value = match servers {
            0 | 1 => return None,
            2 => two,
            _ => more,
        };
        if current >= value {
            return None;
        }
        Some(value)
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
///   gap is reported.
/// - An [`OpenStore`]. Without a policy, its fix plans it. One with other content is the person's
///   to keep or delete.
#[must_use]
pub fn cluster_gaps(
    classes: &[IngressClassFact],
    namespaces: &[NamespaceFact],
    open_stores: &[OpenStore],
    settings: &[(ServerSetting, i64, usize)],
) -> Vec<Gap> {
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
            citations: vec![cite(
                "Ingress NGINX Retirement: What You Need to Know",
                "https://kubernetes.io/blog/2025/11/11/ingress-nginx-retirement/",
            )],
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
                    fix: Fix::LimitConnections,
                    citations: project_policy_citations(),
                }),
        );
    }
    gaps.extend(open_stores.iter().map(store_gap));
    gaps.sort_by(|a, b| a.subject.cmp(&b.subject));
    for &(setting, current, servers) in settings {
        if let Some(value) = setting.target(current, servers) {
            gaps.push(Gap {
                rule: setting.rule,
                severity: Severity::Advice,
                subject: ObjectReference::object("Component", setting.component),
                service: None,
                message: Message::new(&format!("gap.{}", setting.rule))
                    .with("current", current.to_string())
                    .with("servers", servers.to_string()),
                fix: Fix::ReviewSetting {
                    component: setting.component.to_owned(),
                    input: setting.input.to_owned(),
                    value,
                },
                citations: Vec::new(),
            });
        }
    }
    gaps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_report_all_missing_projects_but_name_only_the_first_ten() {
        let projects = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"].into();
        let gap = builds_permission("ci", &projects, false).unwrap();
        assert_eq!(
            gap.message.params["projects"],
            "a, b, c, d, e, f, g, h, i, j"
        );
        assert_eq!(gap.message.params["count"], "11");
        assert!(builds_permission("ci", &BTreeSet::new(), true).is_none());
    }

    #[test]
    fn more_servers_can_take_more_copies() {
        let [storage, proxy] = SERVER_SETTINGS;
        for setting in SERVER_SETTINGS {
            assert_eq!(setting.target(1, 1), None);
            assert_eq!(setting.target(1, 2), Some(2));
            assert_eq!(setting.target(3, 2), None);
        }
        assert_eq!(storage.target(2, 3), Some(3));
        assert_eq!(storage.target(3, 4), None);
        assert_eq!(proxy.target(2, 3), None);
        let gaps = cluster_gaps(&[], &[], &[], &[(proxy, 1, 4)]);
        assert!(matches!(
            gaps.as_slice(),
            [Gap {
                severity: Severity::Advice,
                fix: Fix::ReviewSetting { value: 2, .. },
                ..
            }]
        ));
    }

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
        let gaps = cluster_gaps(&classes, &[], &[], &[]);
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
        assert_eq!(cluster_gaps(&[], &namespaces, &[], &[]), Vec::<Gap>::new());
        let mut labelled = namespaces.to_vec();
        labelled.push(namespace("traefik", false, true, false));
        let gaps = cluster_gaps(&[], &labelled, &[], &[]);
        let subjects: Vec<&ObjectReference> = gaps.iter().map(|g| &g.subject).collect();
        assert_eq!(subjects, [&ObjectReference::object("Namespace", "shop")]);
        assert_eq!(gaps[0].fix, Fix::LimitConnections);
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
}
