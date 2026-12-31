//! Why a service is unhealthy, in words a client translates.

use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::health::Health;
pub use crate::kernel::message::Message;
use crate::source::Evidence;

/// What kind of failure a diagnosis explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum DiagnosisKind {
    /// A long-running container keeps exiting and being restarted.
    CrashLoop,
    /// A Job's or CronJob's run ended with an error.
    RunFailed,
    /// The kernel killed a container for using more memory than allowed.
    OutOfMemory,
    /// The image cannot be pulled.
    ImagePull,
    /// A liveness, readiness or startup probe keeps failing.
    ProbeFailure,
    /// The program listens on another port than the one its readiness probe uses, which refuses
    /// every connection.
    WrongPort,
    /// Traffic cannot reach it: something sends to it by name but no Service selects its pods,
    /// or a Service's `targetPort` names no port of its containers.
    Unreachable,
    /// The Gateway does not accept an `HTTPRoute` to it, or cannot resolve its backends.
    RouteNotAccepted,
    /// A domain has no DNS record, or its record points elsewhere.
    Domain,
    /// A `ResourceQuota` keeps its pods from being created.
    QuotaBlocked,
    /// The scheduler finds no node for its pods.
    Unschedulable,
    /// A container cannot start because a Secret or ConfigMap it reads, or a key in one, is
    /// missing (`CreateContainerConfigError`), or a volume from one cannot be mounted.
    ConfigMissing,
    /// Pod Security keeps it from running: the kubelet does not start a container that must
    /// not run as root but would, or admission refuses its pods for the namespace's level.
    PodSecurity,
    /// The newest build of its image failed.
    BuildFailed,
    /// A component of the cluster has no ready replica: an ingress controller, cert-manager,
    /// cluster DNS or metrics-server.
    ComponentDown,
    /// A node's `Ready` condition is not `True`.
    NodeNotReady,
    /// A node's `MemoryPressure`: the kubelet evicts pods.
    NodeMemoryPressure,
    /// A node's `DiskPressure`: the kubelet evicts pods.
    NodeDiskPressure,
    /// A node's `NetworkUnavailable`.
    NodeNetworkUnavailable,
    /// A node's memory in use is near the machine's capacity.
    NodeMemoryFull,
    /// The filesystem of a node's kubelet is nearly full.
    NodeDiskFull,
    /// A node's `PIDPressure`.
    NodePidPressure,
    /// Too few of its replicas are ready and no other diagnosis explains why: the fallback, so
    /// the raw reason is never the only thing said.
    Unexplained,
}

/// Why, for the diagnoses that more than their sentences depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum DiagnosisReason {
    /// Something sends to it by a name that no Service has.
    NoService,
    /// Its Service selects no pod.
    SelectsNone,
    /// The Service of its address selects the pods of another service.
    SelectsOther,
    /// A Service's `targetPort` names no port of its containers.
    TargetPort,
    /// The Service that names its replicas is missing.
    NoGoverning,
    /// The Service that names its replicas does not select them.
    GoverningSelectsOther,
    /// A route names a port that the Service does not have.
    BackendPortMissing,
    /// An Ingress names an `IngressClass` that does not exist.
    IngressClassMissing,
    /// The ingress controller of its address has no ready replica.
    ControllerDown,
    /// The certificate of its domain is not ready.
    CertificateNotReady,
    /// Its readiness probe fails.
    Readiness,
    /// No pod, condition or event says why it fails.
    NothingSeen,
}

impl DiagnosisReason {
    /// The name in the API, and in the sentences of [`DiagnosisKind::Unreachable`].
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoService => "noService",
            Self::SelectsNone => "selectsNone",
            Self::SelectsOther => "selectsOther",
            Self::TargetPort => "targetPort",
            Self::NoGoverning => "noGoverning",
            Self::GoverningSelectsOther => "governingSelectsOther",
            Self::BackendPortMissing => "backendPortMissing",
            Self::IngressClassMissing => "ingressClassMissing",
            Self::ControllerDown => "controllerDown",
            Self::CertificateNotReady => "certificateNotReady",
            Self::Readiness => "readiness",
            Self::NothingSeen => "nothingSeen",
        }
    }
}

/// How much a diagnosis matters, worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum DiagnosisSeverity {
    /// Something does not do its job.
    Fail,
    /// The service still serves.
    Warn,
}

impl DiagnosisSeverity {
    /// The severity of what is wrong with a service whose health is `health`.
    #[must_use]
    pub const fn of(health: Health) -> Self {
        match health {
            Health::Warn => Self::Warn,
            Health::Fail | Health::Progress | Health::Ok | Health::Idle => Self::Fail,
        }
    }
}

/// The port a container should use instead: the only one its image declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PortFix {
    /// The container.
    pub container: String,
    /// The port the service uses now.
    pub from: u16,
    /// The port its image declares.
    pub to: u16,
}

/// One explained failure: of a service's container, or of the cluster under it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Diagnosis {
    /// What kind of failure.
    pub kind: DiagnosisKind,
    /// Why, where more than the sentences depends on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<DiagnosisReason>,
    /// How much it matters.
    pub severity: DiagnosisSeverity,
    /// The container it is about; absent for what is about the service as a whole (traffic,
    /// quota, scheduling, the fallback) or about the cluster.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub container: String,
    /// The pods it was seen in, sorted.
    pub pods: Vec<String>,
    /// The cause, in one sentence.
    pub cause: Message,
    /// Why: the rule that applies, with this occurrence's numbers where Zeabur knows them.
    pub why: Message,
    /// What to do about it, in one sentence.
    pub fix: Message,
    /// The status fields and events it rests on.
    pub evidence: Vec<Evidence>,
    /// When it last happened, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<Timestamp>,
    /// `cause` says only what is seen: nothing the cluster records tells why.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cause_unknown: bool,
    /// Where the cause lies and who can remove it.
    pub fault: Fault,
    /// What to change, or read, to remove the cause.
    pub remedy: Remedy,
    /// The problem of the cluster this is a symptom of ([`ListedProblem::id`]), where the answer
    /// knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caused_by: Option<String>,
    /// For [`DiagnosisKind::WrongPort`], the port to use instead, when the image declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_fix: Option<PortFix>,
    /// The domain it is about, when people may reach that domain all the same: a CDN or a proxy is
    /// in front, or only their own network knows the name. Their browser can tell, over HTTPS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_check: Option<String>,
}

/// What to change, or read, to remove a diagnosis's cause. A client shows each where the person
/// does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum Remedy {
    /// Read the container's log: the program says why it exits or is not ready.
    ReadLogs,
    /// Read the events of the service and its pods.
    ReadEvents,
    /// Read the build: its steps say which failed.
    ReadBuild,
    /// Raise the container's memory limit.
    SetMemory,
    /// Lower the CPU or memory the containers reserve, so a node has room.
    SetRequests,
    /// Run fewer replicas, so the project stays within its quota.
    SetReplicas,
    /// Change the health checks.
    SetHealthChecks,
    /// Change the ports, the Service or the route that sends traffic to it.
    SetNetworking,
    /// Add the variable, Secret or ConfigMap the container reads.
    SetVariables,
    /// Change the disks the containers mount.
    SetStorage,
    /// Change the security settings the containers run with.
    SetSecurity,
    /// Change the object itself, where no form has the field.
    EditObject,
    /// See to the component of the cluster.
    SeeComponents,
    /// See to the node.
    SeeNodes,
}

/// The layer the cause of a failure lies in, so a cluster's fault never reads as the reader's.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum FaultLayer {
    /// The program in the image: it exits, crashes or does not answer.
    Code,
    /// How the service is set up: its command, ports, probes, variables, image name or limits.
    Configuration,
    /// The cluster: its nodes, capacity or quotas.
    Cluster,
    /// A component installed in the cluster, named in [`Fault::component`].
    Component,
    /// A service outside the cluster, named in [`Fault::component`]: an image registry.
    Upstream,
    /// Zeabur itself.
    Zeabur,
    /// Nothing Zeabur reads tells where it lies.
    #[default]
    Unknown,
}

/// Who can remove the cause.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum Fixer {
    /// Whoever may change the service.
    #[default]
    You,
    /// A cluster administrator.
    ClusterAdmin,
    /// Whoever runs the component or upstream service named in [`Fault::component`].
    ComponentOwner,
}

/// Where a failure's cause lies, and who can fix it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Fault {
    /// The layer the cause lies in.
    pub layer: FaultLayer,
    /// The component or upstream service, for [`FaultLayer::Component`] and
    /// [`FaultLayer::Upstream`]. A component is named as Zeabur Catalog names it: the
    /// component (`cert-manager`, `metrics-server`), or the capability (`ingress`) when any of its
    /// components can serve it. Otherwise `cluster-dns`, `node/<name>`, or a registry's host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// Who can fix it.
    pub fixer: Fixer,
}

impl Fault {
    /// A fault in `layer` that `fixer` removes.
    #[must_use]
    pub const fn new(layer: FaultLayer, fixer: Fixer) -> Self {
        Self {
            layer,
            component: None,
            fixer,
        }
    }

    /// This fault, naming `component`.
    #[must_use]
    pub fn of(self, component: impl Into<String>) -> Self {
        Self {
            component: Some(component.into()),
            ..self
        }
    }
}

/// A service a problem reaches.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct AffectedService {
    /// Its id, `projects/<project>/services/<kind>/<name>`.
    pub id: String,
    /// The project.
    pub project: String,
    /// The workload's kind.
    pub kind: crate::WorkloadKind,
    /// The workload's name.
    pub name: String,
    /// Its health. One that is `ok` or `idle` had the problem and runs again.
    pub health: Health,
    /// Restarts, summed over its pods.
    pub restarts: i32,
}

/// A node a problem is on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct AffectedNode {
    /// Its name.
    pub name: String,
    /// How full its memory or disk is, in whole percent, when the problem is about that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u32>,
    /// Since when, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
}

/// One line of a list of what is wrong: one cause, once, with everything it reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ListedProblem {
    /// `problems/component/<name>`, `problems/<kind>` or `problems/<kind>/<node>` for a cause in
    /// the cluster, and
    /// `projects/<project>/problems/<cause>` for one in a project. Stable while the cause lasts.
    pub id: String,
    /// The project whose services cause it; absent for a cause in the cluster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The cause, how much it matters and what to do.
    pub diagnosis: Diagnosis,
    /// What else is wrong with the same nodes, worst first: one sentence each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Message>,
    /// The cause names one of several services in a way that does not hold for the others, so a
    /// client says how many they are instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub names_one: bool,
    /// The services it reaches, sorted by id, as far as the reader could see them.
    pub services: Vec<AffectedService>,
    /// The nodes it is on, worst first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<AffectedNode>,
    /// The public domains it reaches, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub domains: Vec<String>,
    /// Since when, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
}
