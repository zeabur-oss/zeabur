//! What a project is missing, with the guidance each finding rests on.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use k8s_openapi::api::networking::v1::NetworkPolicy;
use serde::{Deserialize, Serialize};

use crate::attribution::WorkloadRef;
use crate::diagnosis::Message;
use crate::kernel::names::ANNOTATION_SKIPPED_SUGGESTIONS;
use crate::source::ObjectReference;

/// How much a gap matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "openapi", schema(as = GapSeverity))]
pub enum Severity {
    /// Likely to cause an outage or data loss.
    Warning,
    /// Worth doing; nothing breaks without it.
    Advice,
}

/// What a person avoids by acting on a gap, or that it already happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum GapGroup {
    /// Something does not work now: a problem, not a suggestion.
    Broken,
    /// Data can be lost.
    DataLoss,
    /// A service can stop or slow down.
    Outage,
    /// More can reach or do something than it needs to.
    Security,
}

/// The rule a gap comes from. It is in the API by its name in kebab case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum GapRule {
    /// A pod with a fixed node whose claim waits for the scheduler.
    BindingNode,
    /// A `NetworkPolicy` that blocks a connection between two services.
    BlockedConnection,
    /// A claim whose volume is gone.
    ClaimLost,
    /// A mounted file that does not follow its `ConfigMap` or Secret.
    ConfigSubpath,
    /// A `CronJob` whose start deadline is shorter than the check for due runs.
    CronDeadline,
    /// A route whose traffic arrives nowhere.
    DanglingRoute,
    /// A database that no backup schedule covers.
    DatabaseWithoutBackup,
    /// A database without an operator, and without backups.
    DatabaseWithoutOperator,
    /// A Longhorn volume that works with fewer healthy copies than it asks for.
    DegradedVolume,
    /// A `NetworkPolicy` that blocks DNS.
    DnsEgress,
    /// A database whose data is on no persistent volume.
    EphemeralData,
    /// A Longhorn volume without a usable copy, which nothing can mount.
    FaultedVolume,
    /// A container behind a Service without a readiness probe.
    HealthChecks,
    /// An autoscaler that wants more replicas than it may have.
    HpaCapped,
    /// Two autoscalers, or an autoscaler and a KEDA object, on one workload.
    HpaConflict,
    /// An autoscaler that cannot read its metric.
    HpaMetric,
    /// An autoscaler that measures against a request no container sets.
    HpaRequests,
    /// An Ingress that names a port its Service does not have.
    IngressPort,
    /// An Ingress that names a Service the namespace does not have.
    IngressService,
    /// An Ingress of a retired controller.
    IngressToHttproute,
    /// A project in a cluster that ignores `NetworkPolicies`.
    NetworkPolicyNotEnforced,
    /// A service that every pod of the cluster can reach.
    NoNetworkPolicy,
    /// A Deployment whose rollout stays paused.
    PausedRollout,
    /// A disruption budget that lets no pod stop.
    PdbHeadroom,
    /// Two disruption budgets on one pod.
    PdbOverlap,
    /// A project's namespace without the Pod Security `warn` label.
    PodSecurityWarn,
    /// A probe on a named port the container does not declare.
    ProbePort,
    /// A project's namespace without Zeabur's `NetworkPolicy`.
    ProjectWithoutNetworkPolicy,
    /// A container without CPU and memory requests, or without a memory limit.
    ResourceLimits,
    /// An `IngressClass` of a retired controller.
    RetiredIngressController,
    /// A rolling update whose new pod waits for the volume of the old one.
    RolloutVolume,
    /// A Service that selects no pod.
    ServiceSelector,
    /// A `StatefulSet` whose governing Service does not exist.
    StatefulService,
    /// A store from Zeabur Catalog that every pod can query.
    StoreOpen,
    /// A claim that no backup schedule covers.
    VolumeWithoutBackup,
}

impl GapRule {
    /// The name in the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BindingNode => "binding-node",
            Self::BlockedConnection => "blocked-connection",
            Self::ClaimLost => "claim-lost",
            Self::ConfigSubpath => "config-subpath",
            Self::CronDeadline => "cron-deadline",
            Self::DanglingRoute => "dangling-route",
            Self::DatabaseWithoutBackup => "database-without-backup",
            Self::DatabaseWithoutOperator => "database-without-operator",
            Self::DegradedVolume => "degraded-volume",
            Self::DnsEgress => "dns-egress",
            Self::EphemeralData => "ephemeral-data",
            Self::FaultedVolume => "faulted-volume",
            Self::HealthChecks => "health-checks",
            Self::HpaCapped => "hpa-capped",
            Self::HpaConflict => "hpa-conflict",
            Self::HpaMetric => "hpa-metric",
            Self::HpaRequests => "hpa-requests",
            Self::IngressPort => "ingress-port",
            Self::IngressService => "ingress-service",
            Self::IngressToHttproute => "ingress-to-httproute",
            Self::NetworkPolicyNotEnforced => "network-policy-not-enforced",
            Self::NoNetworkPolicy => "no-network-policy",
            Self::PausedRollout => "paused-rollout",
            Self::PdbHeadroom => "pdb-headroom",
            Self::PdbOverlap => "pdb-overlap",
            Self::PodSecurityWarn => "pod-security-warn",
            Self::ProbePort => "probe-port",
            Self::ProjectWithoutNetworkPolicy => "project-without-network-policy",
            Self::ResourceLimits => "resource-limits",
            Self::RetiredIngressController => "retired-ingress-controller",
            Self::RolloutVolume => "rollout-volume",
            Self::ServiceSelector => "service-selector",
            Self::StatefulService => "stateful-service",
            Self::StoreOpen => "store-open",
            Self::VolumeWithoutBackup => "volume-without-backup",
        }
    }

    /// What acting on its findings avoids.
    #[must_use]
    pub const fn group(self) -> GapGroup {
        match self {
            Self::EphemeralData
            | Self::DatabaseWithoutOperator
            | Self::DatabaseWithoutBackup
            | Self::VolumeWithoutBackup => GapGroup::DataLoss,
            Self::ResourceLimits
            | Self::HealthChecks
            | Self::HpaRequests
            | Self::HpaCapped
            | Self::HpaConflict
            | Self::PdbHeadroom
            | Self::PdbOverlap
            | Self::RolloutVolume
            | Self::CronDeadline
            | Self::ConfigSubpath
            | Self::BindingNode
            | Self::IngressToHttproute
            | Self::RetiredIngressController => GapGroup::Outage,
            Self::NoNetworkPolicy
            | Self::ProjectWithoutNetworkPolicy
            | Self::PodSecurityWarn
            | Self::NetworkPolicyNotEnforced
            | Self::StoreOpen => GapGroup::Security,
            Self::DanglingRoute
            | Self::ServiceSelector
            | Self::IngressService
            | Self::IngressPort
            | Self::StatefulService
            | Self::ProbePort
            | Self::HpaMetric
            | Self::ClaimLost
            | Self::DegradedVolume
            | Self::FaultedVolume
            | Self::PausedRollout
            | Self::DnsEgress
            | Self::BlockedConnection => GapGroup::Broken,
        }
    }
}

impl fmt::Display for GapRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A public source a rule rests on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Citation {
    /// The document's title.
    pub title: String,
    /// Where to read it.
    pub url: String,
}

/// How a gap is closed, and what it is closed on.
///
/// A case that changes a container carries the values its plan sets. They are absent when a person
/// must choose them on the workload's page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Fix {
    /// Set a container's CPU and memory.
    SetResources {
        /// The container's workload.
        workload: WorkloadRef,
        /// What the plan sets.
        values: ResourceValues,
    },
    /// Add a readiness check to a container.
    AddReadinessCheck {
        /// The container's workload.
        workload: WorkloadRef,
        /// What the plan sets.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        values: Option<ReadinessValues>,
    },
    /// Mount a new disk in a container.
    AddVolume {
        /// The container's workload.
        workload: WorkloadRef,
        /// What the plan sets.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        values: Option<VolumeValues>,
    },
    /// Create a NetworkPolicy that lets one service reach another.
    AllowConnection {
        /// The id of the service that connects.
        from: String,
        /// The id of the service it connects to.
        to: String,
        /// The workload the policy selects, on the side that blocks the connection.
        workload: WorkloadRef,
        /// The policy to create.
        #[cfg_attr(feature = "openapi", schema(value_type = crate::object_schema::KubeObject))]
        policy: Box<NetworkPolicy>,
    },
    /// Create the NetworkPolicies the project lacks.
    CreatePolicies {
        /// The policies to create.
        #[cfg_attr(feature = "openapi", schema(value_type = Vec<crate::object_schema::KubeObject>))]
        policies: Vec<NetworkPolicy>,
    },
    /// Set the Pod Security `warn` label on the project's Namespace.
    WarnRestricted,
    /// Create the NetworkPolicy of a store from Zeabur Catalog.
    FenceStore {
        /// The store, by the name of its policy.
        store: String,
    },
    /// Schedule backups of a database.
    BackUpDatabase {
        /// The database's `Cluster`.
        database: String,
    },
    /// Schedule K8up backups of a claim.
    BackUpVolume {
        /// The claim.
        claim: String,
        /// The workload that mounts it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workload: Option<WorkloadRef>,
    },
    /// Schedule Velero backups, which cover the whole cluster.
    BackUpCluster,
    /// Read the state of a claim's volume and its copies.
    SeeVolumeHealth {
        /// The claim.
        claim: String,
        /// The workload that mounts it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workload: Option<WorkloadRef>,
    },
    /// Install a component from Zeabur Catalog.
    InstallComponent {
        /// The component's id.
        component: String,
    },
    /// Replace an Ingress with an `HTTPRoute`.
    MoveToHttpRoute {
        /// The Ingress.
        ingress: String,
    },
    /// Change where a route leads.
    EditRoute {
        /// `Ingress` or `HTTPRoute`.
        kind: String,
        /// The route's name.
        route: String,
    },
    /// Create a database that an operator runs, to copy the data into.
    CreateDatabase {
        /// The engine, as the create form names it.
        engine: String,
        /// The component from Zeabur Catalog that runs it.
        component: String,
    },
    /// Give the cluster a network plugin that enforces NetworkPolicies.
    EnforceNetworkPolicies,
    /// A person decides; the gap's message and citations say about what.
    Manual,
}

/// CPU and memory requests and limits: what the container sets, and starting values for what it
/// does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ResourceValues {
    /// The container.
    pub container: String,
    /// Requests, by resource (`cpu`, `memory`).
    pub requests: BTreeMap<String, String>,
    /// Limits, the same way.
    pub limits: BTreeMap<String, String>,
    /// The memory the container uses now, in bytes, on the pod that uses the most. The suggested
    /// memory rests on it. Absent when nothing measured it: the memory is a starting value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_used_bytes: Option<u64>,
}

/// A TCP readiness check on the port the Service sends traffic to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReadinessValues {
    /// The container.
    pub container: String,
    /// The port.
    pub port: i32,
    /// Seconds between checks.
    pub period_seconds: i32,
}

/// A new disk mounted at a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct VolumeValues {
    /// The container.
    pub container: String,
    /// Where the container sees the disk.
    pub mount_path: String,
    /// The disk's size, a Kubernetes quantity.
    pub size: String,
}

/// One finding of a rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    /// The rule that found it.
    pub rule: GapRule,
    /// How much it matters.
    pub severity: Severity,
    /// The object, or field of it, the finding is about.
    pub subject: ObjectReference,
    /// The service it concerns, by id, when it concerns one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// What is missing, in one sentence.
    pub message: Message,
    /// How to close it.
    pub fix: Fix,
    /// The guidance the rule rests on.
    pub citations: Vec<Citation>,
}

impl Gap {
    /// What a person skips the rule for: the service, else the object, as `Kind/name`.
    #[must_use]
    pub fn about(&self) -> String {
        // A service's id ends in its kind and its name.
        let service = self.service.as_deref().and_then(|id| {
            let mut parts = id.rsplit('/');
            let (name, kind) = (parts.next()?, crate::WorkloadKind::parse(parts.next()?)?);
            Some(format!("{}/{name}", kind.as_str()))
        });
        service.unwrap_or_else(|| format!("{}/{}", self.subject.kind, self.subject.name))
    }
}

/// The suggestions of a project that a person skipped, as the project's Namespace keeps them. Each
/// is one rule for one service or object, so a new service with the same gap is listed again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkippedSuggestions(BTreeSet<String>);

impl SkippedSuggestions {
    /// What the Namespace's annotations hold. Text that is not `rule/Kind/name` is left out, and
    /// the next change of the annotation removes it.
    #[must_use]
    pub fn from_annotations(annotations: Option<&BTreeMap<String, String>>) -> Self {
        let kept = annotations.and_then(|a| a.get(ANNOTATION_SKIPPED_SUGGESTIONS));
        Self(
            kept.into_iter()
                .flat_map(|entries| entries.split(','))
                .map(str::trim)
                .filter(|entry| entry.split('/').filter(|part| !part.is_empty()).count() == 3)
                .map(str::to_owned)
                .collect(),
        )
    }

    /// The annotation's value; `None` when nothing is skipped.
    #[must_use]
    pub fn annotation(&self) -> Option<String> {
        (!self.0.is_empty()).then(|| {
            self.0
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(",")
        })
    }

    /// Skips `rule` for `about` ([`Gap::about`]), or lists it again.
    pub fn set(&mut self, rule: GapRule, about: &str, skipped: bool) {
        let entry = format!("{rule}/{about}");
        if skipped {
            self.0.insert(entry);
        } else {
            self.0.remove(&entry);
        }
    }

    /// Whether `gap` is skipped. What is broken never is.
    #[must_use]
    pub fn contains(&self, gap: &Gap) -> bool {
        gap.rule.group() != GapGroup::Broken
            && self.0.contains(&format!("{}/{}", gap.rule, gap.about()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What does not work now is a problem on the project's page. The rest is a suggestion.
    #[test]
    fn a_rule_that_finds_what_is_broken_now_is_no_suggestion() {
        let broken = [
            GapRule::DanglingRoute,
            GapRule::ServiceSelector,
            GapRule::IngressService,
            GapRule::IngressPort,
            GapRule::StatefulService,
            GapRule::ProbePort,
            GapRule::HpaMetric,
            GapRule::ClaimLost,
            GapRule::DegradedVolume,
            GapRule::FaultedVolume,
            GapRule::PausedRollout,
            GapRule::DnsEgress,
            GapRule::BlockedConnection,
        ];
        let suggestions = [
            (GapRule::EphemeralData, GapGroup::DataLoss),
            (GapRule::VolumeWithoutBackup, GapGroup::DataLoss),
            (GapRule::ResourceLimits, GapGroup::Outage),
            (GapRule::HealthChecks, GapGroup::Outage),
            (GapRule::PdbHeadroom, GapGroup::Outage),
            (GapRule::ProjectWithoutNetworkPolicy, GapGroup::Security),
            (GapRule::PodSecurityWarn, GapGroup::Security),
            (GapRule::NetworkPolicyNotEnforced, GapGroup::Security),
        ];
        for rule in broken {
            assert_eq!(rule.group(), GapGroup::Broken, "{rule}");
        }
        for (rule, group) in suggestions {
            assert_eq!(rule.group(), group, "{rule}");
        }
    }
}
