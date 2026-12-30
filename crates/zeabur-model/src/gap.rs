//! What a project is missing, with the guidance each finding rests on.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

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
    /// A server outage can interrupt service.
    Availability,
    /// More can reach or do something than it needs to.
    Security,
}

/// The rule a gap comes from. It is in the API by its name in kebab case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum GapRule {
    /// A `NetworkPolicy` that blocks a connection between two services.
    BlockedConnection,
    /// A `Build` whose deletion waits for Zeabur Builder.
    BuildNotDeleted,
    /// Projects without a grant to Zeabur Builder.
    BuildsPermission,
    /// A claim whose volume is gone.
    ClaimLost,
    /// A route whose traffic arrives nowhere.
    DanglingRoute,
    /// A database that no backup schedule covers.
    DatabaseWithoutBackup,
    /// A Longhorn volume that works with fewer healthy copies than it asks for.
    DegradedVolume,
    /// A `NetworkPolicy` that blocks DNS.
    DnsEgress,
    /// A database whose data is on no persistent volume.
    EphemeralData,
    /// A Longhorn volume without a usable copy, which nothing can mount.
    FaultedVolume,
    /// An autoscaler that cannot read its metric.
    HpaMetric,
    /// A project in a cluster that ignores `NetworkPolicies`.
    NetworkPolicyNotEnforced,
    /// A service that every pod of the cluster can reach.
    NoNetworkPolicy,
    /// A Deployment whose rollout stays paused.
    PausedRollout,
    /// A project's namespace without the Pod Security `warn` label.
    PodSecurityWarn,
    /// A project's namespace without Zeabur's `NetworkPolicy`.
    ProjectWithoutNetworkPolicy,
    /// An `IngressClass` of a retired controller.
    RetiredIngressController,
    /// A Service that selects no pod and belongs to no workload.
    ServiceSelector,
    /// A store from Zeabur Catalog that every pod can query.
    StoreOpen,
    /// A store from Zeabur Catalog whose policy is not the one Zeabur writes.
    StorePolicy,
    /// New volumes could have more copies.
    LonghornCopies,
    /// Another replica could serve traffic.
    TraefikReplicas,
    /// A claim that no backup schedule covers.
    VolumeWithoutBackup,
}

impl GapRule {
    /// The name in the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BlockedConnection => "blocked-connection",
            Self::BuildNotDeleted => "build-not-deleted",
            Self::BuildsPermission => "builds-permission",
            Self::ClaimLost => "claim-lost",
            Self::DanglingRoute => "dangling-route",
            Self::DatabaseWithoutBackup => "database-without-backup",
            Self::DegradedVolume => "degraded-volume",
            Self::DnsEgress => "dns-egress",
            Self::EphemeralData => "ephemeral-data",
            Self::FaultedVolume => "faulted-volume",
            Self::HpaMetric => "hpa-metric",
            Self::NetworkPolicyNotEnforced => "network-policy-not-enforced",
            Self::NoNetworkPolicy => "no-network-policy",
            Self::PausedRollout => "paused-rollout",
            Self::PodSecurityWarn => "pod-security-warn",
            Self::ProjectWithoutNetworkPolicy => "project-without-network-policy",
            Self::RetiredIngressController => "retired-ingress-controller",
            Self::ServiceSelector => "service-selector",
            Self::StoreOpen => "store-open",
            Self::LonghornCopies => "longhorn-copies",
            Self::TraefikReplicas => "traefik-replicas",
            Self::StorePolicy => "store-policy",
            Self::VolumeWithoutBackup => "volume-without-backup",
        }
    }

    /// What acting on its findings avoids.
    #[must_use]
    pub const fn group(self) -> GapGroup {
        match self {
            Self::EphemeralData | Self::DatabaseWithoutBackup | Self::VolumeWithoutBackup => {
                GapGroup::DataLoss
            }
            Self::LonghornCopies | Self::TraefikReplicas => GapGroup::Availability,
            Self::NoNetworkPolicy
            | Self::ProjectWithoutNetworkPolicy
            | Self::PodSecurityWarn
            | Self::NetworkPolicyNotEnforced
            | Self::BuildsPermission
            | Self::StoreOpen
            | Self::StorePolicy
            | Self::RetiredIngressController => GapGroup::Security,
            Self::DanglingRoute
            | Self::ServiceSelector
            | Self::HpaMetric
            | Self::ClaimLost
            | Self::DegradedVolume
            | Self::FaultedVolume
            | Self::PausedRollout
            | Self::DnsEgress
            | Self::BuildNotDeleted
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

/// Where a gap is closed, and on which object. It holds no value that a person would have to
/// check: the form that it opens asks for those.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Fix {
    /// Grant Builder its role in each project that lacks it.
    AllowBuilds,
    /// Let one service reach another, where the connection rules of `workload` are.
    AllowConnection {
        /// The id of the service that connects.
        from: String,
        /// The id of the service it connects to.
        to: String,
        /// The workload the policy selects, on the side that blocks the connection.
        workload: WorkloadRef,
    },
    /// Choose who can connect to the project, in its settings.
    LimitConnections,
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
    /// Review a suggested value in the component's settings.
    ReviewSetting {
        /// The component's id.
        component: String,
        /// The input in the catalog.
        input: String,
        /// The proposed value.
        value: i64,
    },
    /// Install a component from Zeabur Catalog.
    InstallComponent {
        /// The component's id.
        component: String,
    },
    /// Change where a route leads.
    EditRoute {
        /// `Ingress` or `HTTPRoute`.
        kind: String,
        /// The route's name.
        route: String,
    },
    /// Finish the deletion of a `Build` without Zeabur Builder. Its images stay.
    FinishBuildDeletion {
        /// The `Build`.
        build: String,
    },
    /// Give the cluster a network plugin that enforces NetworkPolicies.
    EnforceNetworkPolicies,
    /// A person decides; the gap's message and citations say about what.
    Manual,
}

/// One finding of a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
            GapRule::HpaMetric,
            GapRule::ClaimLost,
            GapRule::DegradedVolume,
            GapRule::FaultedVolume,
            GapRule::PausedRollout,
            GapRule::DnsEgress,
            GapRule::BuildNotDeleted,
            GapRule::BlockedConnection,
        ];
        let suggestions = [
            (GapRule::EphemeralData, GapGroup::DataLoss),
            (GapRule::VolumeWithoutBackup, GapGroup::DataLoss),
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
