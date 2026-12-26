//! What each object of a project belongs to, and the relations between the objects.
//! `zeabur-graph` computes them.

use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::health::Health;
use crate::readiness::{Readiness, Reason, Status};
use crate::table::{Table, TableColumnDefinition};
use crate::{LocalObjectRef, RelationKind};

/// The objects of a project: what each belongs to, how they relate, and which belong to nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectPlacement {
    /// Every object of the project, in object order. Generated objects are left out and counted
    /// in [`PlacedObject::generated`] of the object that makes them.
    pub objects: Vec<PlacedObject>,
    /// The relations between the objects, each once, in the order of the object that holds the
    /// field.
    pub relations: Vec<ObjectRelation>,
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

/// An object of a project and what it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PlacedObject {
    /// The object.
    pub object: LocalObjectRef,
    /// Its `apiVersion`.
    pub api_version: String,
    /// Its plural resource name (`deployments`); absent when the cluster does not serve its kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// `metadata.creationTimestamp`; absent for an object that was not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// Another object names it as its owner, but it could not be read: it is gone, or the person
    /// may not read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// What it belongs to: several for a shared object, itself for a root such as a service.
    pub roots: Vec<Root>,
    /// The object that controls it (`metadata.ownerReferences`) and may write it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<LocalObjectRef>,
    /// The objects its controller generates, by kind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated: Vec<Generated>,
    /// Why it has no place; absent when it belongs to anything but itself as a volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unplaced: Option<Unplaced>,
}

/// What a project's objects belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlacementRootKind))]
#[serde(rename_all = "camelCase")]
pub enum RootKind {
    /// A workload that no database operator, `CronJob` or declared object controls.
    Service,
    /// A database operator's database.
    Database,
    /// An object store operator's store.
    ObjectStore,
    /// A persistent volume claim that no database operator controls.
    Volume,
    /// A custom object of an undeclared kind that controls a workload, such as an operator's
    /// application.
    Owner,
}

/// One thing an object belongs to, and the relation that puts it there.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlacementRoot))]
#[serde(rename_all = "camelCase")]
pub struct Root {
    /// What it is.
    pub kind: RootKind,
    /// Its object.
    pub object: LocalObjectRef,
    /// The relation that puts the object there; absent for the root itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<RelationKind>,
    /// The object at the other end of that relation, when it is not the root: an Ingress belongs
    /// to a service through a Service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through: Option<LocalObjectRef>,
}

/// How many objects of one kind a controller generates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = GeneratedObjects))]
#[serde(rename_all = "camelCase")]
pub struct Generated {
    /// Their API group, empty for the core group.
    pub group: String,
    /// Their kind.
    pub kind: String,
    /// How many there are.
    pub count: usize,
}

/// A kind and its API group.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct KindRef {
    /// The API group, empty for the core group.
    pub group: String,
    /// The kind.
    pub kind: String,
}

impl KindRef {
    /// The kind `kind` of `group`.
    #[must_use]
    pub fn new(group: &str, kind: &str) -> Self {
        Self {
            group: group.to_owned(),
            kind: kind.to_owned(),
        }
    }
}

/// Why an object has no place, and what would give it one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Unplaced {
    /// Why.
    pub reason: UnplacedReason,
    /// The relations that would give it a place.
    pub tied_by: Vec<Tie>,
}

/// Why an object belongs to nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UnplacedReason {
    /// No other object names it.
    NotReferenced,
    /// The field that ties it to another object is not set, such as a Service without a selector.
    NamesNothing,
    /// Its selector matches no object.
    SelectsNothing {
        /// The selector's field path; absent when its kind selects without one.
        #[serde(default, rename = "fieldPath", skip_serializing_if = "Option::is_none")]
        field_path: Option<String>,
    },
    /// The object it names does not exist.
    Missing {
        /// The object it names.
        object: LocalObjectRef,
        /// The field that names it.
        #[serde(rename = "fieldPath")]
        field_path: String,
    },
    /// It is tied only to an object that belongs to nothing.
    OnlyTiedTo {
        /// That object.
        object: LocalObjectRef,
    },
    /// The object it names was not read, so it is not known whether it has a place.
    UnreadParent {
        /// The object it names.
        object: LocalObjectRef,
        /// The field that names it.
        #[serde(rename = "fieldPath")]
        field_path: String,
    },
    /// Kinds that could name it were not read, so it is not known whether one does.
    UnreadKinds {
        /// The kinds.
        kinds: Vec<KindRef>,
    },
}

/// A relation that would tie an object to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlacementTie))]
#[serde(rename_all = "camelCase")]
pub struct Tie {
    /// The relation.
    pub kind: RelationKind,
    /// The object's own field that makes it; absent when the field is in the other object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_path: Option<String>,
}

/// A relation between two objects of a project, read from fields of `from`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ObjectRelation {
    /// The object that holds the fields.
    pub from: LocalObjectRef,
    /// The object they name or select.
    pub to: LocalObjectRef,
    /// How `from` relates to `to`.
    pub kind: RelationKind,
    /// The fields of `from`, or of [`ObjectRelation::held_by`]. Empty when `from`'s kind selects
    /// without a field.
    pub field_paths: Vec<String>,
    /// The object that `from` generated and that holds the fields, when `from` does not have them
    /// itself: a database operator's pod, or a pod that an unfinished rollout still runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_by: Option<LocalObjectRef>,
    /// Whether `to` exists.
    pub target: RelationTarget,
}

/// Whether the object a relation names exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum RelationTarget {
    /// It exists.
    Found,
    /// It does not exist.
    Missing,
    /// Its kind was not read.
    Unknown,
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
