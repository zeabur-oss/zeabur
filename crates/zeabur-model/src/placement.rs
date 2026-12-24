//! The custom objects of a project that belong to no service, database or volume.
//! `zeabur-graph` computes them.

use serde::{Deserialize, Serialize};

use crate::LocalObjectRef;
use crate::health::Health;
use crate::readiness::{Readiness, Reason, Status};
use crate::table::{Table, TableColumnDefinition};

/// The Other resources of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectPlacement {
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

/// What a custom object does for its project. Zeabur owns this list.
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

/// An object that belongs to no service, database or volume.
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
