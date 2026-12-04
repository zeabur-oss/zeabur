//! Where each object of a project belongs: under a service, database or volume and on one of its
//! tabs, or in Other resources. `zeabur-graph` computes it.

use serde::{Deserialize, Serialize};

use crate::LocalObjectRef;
use crate::readiness::Status;

/// The objects of a project, placed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectPlacement {
    /// The services, databases and volumes, in object order.
    pub roots: Vec<PlacedRoot>,
    /// The objects that belong to no root, in object order.
    pub other: Vec<OtherResource>,
}

/// A service, database or volume and its tabs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PlacedRoot {
    /// The object.
    pub object: LocalObjectRef,
    /// What it is.
    pub role: RootRole,
    /// The worst state of its tabs; `None` when no tab has a known state.
    pub state: Option<Status>,
    /// The tabs with objects, in [`Capability`] order.
    pub tabs: Vec<Tab>,
}

/// What a root is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum RootRole {
    /// A workload, or an object that controls one.
    Service,
    /// A database operator's database object.
    Database,
    /// A persistent volume claim that no other object controls.
    Volume,
}

/// A tab of a service, database or volume. Zeabur owns this list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlacementCapability))]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    /// Backups and restores.
    Backups,
    /// Domains and routes.
    Domains,
    /// Replica counts and autoscalers.
    Scaling,
    /// Environment variables and configuration.
    Variables,
    /// Jobs and other runs.
    Runs,
}

/// One tab of a root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    /// Which tab.
    pub capability: Capability,
    /// The worst state of the items that count; `None` when none has a known state.
    pub state: Option<Status>,
    /// The objects on it, in object order.
    pub items: Vec<PlacedItem>,
}

/// An object on a tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PlacedItem {
    /// The object.
    pub object: LocalObjectRef,
    /// The object it names as its parent, when that is not the root, such as a volume of the
    /// root that a backup schedule selects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<LocalObjectRef>,
    /// Why it is here.
    pub rule: PlacementRule,
    /// Its own state; `None` when Zeabur cannot judge it.
    pub state: Option<Status>,
    /// Whether it is a run, such as a one-off backup.
    pub run: bool,
    /// Whether it counts toward the tab's state: `false` for a run that is not the newest of its
    /// kind on the tab.
    pub counts: bool,
    /// The runs it made, newest first; only the newest of each kind counts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<PlacedRun>,
}

/// Why an object is on a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum PlacementRule {
    /// The root controls it, through its controller owner references.
    Owner,
    /// Its component's catalog declaration names the parent.
    Declared,
    /// A reference of a built-in kind: an Ingress backend, a `HorizontalPodAutoscaler` or
    /// `PodDisruptionBudget` target, an environment variable source.
    Core,
}

/// A run an item made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PlacedRun {
    /// The run.
    pub object: LocalObjectRef,
    /// Its state; `None` when Zeabur cannot judge it.
    pub state: Option<Status>,
    /// Whether it is the newest run of its kind, the one that counts.
    pub counts: bool,
}

/// An object that belongs to no root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct OtherResource {
    /// The object.
    pub object: LocalObjectRef,
    /// Its `apiVersion`.
    pub api_version: String,
    /// Its state; `None` when Zeabur cannot judge it.
    pub state: Option<Status>,
}

/// The worse of two states: failed, then in progress, then current. An unknown state is never
/// worse than a known one.
#[must_use]
pub const fn worst(a: Option<Status>, b: Option<Status>) -> Option<Status> {
    const fn rank(status: Status) -> u8 {
        match status {
            Status::Current => 0,
            Status::InProgress => 1,
            Status::Failed => 2,
        }
    }
    match (a, b) {
        (Some(a), Some(b)) => Some(if rank(b) > rank(a) { b } else { a }),
        (a, None) => a,
        (None, b) => b,
    }
}
