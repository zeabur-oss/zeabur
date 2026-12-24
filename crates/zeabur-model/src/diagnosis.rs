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
    /// Too few of its replicas are ready and no other diagnosis explains why: the fallback, so
    /// the raw reason is never the only thing said.
    Unexplained,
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

/// The port a container should use instead: the lowest its image declares.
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

/// One explained failure of a service's container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Diagnosis {
    /// What kind of failure.
    pub kind: DiagnosisKind,
    /// How much it matters.
    pub severity: DiagnosisSeverity,
    /// The container it is about; absent for what is about the service as a whole (traffic,
    /// quota, scheduling, the fallback).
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
    /// Where the cause lies and who can remove it.
    pub fault: Fault,
    /// What to change, or read, to remove the cause.
    pub remedy: Remedy,
    /// The cluster incident this is a symptom of ([`Incident::id`]); set only in answers that
    /// read the incidents too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incident: Option<String>,
    /// For [`DiagnosisKind::WrongPort`], the port to use instead, when the image declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_fix: Option<PortFix>,
    /// What it shares with the diagnoses of other services that fail the same way.
    pub group: DiagnosisGroup,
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

/// What diagnoses of several services share when they fail the same way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DiagnosisGroup {
    /// The same for diagnoses of one kind and cause whose values differ only where they name
    /// the service itself (its container, pods, address, restart count).
    pub key: String,
    /// The cause names the service only by its container, so a group can say it once, with
    /// the container replaced by words for each service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared_cause: bool,
}

impl DiagnosisGroup {
    /// The group of a diagnosis of `kind` with `cause`.
    #[must_use]
    pub fn of(kind: DiagnosisKind, cause: &Message) -> Self {
        let own = |name: &str| OWN_VALUES.contains(&name);
        let shared: Vec<String> = cause
            .params
            .iter()
            .filter(|(name, _)| !own(name))
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        Self {
            key: format!("{kind:?}/{}/{}", cause.key, shared.join("&")),
            shared_cause: cause.params.contains_key("container")
                && cause
                    .params
                    .keys()
                    .all(|name| !own(name) || matches!(name.as_str(), "container" | "restarts")),
        }
    }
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

/// What kind of cluster-side cause an incident is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum IncidentKind {
    /// A component with no ready replica: an ingress controller, cert-manager, cluster DNS or
    /// metrics-server.
    ComponentDown,
    /// A node whose `Ready` condition is not `True`.
    NodeNotReady,
}

/// A service an incident reaches.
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
    /// The kinds of its diagnoses this incident explains, sorted; empty when it shows none yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symptoms: Vec<DiagnosisKind>,
}

/// One cause on the cluster's side with everything it reaches, told once instead of as a
/// separate problem of every service it breaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Incident {
    /// `incidents/<kind>/<name>`, stable while the cause lasts, so diagnoses link to it.
    pub id: String,
    /// What kind of cause.
    pub kind: IncidentKind,
    /// The cause, in one sentence.
    pub cause: Message,
    /// What stops working because of it.
    pub why: Message,
    /// What to do, and who does it.
    pub fix: Message,
    /// Where it lies and who can fix it.
    pub fault: Fault,
    /// The services it reaches, sorted by id, as far as the reader could see them.
    pub services: Vec<AffectedService>,
    /// The public domains it reaches, sorted.
    pub domains: Vec<String>,
    /// The projects it reaches, sorted.
    pub projects: Vec<String>,
    /// The objects and fields it rests on.
    pub evidence: Vec<Evidence>,
    /// Since when, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_failing_the_same_way_share_a_group_apart_from_their_own_names() {
        let pull = |container: &str, image: &str| {
            Message::new("diagnosis.imagePull.cause.notFound")
                .with("container", container)
                .with("image", image)
        };
        let api = DiagnosisGroup::of(DiagnosisKind::ImagePull, &pull("api", "shop:1"));
        let worker = DiagnosisGroup::of(DiagnosisKind::ImagePull, &pull("worker", "shop:1"));
        assert_eq!(api.key, worker.key);
        assert!(api.shared_cause);
        let other = DiagnosisGroup::of(DiagnosisKind::ImagePull, &pull("api", "shop:2"));
        assert_ne!(api.key, other.key);
        let crash = DiagnosisGroup::of(DiagnosisKind::CrashLoop, &pull("api", "shop:1"));
        assert_ne!(api.key, crash.key);
    }

    #[test]
    fn a_cause_that_names_a_pod_is_not_said_once_for_a_group() {
        let restarts = Message::new("diagnosis.crashLoop.cause.exitCode")
            .with("container", "api")
            .with("restarts", "4");
        assert!(DiagnosisGroup::of(DiagnosisKind::CrashLoop, &restarts).shared_cause);
        let pod = restarts.with("pod", "api-1");
        assert!(!DiagnosisGroup::of(DiagnosisKind::CrashLoop, &pod).shared_cause);
        let service = Message::new("diagnosis.unreachable.cause.noService").with("service", "api");
        assert!(!DiagnosisGroup::of(DiagnosisKind::Unreachable, &service).shared_cause);
    }
}
