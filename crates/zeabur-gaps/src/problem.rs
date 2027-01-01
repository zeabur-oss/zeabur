//! What is wrong in a project or in the cluster: each cause once, with everything it reaches.
//!
//! When the ingress controller has no ready replica, every public domain it serves stops
//! answering; when a node stops reporting, every pod on it is lost. Shown service by service,
//! that is many unrelated problems, each of which reads as the service's own. [`Causes`] tells
//! the cause once, with its fault ([`Fault`](zeabur_model::Fault): a component, fixed by its owner, or the cluster,
//! fixed by an administrator) and the services and domains it reaches.
//!
//! **Services.** Services of one project that fail the same way are one problem, and so is each
//! domain that does not lead to them. A service that a cause in the cluster reaches keeps the
//! problems of its own, which that cause does not explain. One that is still rolling out has none
//! yet.
//!
//! **Components.** A component is recognised by the labels its chart or manifest gives its
//! workload, the way Zeabur Catalog detects an installation:
//!
//! | Component | Workload labels |
//! |---|---|
//! | `ingress-controller` (Traefik) | `app.kubernetes.io/name: traefik` |
//! | `ingress-controller` (ingress-nginx) | `app.kubernetes.io/name: ingress-nginx`, `app.kubernetes.io/component: controller` |
//! | `cert-manager` | `app.kubernetes.io/name: cert-manager` or `webhook`, with `app.kubernetes.io/component: controller` or `webhook` and `app.kubernetes.io/instance` naming cert-manager |
//! | `cluster-dns` | `k8s-app: kube-dns` (`CoreDNS`, as kubeadm and k3s deploy it) |
//! | `metrics-server` | `app.kubernetes.io/name: metrics-server` or `k8s-app: metrics-server` |
//!
//! A component is **down** when it wants replicas and none is ready (`readyReplicas`, or a
//! DaemonSet's `numberReady`, is 0) [k8s-deployment-status]. Fewer ready than wanted is not a
//! problem: the rest still serve. An ingress controller or cluster DNS that is down stops
//! services; without cert-manager or metrics-server they still serve, so that is a warning.
//!
//! **Nodes.** A node whose `Ready` condition is `False` or `Unknown` runs nothing new, and the
//! node lifecycle controller evicts its pods after the toleration of `not-ready` or
//! `unreachable` runs out [k8s-node-condition] [k8s-taint-based-evictions]. Nodes that stopped
//! reporting are one problem, and nodes that say they are not ready another.
//!
//! **Reach.** What each cause reaches, as far as the reader could see:
//!
//! - an ingress controller: the Ingresses of its class (`spec.ingressClassName` against the
//!   IngressClass's `spec.controller`; one without a class counts for every controller), their
//!   hosts and the services they route to;
//! - cert-manager: the Ingresses asking it for a certificate (`cert-manager.io/issuer` or
//!   `cert-manager.io/cluster-issuer`) [cert-manager-ingress], whose certificates are neither
//!   issued nor renewed;
//! - cluster DNS: the services that call another by name;
//! - metrics-server: no service; usage figures and autoscaling stop;
//! - a node: the services with a pod on it.
//!
//! **Symptoms.** A cause in the cluster explains a service's diagnosis when that is about pods on
//! a node that is not ready, a pod the scheduler cannot place because the node carries the
//! `not-ready` or `unreachable` taint, or a route that is not accepted while its controller is
//! down. An explained diagnosis is not a problem of its own.
//!
//! [k8s-deployment-status]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#deployment-status
//! [k8s-node-condition]: https://kubernetes.io/docs/reference/node/node-status/#condition
//! [k8s-taint-based-evictions]: https://kubernetes.io/docs/concepts/scheduling-eviction/taint-and-toleration/#taint-based-evictions
//! [cert-manager-ingress]: https://cert-manager.io/docs/usage/ingress/

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
use k8s_openapi::api::core::v1::Node;
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use zeabur_graph::Snapshot;
use zeabur_model::{
    AffectedNode, AffectedService, Diagnosis, DiagnosisKind, DiagnosisReason, DiagnosisSeverity,
    Evidence, Fixer, Health, ListedProblem, Message, ObjectReference, Project, Service,
    WorkloadKind,
};

use crate::IngressClassFact;
use crate::diagnose::fault::diagnosis;

/// What a component does for the services around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ComponentKind {
    /// Brings public traffic to the services an Ingress routes to.
    IngressController,
    /// Issues and renews the certificates Ingresses ask it for.
    CertManager,
    /// Answers the cluster's DNS: how services find each other by name.
    ClusterDns,
    /// Serves the resource metrics API: usage figures and autoscaling.
    MetricsServer,
}

impl ComponentKind {
    /// The name a [`Fault`](zeabur_model::Fault) gives it, as Zeabur Catalog names it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::IngressController => "ingress",
            Self::CertManager => "cert-manager",
            Self::ClusterDns => "cluster-dns",
            Self::MetricsServer => "metrics-server",
        }
    }

    /// The [`ListedProblem::id`] of one that is down.
    pub(crate) fn problem(self) -> String {
        format!("problems/component/{}", self.name())
    }

    /// Without the first two, services stop answering; without the others they still serve.
    const fn severity(self) -> DiagnosisSeverity {
        match self {
            Self::IngressController | Self::ClusterDns => DiagnosisSeverity::Fail,
            Self::CertManager | Self::MetricsServer => DiagnosisSeverity::Warn,
        }
    }

    const fn sentence(self) -> &'static str {
        match self {
            Self::IngressController => "ingressController",
            Self::CertManager => "certManager",
            Self::ClusterDns => "clusterDns",
            Self::MetricsServer => "metricsServer",
        }
    }
}

/// One component's workload and whether it serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    /// What it does.
    pub kind: ComponentKind,
    /// Its workload, as a complete reference.
    pub workload: ObjectReference,
    /// Replicas it wants.
    pub desired: i32,
    /// Replicas ready.
    pub ready: i32,
    /// The `spec.controller` values of the `IngressClasses` it serves (an ingress controller).
    pub ingress_controllers: Vec<String>,
    /// When it stopped being available, when the workload says.
    pub since: Option<Timestamp>,
}

impl Component {
    /// The component `deployment` runs, if it is one of those Zeabur knows.
    #[must_use]
    pub fn of_deployment(deployment: &Deployment) -> Option<Self> {
        let (kind, ingress_controllers) = recognise(&deployment.metadata)?;
        let status = deployment.status.as_ref();
        let since = status
            .into_iter()
            .flat_map(|s| s.conditions.iter().flatten())
            .find(|c| c.type_ == "Available" && c.status != "True")
            .and_then(|c| c.last_transition_time.as_ref())
            .map(|t| t.0);
        Some(Self {
            kind,
            workload: complete("apps/v1", "Deployment", &deployment.metadata),
            desired: deployment
                .spec
                .as_ref()
                .and_then(|s| s.replicas)
                .unwrap_or(1),
            ready: status.and_then(|s| s.ready_replicas).unwrap_or(0),
            ingress_controllers,
            since,
        })
    }

    /// The component `daemon_set` runs, if it is one of those Zeabur knows.
    #[must_use]
    pub fn of_daemon_set(daemon_set: &DaemonSet) -> Option<Self> {
        let (kind, ingress_controllers) = recognise(&daemon_set.metadata)?;
        let status = daemon_set.status.as_ref();
        Some(Self {
            kind,
            workload: complete("apps/v1", "DaemonSet", &daemon_set.metadata),
            desired: status.map_or(0, |s| s.desired_number_scheduled),
            ready: status.map_or(0, |s| s.number_ready),
            ingress_controllers,
            since: None,
        })
    }

    /// It wants replicas and none is ready.
    #[must_use]
    pub const fn down(&self) -> bool {
        self.desired > 0 && self.ready == 0
    }
}

/// A node, and whether it is ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeState {
    /// Its name.
    pub name: String,
    /// `Ready` is `True`.
    pub ready: bool,
    /// The `Ready` condition's status (`False`, `Unknown`).
    pub status: String,
    /// When the condition last changed.
    pub since: Option<Timestamp>,
    /// It carries the `node.kubernetes.io/not-ready` or `node.kubernetes.io/unreachable` taint.
    pub tainted: bool,
}

/// The taints the node lifecycle controller puts on a node that is not ready or unreachable
/// [k8s-taint-based-evictions].
///
/// [k8s-taint-based-evictions]: https://kubernetes.io/docs/concepts/scheduling-eviction/taint-and-toleration/#taint-based-evictions
const NODE_DOWN_TAINTS: [&str; 2] = [
    "node.kubernetes.io/not-ready",
    "node.kubernetes.io/unreachable",
];

fn label<'a>(meta: &'a ObjectMeta, key: &str) -> Option<&'a str> {
    meta.labels.as_ref()?.get(key).map(String::as_str)
}

/// What the labels of a workload say it is: its kind and the ingress controllers it serves.
fn recognise(meta: &ObjectMeta) -> Option<(ComponentKind, Vec<String>)> {
    let name = label(meta, "app.kubernetes.io/name");
    let component = label(meta, "app.kubernetes.io/component");
    let instance = label(meta, "app.kubernetes.io/instance").unwrap_or_default();
    match (name, component) {
        (Some("traefik"), _) => Some((
            ComponentKind::IngressController,
            vec!["traefik.io/ingress-controller".to_owned()],
        )),
        (Some("ingress-nginx"), Some("controller")) => Some((
            ComponentKind::IngressController,
            vec!["k8s.io/ingress-nginx".to_owned()],
        )),
        (Some("cert-manager"), Some("controller")) | (Some("webhook"), Some("webhook"))
            if instance.contains("cert-manager") =>
        {
            Some((ComponentKind::CertManager, Vec::new()))
        }
        (Some("metrics-server"), _) => Some((ComponentKind::MetricsServer, Vec::new())),
        _ => match label(meta, "k8s-app") {
            Some("kube-dns") => Some((ComponentKind::ClusterDns, Vec::new())),
            Some("metrics-server") => Some((ComponentKind::MetricsServer, Vec::new())),
            _ => None,
        },
    }
}

fn complete(api_version: &str, kind: &str, meta: &ObjectMeta) -> ObjectReference {
    ObjectReference::complete(
        api_version,
        kind,
        meta.namespace.as_deref(),
        meta.name.as_deref().unwrap_or_default(),
    )
}

/// The state of each of `nodes`.
#[must_use]
pub fn node_states(nodes: &[Node]) -> Vec<NodeState> {
    nodes
        .iter()
        .map(|node| {
            let ready = node
                .status
                .as_ref()
                .and_then(|s| s.conditions.as_ref())
                .and_then(|c| c.iter().find(|c| c.type_ == "Ready"));
            NodeState {
                name: node.metadata.name.clone().unwrap_or_default(),
                ready: ready.is_some_and(|c| c.status == "True"),
                status: ready.map_or_else(|| "Unknown".to_owned(), |c| c.status.clone()),
                since: ready
                    .and_then(|c| c.last_transition_time.as_ref())
                    .map(|t| t.0),
                tainted: node
                    .spec
                    .as_ref()
                    .and_then(|s| s.taints.as_ref())
                    .is_some_and(|taints| {
                        taints
                            .iter()
                            .any(|t| NODE_DOWN_TAINTS.contains(&t.key.as_str()))
                    }),
            }
        })
        .collect()
}

/// Components of one kind that are down, and what they reach.
#[derive(Debug)]
struct Down<'a> {
    kind: ComponentKind,
    workloads: Vec<&'a Component>,
    services: BTreeSet<AffectedService>,
    domains: BTreeSet<String>,
}

/// Nodes that are all silent or all not ready, and the services that have a pod on one of them.
#[derive(Debug)]
struct Lost<'a> {
    nodes: Vec<&'a NodeState>,
    services: BTreeSet<AffectedService>,
}

/// Diagnoses a node explains: the service's id and the place in its diagnoses.
#[derive(Debug, Default)]
pub struct Explained(BTreeSet<(String, usize)>);

/// The components and nodes that are down, each cause once, and the services and domains it
/// reaches.
///
/// It takes one project at a time and keeps nothing of it but those names, so a caller can drop
/// each project before it reads the next.
#[derive(Debug)]
pub struct Causes<'a> {
    classes: &'a [IngressClassFact],
    components: Vec<Down<'a>>,
    nodes: Vec<Lost<'a>>,
}

impl<'a> Causes<'a> {
    /// Those of `components` and `nodes`, before any project.
    ///
    /// `classes` are the `IngressClasses`, to tell which controller an Ingress belongs to. A
    /// component or node that serves gives none.
    #[must_use]
    pub fn new(
        components: &'a [Component],
        nodes: &'a [NodeState],
        classes: &'a [IngressClassFact],
    ) -> Self {
        // cert-manager's controller and webhook are one component, and so are two ingress
        // controllers.
        let mut down: BTreeMap<ComponentKind, Vec<&Component>> = BTreeMap::new();
        for component in components.iter().filter(|c| c.down()) {
            down.entry(component.kind).or_default().push(component);
        }
        let (silent, not_ready): (Vec<_>, Vec<_>) = nodes
            .iter()
            .filter(|n| !n.ready)
            .partition(|n| n.status == "Unknown");
        let lost = |nodes: Vec<&'a NodeState>| {
            (!nodes.is_empty()).then(|| Lost {
                nodes,
                services: BTreeSet::new(),
            })
        };
        Self {
            classes,
            components: down
                .into_iter()
                .map(|(kind, workloads)| Down {
                    kind,
                    workloads,
                    services: BTreeSet::new(),
                    domains: BTreeSet::new(),
                })
                .collect(),
            nodes: lost(silent).into_iter().chain(lost(not_ready)).collect(),
        }
    }

    /// Adds what the causes reach in `project`, read from `snapshot`, and says which diagnoses of
    /// its services they explain.
    pub fn add(&mut self, project: &Project, snapshot: &Snapshot) -> Explained {
        for down in &mut self.components {
            down.add(project, snapshot, self.classes);
        }
        let mut explained = Explained::default();
        for lost in &mut self.nodes {
            lost.add(project, snapshot, &mut explained);
        }
        explained
    }

    /// The problem of each cause, in no order: see [`rank`].
    #[must_use]
    pub fn finish(self) -> Vec<ListedProblem> {
        let components = self.components.into_iter().filter_map(Down::problem);
        let nodes = self.nodes.into_iter().filter_map(Lost::problem);
        components.chain(nodes).collect()
    }
}

/// Sorts `problems` as a person should read them: what stops a service first, what every service
/// it reaches recovered from last, and what reaches the most services before the others.
pub fn rank(problems: &mut [ListedProblem]) {
    problems.sort_by(|a, b| {
        a.diagnosis
            .severity
            .cmp(&b.diagnosis.severity)
            .then_with(|| recovered(a).cmp(&recovered(b)))
            .then_with(|| b.services.len().cmp(&a.services.len()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Whether every service `problem` reaches runs again.
fn recovered(problem: &ListedProblem) -> bool {
    let warn = problem.diagnosis.severity == DiagnosisSeverity::Warn;
    let runs = |service: &AffectedService| matches!(service.health, Health::Ok | Health::Idle);
    warn && !problem.services.is_empty() && problem.services.iter().all(runs)
}

/// The cause's values that name the service itself; the others (an image, a Secret) are shared.
const OWN_VALUES: [&str; 7] = [
    "container",
    "service",
    "pod",
    "endpoint",
    "address",
    "restarts",
    "route",
];

const fn severity_name(severity: DiagnosisSeverity) -> &'static str {
    match severity {
        DiagnosisSeverity::Fail => "fail",
        DiagnosisSeverity::Warn => "warn",
    }
}

/// The same for diagnoses of one severity and cause whose values differ only where they
/// name the service itself. A domain's DNS is a problem of that domain alone.
fn cause_key(diagnosis: &Diagnosis) -> String {
    let shared: Vec<String> = diagnosis
        .cause
        .params
        .iter()
        .filter(|(name, _)| {
            !OWN_VALUES.contains(&name.as_str())
                || (name.as_str() == "address" && diagnosis.kind == DiagnosisKind::Domain)
        })
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    format!(
        "{}/{}/{}",
        severity_name(diagnosis.severity),
        diagnosis.cause.key,
        shared.join("&")
    )
}

/// Whether `cause` names its service in another way than by its container, which a client can say
/// for every service at once.
fn names_service(Diagnosis { kind, cause, .. }: &Diagnosis) -> bool {
    // The services behind one domain share it.
    if *kind == DiagnosisKind::Domain {
        return false;
    }
    !cause.params.contains_key("container")
        || cause.params.keys().any(|name| {
            OWN_VALUES.contains(&name.as_str())
                && !matches!(name.as_str(), "container" | "restarts")
        })
}

/// Whether what is wrong with `service` is listed: not while it is rolling out. A Job with a
/// controller is that object's run, not a service: a CronJob, a build and a backup each tell their
/// own failure.
#[must_use]
pub fn has_problems(service: &Service) -> bool {
    service.status.health != Health::Progress
        && !zeabur_graph::OwnerGraph::is_owned_job(&service.workload)
}

/// The problems of the `services` of `project`, in no order: see [`rank`]. With each service comes
/// what keeps its addresses from working ([`crate::trace_diagnoses`]).
///
/// The diagnoses in `explained` are left out, and so is what a component causes: that component's
/// problem has it.
#[must_use]
pub fn service_problems(
    project: &str,
    services: &[(Service, Vec<Diagnosis>)],
    explained: &Explained,
) -> Vec<ListedProblem> {
    let mut found: BTreeMap<String, ListedProblem> = BTreeMap::new();
    for (service, addresses) in services {
        if !has_problems(service) {
            continue;
        }
        let own = service.diagnoses.iter().enumerate();
        let own = own.filter(|(at, _)| !explained.0.contains(&(service.id.clone(), *at)));
        let addresses = addresses.iter().filter(|d| d.caused_by.is_none());
        for diagnosis in own.map(|(_, d)| d).chain(addresses) {
            let key = cause_key(diagnosis);
            let problem = found.entry(key.clone()).or_insert_with(|| ListedProblem {
                id: format!("projects/{project}/problems/{key}"),
                project: Some(project.to_owned()),
                since: None,
                diagnosis: diagnosis.clone(),
                also: Vec::new(),
                names_one: false,
                services: Vec::new(),
                nodes: Vec::new(),
                domains: Vec::new(),
            });
            let service = affected(project, service);
            if !problem.services.contains(&service) {
                problem.services.push(service);
            }
        }
    }
    let mut out: Vec<ListedProblem> = found.into_values().collect();
    for problem in &mut out {
        problem.services.sort();
        problem.names_one = problem.services.len() > 1 && names_service(&problem.diagnosis);
    }
    out
}

/// A diagnosis of `component`, a part of the cluster, whose sentences `sentence` gives.
fn of_cluster(
    kind: DiagnosisKind,
    severity: DiagnosisSeverity,
    component: Option<String>,
    evidence: Vec<Evidence>,
    sentence: impl Fn(&str) -> Message,
) -> Diagnosis {
    let sentences = (sentence("cause"), sentence("why"), sentence("fix"));
    let mut found = Diagnosis {
        severity,
        evidence,
        ..diagnosis(kind, sentences)
    };
    found.fault.component = component;
    found
}

/// The problem of `kind` that all of `nodes` have, told by the sentences `diagnosis.<name>.*`;
/// `None` without a node.
#[must_use]
pub fn node_problem(
    kind: DiagnosisKind,
    name: &str,
    severity: DiagnosisSeverity,
    nodes: Vec<AffectedNode>,
    evidence: Vec<Evidence>,
) -> Option<ListedProblem> {
    let first = nodes.first()?;
    let sentence = |part: &str| {
        let message = Message::new(&format!("diagnosis.{name}.{part}"))
            .with("node", &first.name)
            .with("nodes", nodes.len().to_string())
            .with("severity", severity_name(severity));
        match first.percent {
            Some(percent) => message.with("percent", percent.to_string()),
            None => message,
        }
    };
    let component = (nodes.len() == 1).then(|| format!("node/{}", first.name));
    Some(ListedProblem {
        id: format!("problems/{name}"),
        project: None,
        diagnosis: of_cluster(kind, severity, component, evidence, sentence),
        also: Vec::new(),
        names_one: false,
        services: Vec::new(),
        domains: Vec::new(),
        since: nodes.iter().filter_map(|n| n.since).min(),
        nodes,
    })
}

/// The controller an Ingress's class names; `None` without a class or for an unknown one.
fn controller_of<'a>(ingress: &Ingress, classes: &'a [IngressClassFact]) -> Option<&'a str> {
    let class = ingress
        .spec
        .as_ref()
        .and_then(|s| s.ingress_class_name.as_deref())
        .or_else(|| {
            ingress
                .metadata
                .annotations
                .as_ref()?
                .get("kubernetes.io/ingress.class")
                .map(String::as_str)
        })?;
    classes
        .iter()
        .find(|c| c.name == class)
        .map(|c| c.controller.as_str())
}

/// Whether `component` (an ingress controller) serves `ingress`.
fn serves(component: &Component, ingress: &Ingress, classes: &[IngressClassFact]) -> bool {
    controller_of(ingress, classes).is_none_or(|controller| {
        component
            .ingress_controllers
            .iter()
            .any(|c| c == controller)
    })
}

fn asks_cert_manager(ingress: &Ingress) -> bool {
    ingress.metadata.annotations.as_ref().is_some_and(|a| {
        a.contains_key("cert-manager.io/issuer") || a.contains_key("cert-manager.io/cluster-issuer")
    })
}

/// The hosts of `ingress` that matter for `kind`: every rule's for a controller, the TLS hosts
/// for cert-manager.
fn hosts(ingress: &Ingress, kind: ComponentKind) -> Vec<String> {
    let spec = ingress.spec.as_ref();
    match kind {
        ComponentKind::CertManager => spec
            .into_iter()
            .flat_map(|s| s.tls.iter().flatten())
            .flat_map(|tls| tls.hosts.iter().flatten().cloned())
            .collect(),
        ComponentKind::IngressController
        | ComponentKind::ClusterDns
        | ComponentKind::MetricsServer => spec
            .into_iter()
            .flat_map(|s| s.rules.iter().flatten())
            .filter_map(|rule| rule.host.clone())
            .collect(),
    }
}

/// Whether `component` reaches `ingress`.
fn reaches(component: &Component, ingress: &Ingress, classes: &[IngressClassFact]) -> bool {
    match component.kind {
        ComponentKind::IngressController => serves(component, ingress, classes),
        ComponentKind::CertManager => asks_cert_manager(ingress),
        ComponentKind::ClusterDns | ComponentKind::MetricsServer => false,
    }
}

fn affected(project: &str, service: &Service) -> AffectedService {
    AffectedService {
        id: service.id.clone(),
        project: project.to_owned(),
        kind: service.workload.kind,
        name: service.workload.name.clone(),
        health: service.status.health,
        restarts: service
            .pods
            .iter()
            .fold(0_i32, |sum, pod| sum.saturating_add(pod.restarts)),
    }
}

/// Whether a component of `kind` reaches `service`, whose routes to it are `routed`.
fn reaches_service(
    kind: ComponentKind,
    service: &Service,
    routed: &BTreeSet<&str>,
    callers: &BTreeSet<(WorkloadKind, &str)>,
) -> bool {
    match kind {
        ComponentKind::IngressController | ComponentKind::CertManager => service
            .route_names
            .iter()
            .any(|r| routed.contains(r.as_str())),
        ComponentKind::ClusterDns => {
            callers.contains(&(service.workload.kind, service.workload.name.as_str()))
        }
        ComponentKind::MetricsServer => false,
    }
}

impl Down<'_> {
    fn add(&mut self, project: &Project, snapshot: &Snapshot, classes: &[IngressClassFact]) {
        let mut routed: BTreeSet<&str> = BTreeSet::new();
        for ingress in &snapshot.ingresses {
            if !self.workloads.iter().any(|c| reaches(c, ingress, classes)) {
                continue;
            }
            self.domains.extend(hosts(ingress, self.kind));
            if let Some(name) = ingress.metadata.name.as_deref() {
                routed.insert(name);
            }
        }
        let callers: BTreeSet<(WorkloadKind, &str)> = project
            .connections
            .iter()
            .map(|c| (c.from.kind, c.from.name.as_str()))
            .collect();
        for service in &project.services {
            if reaches_service(self.kind, service, &routed, &callers) {
                self.services.insert(affected(&project.namespace, service));
            }
        }
    }

    /// It explains no diagnosis: a route its controller refuses was refused while the controller
    /// ran.
    fn problem(self) -> Option<ListedProblem> {
        let Self {
            kind,
            workloads,
            services,
            domains,
        } = self;
        let first = workloads.first()?;
        let workload = &first.workload;
        let sentence = |part: &str| {
            Message::new(&format!(
                "diagnosis.componentDown.{part}.{}",
                kind.sentence()
            ))
            .with("workload", &workload.name)
            .with("namespace", workload.namespace.clone().unwrap_or_default())
            .with("desired", first.desired.to_string())
            .with("domains", domains.len().to_string())
            .with("services", services.len().to_string())
        };
        let evidence = workloads
            .iter()
            .map(|component| {
                component
                    .workload
                    .clone()
                    .with_field("status.readyReplicas".to_owned())
                    .with_value(component.ready.to_string())
            })
            .collect();
        let diagnosis = of_cluster(
            DiagnosisKind::ComponentDown,
            kind.severity(),
            Some(kind.name().to_owned()),
            evidence,
            sentence,
        );
        Some(ListedProblem {
            id: kind.problem(),
            project: None,
            diagnosis,
            also: Vec::new(),
            names_one: false,
            services: services.into_iter().collect(),
            nodes: Vec::new(),
            domains: domains.into_iter().collect(),
            since: workloads.iter().filter_map(|c| c.since).min(),
        })
    }
}

/// Whether `diagnosis` has a cause that no node gives: a memory limit, a setting or an image. It
/// is still there when the node is back. A registry that the nodes do not reach is the cluster
/// administrator's to fix, unlike every other image that cannot be pulled.
fn of_the_service(diagnosis: &Diagnosis) -> bool {
    matches!(
        diagnosis.kind,
        DiagnosisKind::OutOfMemory | DiagnosisKind::ConfigMissing | DiagnosisKind::PodSecurity
    ) || (diagnosis.kind == DiagnosisKind::ImagePull
        && diagnosis.fault.fixer != Fixer::ClusterAdmin)
}

/// Whether `nodes`, not ready, explain `diagnosis` of a service with pods `there`: every pod it is
/// about is on one of them. A pod the scheduler cannot place is explained only while a node
/// carries the `not-ready` or `unreachable` taint and the scheduler's message names that taint, so
/// a missing claim or a placement rule is not read as the outage. A failure with no reason of its
/// own is explained too: Kubernetes only marks the pods of a silent node not ready, and says
/// nothing of their containers.
fn nodes_explain(diagnosis: &Diagnosis, nodes: &[&NodeState], there: &BTreeSet<&str>) -> bool {
    if of_the_service(diagnosis) {
        return false;
    }
    if diagnosis.kind == DiagnosisKind::Unschedulable {
        let message = diagnosis
            .why
            .params
            .get("message")
            .map_or("", String::as_str);
        return nodes.iter().any(|n| n.tainted)
            && NODE_DOWN_TAINTS.iter().any(|t| message.contains(t));
    }
    if diagnosis.reason == Some(DiagnosisReason::NothingSeen) {
        return !there.is_empty();
    }
    !diagnosis.pods.is_empty()
        && diagnosis
            .pods
            .iter()
            .all(|pod| there.contains(pod.as_str()))
}

fn node_of(pod: &k8s_openapi::api::core::v1::Pod) -> Option<&str> {
    pod.spec.as_ref()?.node_name.as_deref()
}

impl Lost<'_> {
    fn add(&mut self, project: &Project, snapshot: &Snapshot, explained: &mut Explained) {
        let down: BTreeSet<&str> = self.nodes.iter().map(|n| n.name.as_str()).collect();
        let on_them: BTreeSet<&str> = snapshot
            .pods
            .iter()
            .filter(|pod| node_of(pod).is_some_and(|name| down.contains(name)))
            .filter_map(|pod| pod.metadata.name.as_deref())
            .collect();
        for service in &project.services {
            let there: BTreeSet<&str> = service
                .pods
                .iter()
                .map(|p| p.name.as_str())
                .filter(|name| on_them.contains(name))
                .collect();
            let symptoms: Vec<usize> = service
                .diagnoses
                .iter()
                .enumerate()
                .filter(|(_, d)| nodes_explain(d, &self.nodes, &there))
                .map(|(at, _)| at)
                .collect();
            if !there.is_empty() || !symptoms.is_empty() {
                self.services.insert(affected(&project.namespace, service));
                explained
                    .0
                    .extend(symptoms.into_iter().map(|at| (service.id.clone(), at)));
            }
        }
    }

    fn problem(self) -> Option<ListedProblem> {
        let nodes = self.nodes;
        let name = if nodes.first()?.status == "Unknown" {
            "nodeSilent"
        } else {
            "nodeNotReady"
        };
        let evidence = nodes
            .iter()
            .map(|node| {
                ObjectReference::complete("v1", "Node", None, &node.name)
                    .with_field("status.conditions[type=Ready]".to_owned())
                    .with_value(node.status.clone())
            })
            .collect();
        let affected = nodes
            .iter()
            .map(|node| AffectedNode {
                name: node.name.clone(),
                percent: None,
                since: node.since,
            })
            .collect();
        let problem = node_problem(
            DiagnosisKind::NodeNotReady,
            name,
            DiagnosisSeverity::Fail,
            affected,
            evidence,
        )?;
        Some(ListedProblem {
            services: self.services.into_iter().collect(),
            ..problem
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn deployment(value: serde_json::Value) -> Deployment {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_component_is_recognised_by_its_labels_and_down_with_no_ready_replica() {
        let traefik = deployment(json!({
            "metadata": {"name": "traefik", "namespace": "kube-system",
                "labels": {"app.kubernetes.io/name": "traefik"}},
            "spec": {"replicas": 1, "selector": {}, "template": {}},
            "status": {"replicas": 1}
        }));
        let other = deployment(json!({
            "metadata": {"name": "webhook", "namespace": "x",
                "labels": {"app.kubernetes.io/name": "webhook", "app.kubernetes.io/component": "webhook"}},
            "spec": {"selector": {}, "template": {}}
        }));
        let found = Component::of_deployment(&traefik).unwrap();
        assert_eq!(found.kind, ComponentKind::IngressController);
        assert!(found.down());
        assert_eq!(Component::of_deployment(&other), None);
    }

    fn shop() -> Snapshot {
        Snapshot {
            namespace: "shop".to_owned(),
            deployments: vec![deployment(json!({
                "metadata": {"name": "web", "namespace": "shop", "uid": "web-uid"},
                "spec": {"selector": {"matchLabels": {"app": "web"}},
                    "template": {"metadata": {"labels": {"app": "web"}},
                        "spec": {"containers": [{"name": "web", "image": "nginx:1.29"}]}}}
            }))],
            pods: vec![
                serde_json::from_value(json!({
                    "metadata": {"name": "web-1", "namespace": "shop", "labels": {"app": "web"},
                        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                            "name": "web-5d8f", "uid": "rs-uid", "controller": true}]},
                    "spec": {"nodeName": "node-b", "containers": [{"name": "web", "image": "nginx:1.29"}]}
                }))
                .unwrap(),
            ],
            replica_sets: vec![
                serde_json::from_value(json!({"name": "web-5d8f", "uid": "rs-uid",
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                        "name": "web", "uid": "web-uid", "controller": true}]}))
                .unwrap(),
            ],
            services: vec![
                serde_json::from_value(json!({
                    "metadata": {"name": "web", "namespace": "shop"},
                    "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
                }))
                .unwrap(),
            ],
            ingresses: vec![
                serde_json::from_value(json!({
                    "metadata": {"name": "web", "namespace": "shop",
                        "annotations": {"cert-manager.io/issuer": "letsencrypt"}},
                    "spec": {"tls": [{"hosts": ["secure.example.test"]}],
                        "rules": [{"host": "shop.example.test", "http": {"paths": [{"path": "/",
                            "pathType": "Prefix",
                            "backend": {"service": {"name": "web", "port": {"number": 80}}}}]}}]}
                }))
                .unwrap(),
            ],
            ..Snapshot::default()
        }
    }

    fn down(kind: ComponentKind) -> Component {
        Component {
            kind,
            workload: ObjectReference::complete("apps/v1", "Deployment", Some("system"), "x"),
            desired: 1,
            ready: 0,
            ingress_controllers: vec!["k8s.io/ingress-nginx".to_owned()],
            since: None,
        }
    }

    fn diagnosis(kind: DiagnosisKind, cause: Message, why: Message, pods: &[&str]) -> Diagnosis {
        Diagnosis {
            container: "web".to_owned(),
            pods: pods.iter().map(|p| (*p).to_owned()).collect(),
            ..super::diagnosis(kind, (cause, why.clone(), why))
        }
    }

    fn crash(container: &str, code: &str, pods: &[&str]) -> Diagnosis {
        diagnosis(
            DiagnosisKind::CrashLoop,
            Message::new("diagnosis.crashLoop.cause.exitCode")
                .with("container", container)
                .with("exitCode", code),
            Message::new("diagnosis.crashLoop.why.exitCode"),
            pods,
        )
    }

    fn node(name: &str, status: &str) -> NodeState {
        NodeState {
            name: name.to_owned(),
            ready: status == "True",
            status: status.to_owned(),
            since: None,
            tainted: false,
        }
    }

    fn names(problem: &ListedProblem) -> Vec<&str> {
        problem.services.iter().map(|s| s.name.as_str()).collect()
    }

    fn problems(
        components: &[Component],
        nodes: &[NodeState],
        classes: &[IngressClassFact],
        project: &Project,
        snapshot: &Snapshot,
        addresses: &BTreeMap<String, Vec<Diagnosis>>,
    ) -> Vec<ListedProblem> {
        let mut causes = Causes::new(components, nodes, classes);
        let explained = causes.add(project, snapshot);
        let services: Vec<_> = project
            .services
            .iter()
            .map(|s| (s.clone(), addresses.get(&s.id).cloned().unwrap_or_default()))
            .collect();
        let own = service_problems(&project.namespace, &services, &explained);
        causes.finish().into_iter().chain(own).collect()
    }

    fn ranked(
        components: &[Component],
        nodes: &[NodeState],
        project: &Project,
        snapshot: &Snapshot,
    ) -> Vec<ListedProblem> {
        let mut found = problems(components, nodes, &[], project, snapshot, &BTreeMap::new());
        rank(&mut found);
        found
    }

    #[test]
    fn a_node_that_is_down_tells_the_failures_on_it_as_its_own() {
        let snapshot = shop();
        let mut project = zeabur_graph::project(&snapshot);
        project.services[0].status.health = Health::Fail;
        project.services[0].diagnoses = vec![crash("web", "1", &["web-1"])];
        let found = ranked(&[], &[node("node-b", "False")], &project, &snapshot);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].diagnosis.kind, DiagnosisKind::NodeNotReady);
        assert_eq!(names(&found[0]), ["web"]);
        assert_eq!(
            found[0].diagnosis.fault.component.as_deref(),
            Some("node/node-b")
        );
        let elsewhere = ranked(&[], &[node("node-a", "False")], &project, &snapshot);
        assert_eq!(elsewhere.len(), 2);
    }

    #[test]
    fn a_service_keeps_the_problem_that_a_cluster_cause_does_not_explain() {
        let snapshot = shop();
        let mut project = zeabur_graph::project(&snapshot);
        project.services[0].status.health = Health::Fail;
        project.services[0].diagnoses = vec![crash("web", "1", &["web-1"])];
        let found = ranked(
            &[down(ComponentKind::IngressController)],
            &[],
            &project,
            &snapshot,
        );
        let kinds: Vec<DiagnosisKind> = found.iter().map(|p| p.diagnosis.kind).collect();
        assert_eq!(
            kinds,
            [DiagnosisKind::ComponentDown, DiagnosisKind::CrashLoop]
        );
        assert_eq!(names(&found[0]), ["web"]);
        assert_eq!(found[0].domains, ["shop.example.test"]);
        assert_eq!(found[1].project.as_deref(), Some("shop"));
    }

    #[test]
    fn what_a_healthy_service_recovered_from_comes_after_a_service_that_is_half_down() {
        let snapshot = shop();
        let mut project = zeabur_graph::project(&snapshot);
        let mut half = project.services[0].clone();
        half.id = "projects/shop/services/deployment/half".to_owned();
        half.status.health = Health::Warn;
        half.diagnoses = vec![Diagnosis {
            severity: DiagnosisSeverity::Warn,
            ..crash("web", "1", &["half-1"])
        }];
        for name in ["a", "b"] {
            let mut healthy = project.services[0].clone();
            healthy.id = format!("projects/shop/services/deployment/{name}");
            healthy.workload.name = name.to_owned();
            healthy.status.health = Health::Ok;
            healthy.diagnoses = vec![Diagnosis {
                severity: DiagnosisSeverity::Warn,
                ..diagnosis(
                    DiagnosisKind::OutOfMemory,
                    Message::new("diagnosis.a"),
                    Message::new("diagnosis.a"),
                    &["a-1"],
                )
            }];
            project.services.push(healthy);
        }
        project.services.push(half);
        project.services.remove(0);
        let kinds: Vec<DiagnosisKind> = ranked(&[], &[], &project, &snapshot)
            .iter()
            .map(|p| p.diagnosis.kind)
            .collect();
        assert_eq!(
            kinds,
            [DiagnosisKind::CrashLoop, DiagnosisKind::OutOfMemory]
        );
    }

    #[test]
    fn a_failure_the_node_does_not_cause_stays_beside_the_node() {
        let snapshot = shop();
        let mut project = zeabur_graph::project(&snapshot);
        project.services[0].status.health = Health::Fail;
        let killed = diagnosis(
            DiagnosisKind::OutOfMemory,
            Message::new("diagnosis.outOfMemory.cause").with("container", "web"),
            Message::new("diagnosis.outOfMemory.why"),
            &["web-1"],
        );
        let also_elsewhere = crash("web", "1", &["web-1", "web-2"]);
        project.services[0].diagnoses =
            vec![killed, also_elsewhere, crash("sidecar", "2", &["web-1"])];
        let found = ranked(&[], &[node("node-b", "Unknown")], &project, &snapshot);
        let own: Vec<&str> = found
            .iter()
            .filter(|p| p.project.is_some())
            .map(|p| p.diagnosis.container.as_str())
            .collect();
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(own, ["web", "web"]);
    }

    #[test]
    fn a_refused_route_stays_beside_a_controller_that_is_down() {
        let snapshot = shop();
        let mut project = zeabur_graph::project(&snapshot);
        project.services[0].diagnoses = vec![diagnosis(
            DiagnosisKind::RouteNotAccepted,
            Message::new("diagnosis.routeNotAccepted.cause").with("route", "shop"),
            Message::new("diagnosis.routeNotAccepted.why"),
            &[],
        )];
        let found = ranked(
            &[down(ComponentKind::IngressController)],
            &[],
            &project,
            &snapshot,
        );
        let kinds: Vec<DiagnosisKind> = found.iter().map(|p| p.diagnosis.kind).collect();
        assert_eq!(
            kinds,
            [
                DiagnosisKind::ComponentDown,
                DiagnosisKind::RouteNotAccepted
            ]
        );
    }

    #[test]
    fn two_controllers_that_are_down_tell_what_either_reaches() {
        let snapshot = shop();
        let project = zeabur_graph::project(&snapshot);
        let traefik = Component {
            ingress_controllers: vec!["traefik.io/ingress-controller".to_owned()],
            ..down(ComponentKind::IngressController)
        };
        let nginx = down(ComponentKind::IngressController);
        let classes = [IngressClassFact {
            name: "nginx".to_owned(),
            controller: "k8s.io/ingress-nginx".to_owned(),
        }];
        let mut other = snapshot;
        for ingress in &mut other.ingresses {
            if let Some(spec) = &mut ingress.spec {
                spec.ingress_class_name = Some("nginx".to_owned());
            }
        }
        for order in [[traefik.clone(), nginx.clone()], [nginx, traefik]] {
            let found = problems(&order, &[], &classes, &project, &other, &BTreeMap::new());
            assert_eq!(found.len(), 1);
            assert_eq!(names(&found[0]), ["web"]);
            assert_eq!(found[0].diagnosis.evidence.len(), 2);
        }
    }

    #[test]
    fn a_component_that_stops_no_service_is_a_warning_after_what_does() {
        let snapshot = shop();
        let project = zeabur_graph::project(&snapshot);
        let found = ranked(
            &[
                down(ComponentKind::CertManager),
                down(ComponentKind::MetricsServer),
                down(ComponentKind::ClusterDns),
                down(ComponentKind::IngressController),
            ],
            &[],
            &project,
            &snapshot,
        );
        let told: Vec<(&str, DiagnosisSeverity)> = found
            .iter()
            .map(|p| (p.id.as_str(), p.diagnosis.severity))
            .collect();
        assert_eq!(
            told,
            [
                ("problems/component/ingress", DiagnosisSeverity::Fail),
                ("problems/component/cluster-dns", DiagnosisSeverity::Fail),
                ("problems/component/cert-manager", DiagnosisSeverity::Warn),
                ("problems/component/metrics-server", DiagnosisSeverity::Warn),
            ]
        );
        assert_eq!(found[2].domains, ["secure.example.test"]);
    }

    #[test]
    fn nodes_that_stopped_reporting_are_one_problem() {
        let snapshot = shop();
        let project = zeabur_graph::project(&snapshot);
        let nodes = [
            node("node-a", "Unknown"),
            node("node-b", "Unknown"),
            node("node-c", "False"),
            node("node-d", "True"),
        ];
        let found = ranked(&[], &nodes, &project, &snapshot);
        let on: Vec<Vec<&str>> = found
            .iter()
            .map(|p| p.nodes.iter().map(|n| n.name.as_str()).collect())
            .collect();
        assert_eq!(on, [vec!["node-a", "node-b"], vec!["node-c"]]);
        assert_eq!(names(&found[0]), ["web"]);
    }

    #[test]
    fn a_pod_without_a_node_is_explained_only_by_the_taint_its_message_names() {
        let tainted = NodeState {
            tainted: true,
            ..node("node-b", "False")
        };
        let waiting = |message: &str| {
            diagnosis(
                DiagnosisKind::Unschedulable,
                Message::new("diagnosis.unschedulable.cause"),
                Message::new("diagnosis.unschedulable.why").with("message", message),
                &[],
            )
        };
        let taint = waiting(
            "0/2 nodes are available: 1 node(s) had untolerated taint \
             {node.kubernetes.io/unreachable: }, 1 Insufficient cpu.",
        );
        let claim = waiting("persistentvolumeclaim \"data\" not found");
        let nowhere = BTreeSet::new();
        assert!(!nodes_explain(
            &taint,
            &[&node("node-b", "False")],
            &nowhere
        ));
        assert!(nodes_explain(&taint, &[&tainted], &nowhere));
        assert!(!nodes_explain(&claim, &[&tainted], &nowhere));
    }

    #[test]
    fn a_failure_without_a_reason_is_explained_by_the_node_its_pods_are_on() {
        let unexplained = |reason| Diagnosis {
            reason,
            ..diagnosis(
                DiagnosisKind::Unexplained,
                Message::new("diagnosis.unexplained.cause"),
                Message::new("diagnosis.unexplained.why.noEvent"),
                &[],
            )
        };
        let nothing_seen = unexplained(Some(DiagnosisReason::NothingSeen));
        let silent = node("node-b", "Unknown");
        let there = BTreeSet::from(["db-0"]);
        assert!(nodes_explain(&nothing_seen, &[&silent], &there));
        assert!(!nodes_explain(&nothing_seen, &[&silent], &BTreeSet::new()));
        assert!(!nodes_explain(&unexplained(None), &[&silent], &there));
    }

    #[test]
    fn a_node_that_is_silent_explains_a_registry_it_does_not_reach_and_no_wrong_image() {
        let pull = |fixer| {
            let mut found = diagnosis(
                DiagnosisKind::ImagePull,
                Message::new("diagnosis.imagePull.cause"),
                Message::new("diagnosis.imagePull.why"),
                &["web-1"],
            );
            found.fault.fixer = fixer;
            found
        };
        let silent = node("node-b", "Unknown");
        let there = BTreeSet::from(["web-1"]);
        assert!(nodes_explain(
            &pull(Fixer::ClusterAdmin),
            &[&silent],
            &there
        ));
        assert!(!nodes_explain(&pull(Fixer::You), &[&silent], &there));
    }

    /// `shop()` with one service for each of `diagnoses`, named `a`, `b`, …
    fn failing(diagnoses: Vec<Vec<Diagnosis>>) -> Project {
        let mut project = zeabur_graph::project(&shop());
        let base = project.services.remove(0);
        project.services = diagnoses
            .into_iter()
            .zip('a'..)
            .map(|(diagnoses, name)| {
                let mut service = base.clone();
                service.id = format!("projects/shop/services/deployment/{name}");
                service.workload.name = name.to_string();
                service.status.health = Health::Fail;
                service.diagnoses = diagnoses;
                service
            })
            .collect();
        project
    }

    #[test]
    fn services_that_fail_the_same_way_are_one_problem_apart_from_their_own_names() {
        let mut project = failing(vec![
            vec![crash("a", "1", &["a-1"])],
            vec![crash("b", "137", &["b-1"])],
            vec![crash("c", "1", &["c-1"])],
        ]);
        let found = ranked(&[], &[], &project, &shop());
        let told: Vec<Vec<&str>> = found.iter().map(names).collect();
        assert_eq!(told, [vec!["a", "c"], vec!["b"]]);
        assert!(!found[0].names_one);

        project.services[2].diagnoses[0].severity = DiagnosisSeverity::Warn;
        assert_eq!(ranked(&[], &[], &project, &shop()).len(), 3);
    }

    #[test]
    fn a_cause_that_names_its_service_holds_for_one_of_several() {
        let missing = |service: &str| {
            diagnosis(
                DiagnosisKind::Unreachable,
                Message::new("diagnosis.unreachable.cause.noService").with("service", service),
                Message::new("diagnosis.unreachable.why.noService"),
                &[],
            )
        };
        let one = failing(vec![vec![missing("a")]]);
        assert!(!ranked(&[], &[], &one, &shop())[0].names_one);
        let two = failing(vec![vec![missing("a")], vec![missing("b")]]);
        let found = ranked(&[], &[], &two, &shop());
        assert_eq!(found.len(), 1);
        assert!(found[0].names_one);
    }

    #[test]
    fn each_domain_is_a_problem_of_its_own_and_a_component_keeps_what_it_causes() {
        let missing = |domain: &str, service: &str| {
            diagnosis(
                DiagnosisKind::Domain,
                Message::new("diagnosis.domain.cause.missing")
                    .with("service", service)
                    .with("address", domain),
                Message::new("diagnosis.domain.why.missing"),
                &[],
            )
        };
        let id = |name: &str| format!("projects/shop/services/deployment/{name}");
        let mut by_component = missing("c.example.test", "b");
        by_component.kind = DiagnosisKind::Unreachable;
        by_component.caused_by = Some(ComponentKind::IngressController.problem());
        let addresses = BTreeMap::from([
            (
                id("a"),
                vec![
                    missing("a.example.test", "a"),
                    missing("b.example.test", "a"),
                ],
            ),
            (id("b"), vec![missing("b.example.test", "b"), by_component]),
        ]);
        let (project, snapshot) = (failing(vec![vec![], vec![]]), shop());
        let found = problems(&[], &[], &[], &project, &snapshot, &addresses);
        let told: Vec<(&str, Vec<&str>, bool)> = found
            .iter()
            .map(|p| {
                let domain = p.diagnosis.cause.params["address"].as_str();
                (domain, names(p), p.names_one)
            })
            .collect();
        assert_eq!(
            told,
            [
                ("a.example.test", vec!["a"], false),
                ("b.example.test", vec!["a", "b"], false),
            ]
        );
    }

    #[test]
    fn a_service_that_is_rolling_out_has_no_problem_yet() {
        let mut project = failing(vec![vec![crash("a", "1", &["a-1"])]]);
        project.services[0].status.health = Health::Progress;
        assert_eq!(ranked(&[], &[], &project, &shop()), []);
    }

    #[test]
    fn an_ingress_of_another_controllers_class_is_not_reached() {
        let mut snapshot = shop();
        if let Some(spec) = snapshot.ingresses[0].spec.as_mut() {
            spec.ingress_class_name = Some("traefik".to_owned());
        }
        let project = zeabur_graph::project(&snapshot);
        let classes = [IngressClassFact {
            name: "traefik".to_owned(),
            controller: "traefik.io/ingress-controller".to_owned(),
        }];
        let found = problems(
            &[down(ComponentKind::IngressController)],
            &[],
            &classes,
            &project,
            &snapshot,
            &BTreeMap::new(),
        );
        assert_eq!(found[0].domains, Vec::<String>::new());
        assert_eq!(found[0].services, []);
    }

    #[test]
    fn a_node_is_ready_only_when_its_condition_says_true() {
        let nodes: Vec<Node> = serde_json::from_value(json!([
            {"metadata": {"name": "a"}, "status": {"conditions": [{"type": "Ready", "status": "True"}]}},
            {"metadata": {"name": "b"}, "status": {"conditions": [{"type": "Ready", "status": "Unknown", "reason": "NodeStatusUnknown"}]}},
            {"metadata": {"name": "c"}}
        ]))
        .unwrap();
        let states = node_states(&nodes);
        assert_eq!(
            states.iter().map(|s| s.ready).collect::<Vec<_>>(),
            [true, false, false]
        );
        assert_eq!(states[1].status, "Unknown");
    }
}
