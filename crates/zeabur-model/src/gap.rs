//! What a project is missing, with the guidance each finding rests on.

use std::collections::BTreeMap;

use k8s_openapi::api::networking::v1::NetworkPolicy;
use serde::{Deserialize, Serialize};

use crate::attribution::WorkloadRef;
use crate::diagnosis::Message;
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
    /// Create a database that an operator runs, for the data of one that no operator runs.
    CreateDatabase {
        /// The engine, as the create form names it.
        engine: String,
        /// The component of Zeabur Catalog that runs it.
        component: String,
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
    /// The rule's stable id, such as `resource-limits`.
    pub rule: String,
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
