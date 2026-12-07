//! Where each object of a project belongs: under a service, database or volume and on one of its
//! tabs, or in Other resources. `zeabur-graph` computes it.

use serde::{Deserialize, Serialize};

use crate::LocalObjectRef;
use crate::health::Health;
use crate::readiness::{Readiness, Reason, Status};
use crate::table::{Table, TableColumnDefinition};

/// The objects of a project, placed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectPlacement {
    /// The services, databases and volumes, in object order.
    pub roots: Vec<PlacedRoot>,
    /// The objects that belong to no root, in object order.
    pub other: Vec<OtherResource>,
    /// The columns `kubectl get` prints for each kind in [`ProjectPlacement::other`]; a kind that
    /// was not read as a Table has none.
    pub columns: Vec<KindColumns>,
}

impl ProjectPlacement {
    /// Adds the columns of the kind `api_version` `kind` and each of its objects' cells from
    /// `table`, the kind's list in Table form.
    pub fn add_table(&mut self, api_version: &str, kind: &str, table: Table) {
        let table = table.printed();
        let mut any = false;
        for item in &mut self.other {
            if item.api_version != api_version || item.object.kind != kind {
                continue;
            }
            if let Some(row) = table.rows.iter().find(|r| r.name == item.object.name) {
                item.cells.clone_from(&row.cells);
                any = true;
            }
        }
        if any {
            self.columns.push(KindColumns {
                api_version: api_version.to_owned(),
                kind: kind.to_owned(),
                columns: table.column_definitions,
            });
        }
    }
}

/// The columns of one kind of Other resources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct KindColumns {
    /// The kind's `apiVersion`.
    pub api_version: String,
    /// The kind.
    pub kind: String,
    /// Its CRD's printer columns after `Name`, or `Age` when it declares none.
    pub columns: Vec<TableColumnDefinition>,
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
    /// The worst health of its tabs; `Idle` when no tab has a known readiness.
    pub health: Health,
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
    /// The worst health of the items that count; `Idle` when none has a known readiness.
    pub health: Health,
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
    /// Its own readiness; `None` when Zeabur cannot judge it.
    pub readiness: Option<Readiness>,
    /// Whether it is a run, such as a one-off backup.
    pub run: bool,
    /// Whether it counts toward the tab's health: `false` for a run that is not the newest of its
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
    /// Its readiness; `None` when Zeabur cannot judge it.
    pub readiness: Option<Readiness>,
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
    /// Its readiness; `None` when Zeabur cannot judge it.
    pub readiness: Option<Readiness>,
    /// What its status dot shows: its readiness, `Idle` when there is none.
    pub health: Health,
    /// Its value in each of its kind's [`KindColumns`], as `kubectl get` prints it; `None` for
    /// `<none>`. Empty when its kind has no columns.
    pub cells: Vec<Option<String>>,
}

/// The worse of two readinesses: failed, then in progress, then current. An unknown readiness
/// is never worse than a known one.
#[must_use]
pub const fn worst(a: Option<Readiness>, b: Option<Readiness>) -> Option<Readiness> {
    const fn rank(status: Status) -> u8 {
        match status {
            Status::Current => 0,
            Status::InProgress => 1,
            Status::Failed => 2,
        }
    }
    match (a, b) {
        (Some(a), Some(b)) => Some(if rank(b.status) > rank(a.status) {
            b
        } else {
            a
        }),
        (a, None) => a,
        (None, b) => b,
    }
}

/// What a status dot shows for `readiness`: `Idle` when Zeabur cannot judge it.
#[must_use]
pub const fn health(readiness: Option<Readiness>) -> Health {
    match readiness {
        Some(Readiness {
            status: Status::Current,
            ..
        }) => Health::Ok,
        Some(Readiness {
            status: Status::InProgress,
            ..
        }) => Health::Progress,
        Some(Readiness {
            status: Status::Failed,
            ..
        }) => Health::Fail,
        None => Health::Idle,
    }
}

/// [`health`] for an object whose controller always writes a `Ready` condition: one without it
/// is not observed yet, so it is in progress rather than ok.
#[must_use]
pub const fn health_once_ready(readiness: Option<Readiness>) -> Health {
    match readiness {
        Some(Readiness {
            status: Status::Current,
            reason: Reason::NoReadyCondition,
        }) => Health::Progress,
        _ => health(readiness),
    }
}
