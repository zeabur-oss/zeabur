//! Which of a snapshot's custom objects belong to no service, database or volume: Other
//! resources.
//!
//! An object belongs to one when the first of these puts it there:
//!
//! 1. Its controller owner reference [k8s-owners]: it stays with its owner, and the top of the
//!    chain decides.
//! 2. The catalog's declaration for its `apiVersion` and kind: the field that names its parent in
//!    its own namespace. The parent's root is the object's root.
//! 3. A reference of a built-in kind ([`crate::relations`]): an Ingress routes to the workload, a
//!    `HorizontalPodAutoscaler` or `PodDisruptionBudget` targets it, a ConfigMap or Secret is an
//!    environment variable source or a volume. This also places an object that has an owner, such
//!    as the Secret a database operator creates for an app to read. The top of its owner chain goes
//!    with it: an `ExternalSecret` goes with the Secret it writes.
//!
//! A declared object, or an owner read through discovery, that none of them puts anywhere is in
//! Other resources. So is one whose parent the snapshot does not hold, such as one created first;
//! a later snapshot that holds the parent places it.
//!
//! An object's readiness is kstatus's [`readiness::generic`].
//!
//! [k8s-owners]: https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::Resource;
use k8s_openapi::api::core::v1::{ConfigMap, PersistentVolumeClaim, Secret};
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
#[expect(
    clippy::disallowed_types,
    reason = "the graph reads objects of any kind as on the wire"
)]
use serde_json::Value;
use zeabur_catalog_format::placement::{
    Capability, NameField, Parent, Placement as Declaration, RefField, Selects,
};
use zeabur_model::adapters::operators::database_engine;
use zeabur_model::adapters::{api_group, selector};
use zeabur_model::placement::{OtherResource, ProjectPlacement, health};
use zeabur_model::readiness::{self, Readiness};
use zeabur_model::{LocalObjectRef, RelationKind, WorkloadKind};

use crate::attribution::relations_of;
use crate::ownership::{ObjectKey, OwnerGraph, read_objects};
use crate::{Snapshot, workloads};

/// The kinds of a service root: a workload's.
const WORKLOADS: [(&str, &str); 5] = [
    ("apps", "Deployment"),
    ("apps", "StatefulSet"),
    ("apps", "DaemonSet"),
    ("batch", "CronJob"),
    ("batch", "Job"),
];

/// The Other resources of `snapshot`, by `declarations`.
#[must_use]
pub fn place(snapshot: &Snapshot, declarations: &[Declaration]) -> ProjectPlacement {
    Placer::new(snapshot, declarations).place()
}

/// What one object of the snapshot says about itself.
#[expect(
    clippy::disallowed_types,
    reason = "an object of a kind the catalogue declares, read only at the paths it names"
)]
struct Facts<'a> {
    metadata: &'a ObjectMeta,
    /// Its `apiVersion`, for a custom object; empty for one of the built-in lists.
    api_version: String,
    readiness: Option<Readiness>,
    /// Its declaration, for an object of a declared kind.
    declaration: Option<&'a Declaration>,
    /// The object, for the fields a declaration names.
    ///
    /// Edge: an object of a kind the catalogue declares, read only at the paths it names.
    object: Option<&'a Value>,
    /// From discovery, or of a declared kind, rather than one of the snapshot's built-in lists.
    custom: bool,
}

struct Placer<'a> {
    snapshot: &'a Snapshot,
    graph: OwnerGraph,
    facts: BTreeMap<ObjectKey, Facts<'a>>,
    /// The objects read, by group, kind and name.
    named: BTreeMap<(String, String, String), ObjectKey>,
    /// The roots of the workloads.
    workload_roots: BTreeSet<ObjectKey>,
}

impl<'a> Placer<'a> {
    fn new(snapshot: &'a Snapshot, declarations: &'a [Declaration]) -> Self {
        let graph = OwnerGraph::new(snapshot);
        let mut facts = BTreeMap::new();
        for (key, metadata) in read_objects(snapshot) {
            facts.insert(
                key,
                Facts {
                    metadata,
                    api_version: String::new(),
                    readiness: None,
                    declaration: None,
                    object: None,
                    custom: false,
                },
            );
        }
        for declared in &snapshot.declared {
            let key = ObjectKey::of_meta(&declared.api_version, &declared.kind, &declared.metadata);
            let declaration = declarations.iter().find(|d| {
                d.api_version == declared.api_version
                    && d.kind == declared.kind
                    && d.capability != Capability::Unknown
            });
            facts.insert(
                key,
                Facts {
                    metadata: &declared.metadata,
                    api_version: declared.api_version.clone(),
                    readiness: Some(
                        readiness::generic(&declared.metadata, &declared.status).readiness,
                    ),
                    declaration,
                    object: Some(&declared.object),
                    custom: true,
                },
            );
        }
        for owner in &snapshot.owners {
            let key = ObjectKey::of_meta(&owner.api_version, &owner.kind, &owner.metadata);
            if facts.contains_key(&key) {
                continue;
            }
            let Some(status) = &owner.status else {
                continue;
            };
            facts.insert(
                key,
                Facts {
                    metadata: &owner.metadata,
                    api_version: owner.api_version.clone(),
                    readiness: Some(readiness::generic(&owner.metadata, status).readiness),
                    declaration: None,
                    object: None,
                    custom: true,
                },
            );
        }
        let named = facts
            .keys()
            .map(|key| {
                (
                    (key.group.clone(), key.kind.clone(), key.name.clone()),
                    key.clone(),
                )
            })
            .collect();
        let workload_roots = graph
            .nodes()
            .filter(|key| WORKLOADS.iter().any(|(group, kind)| is(key, group, kind)))
            .map(|key| graph.root(key).clone())
            .collect();
        Self {
            snapshot,
            graph,
            facts,
            named,
            workload_roots,
        }
    }

    fn place(&self) -> ProjectPlacement {
        let core = self.core_parents();
        let mut other = Vec::new();
        for key in self.graph.roots() {
            if self.is_root(key) || !self.graph.is_read(key) {
                continue;
            }
            let Some(facts) = self.facts.get(key).filter(|f| f.custom) else {
                continue;
            };
            let parents = self
                .declared_parents(key)
                .or_else(|| core.get(key).cloned());
            if parents
                .into_iter()
                .flatten()
                .any(|parent| self.is_root(self.graph.root(&parent)))
            {
                continue;
            }
            other.push(OtherResource {
                object: local(key),
                api_version: facts.api_version.clone(),
                readiness: facts.readiness,
                health: health(facts.readiness),
                cells: Vec::new(),
            });
        }
        other.sort_by(|a, b| a.object.cmp(&b.object));
        ProjectPlacement {
            other,
            columns: Vec::new(),
        }
    }

    /// Whether `key` is what other objects belong to: a database operator's database, a claim, a
    /// workload or a custom object that controls one. An object of a declared kind is placed
    /// instead, even when it controls a workload.
    fn is_root(&self, key: &ObjectKey) -> bool {
        database_engine(&key.group, &key.kind).is_some()
            || self.declaration(key).is_none()
                && (is(
                    key,
                    PersistentVolumeClaim::GROUP,
                    PersistentVolumeClaim::KIND,
                ) || self.workload_roots.contains(key))
    }

    fn declaration(&self, key: &ObjectKey) -> Option<&'a Declaration> {
        self.facts.get(key).and_then(|facts| facts.declaration)
    }

    /// The parents the declaration of `key` names; `None` when it has no declaration or names
    /// no parent the snapshot holds.
    fn declared_parents(&self, key: &ObjectKey) -> Option<Vec<ObjectKey>> {
        let facts = self.facts.get(key)?;
        let parent = facts.declaration?.parent.as_ref()?;
        let parents = self.parents(parent, facts.object?);
        (!parents.is_empty()).then_some(parents)
    }

    /// The objects `parent` names in `object`.
    ///
    /// Edge: `object` is of a declared kind; the declaration names the fields to read.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "`object` is of a declared kind; the declaration names the fields to read"
    )]
    fn parents(&self, parent: &Parent, object: &Value) -> Vec<ObjectKey> {
        if let Some(NameField {
            path,
            api_version,
            kind,
        }) = &parent.name
        {
            return field(object, path)
                .and_then(Value::as_str)
                .and_then(|name| self.find(api_group(api_version), kind, name))
                .into_iter()
                .collect();
        }
        if let Some(RefField { path, default }) = &parent.reference {
            let Some(reference) = field(object, path) else {
                return Vec::new();
            };
            let member = |name: &str| reference.get(name).and_then(Value::as_str);
            let group = member("group")
                .or_else(|| member("apiVersion").map(api_group))
                .or_else(|| default.api_version.as_deref().map(api_group));
            let kind = member("kind").or(default.kind.as_deref());
            return match (group, kind, member("name")) {
                (Some(group), Some(kind), Some(name)) => {
                    self.find(group, kind, name).into_iter().collect()
                }
                _ => Vec::new(),
            };
        }
        if let Some(selects) = &parent.selects {
            return self.selected(selects, object);
        }
        Vec::new()
    }

    /// The objects of the kind `selects` names that `object` selects.
    ///
    /// Edge: `object` is of a declared kind; the declaration names the selector field.
    #[expect(
        clippy::disallowed_types,
        reason = "`object` is of a declared kind; the declaration names the selector field"
    )]
    fn selected(&self, selects: &Selects, object: &Value) -> Vec<ObjectKey> {
        let at = selects
            .selectors_path
            .as_deref()
            .and_then(|path| field(object, path));
        let selectors: Option<Vec<LabelSelector>> = match at {
            None | Some(Value::Null) => Some(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| serde_json::from_value(item.clone()).ok())
                .collect(),
            Some(one) => serde_json::from_value(one.clone()).ok().map(|s| vec![s]),
        };
        // A selector the reader cannot parse selects nothing.
        let Some(selectors) = selectors else {
            return Vec::new();
        };
        let group = api_group(&selects.api_version);
        let empty = BTreeMap::new();
        self.facts
            .iter()
            .filter(|(key, _)| is(key, group, &selects.kind))
            .filter(|(_, facts)| {
                let annotations = facts.metadata.annotations.as_ref().unwrap_or(&empty);
                selects
                    .match_annotations
                    .iter()
                    .all(|(k, v)| annotations.get(k) == Some(v))
            })
            .filter(|(_, facts)| {
                let labels = facts.metadata.labels.as_ref().unwrap_or(&empty);
                selectors.is_empty() || selectors.iter().any(|s| selector::matches(s, labels))
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    fn find(&self, group: &str, kind: &str, name: &str) -> Option<ObjectKey> {
        self.named
            .get(&(group.to_owned(), kind.to_owned(), name.to_owned()))
            .cloned()
    }

    /// The workloads each object of a built-in kind references, and those of the top of its
    /// owner chain.
    fn core_parents(&self) -> BTreeMap<ObjectKey, Vec<ObjectKey>> {
        let mut out: BTreeMap<ObjectKey, Vec<ObjectKey>> = BTreeMap::new();
        for relation in relations_of(self.snapshot, &workloads(self.snapshot), &self.graph) {
            let object = &relation.object;
            let config = object.group.is_empty()
                && (object.kind == ConfigMap::KIND || object.kind == Secret::KIND);
            let places = match relation.kind {
                RelationKind::Route | RelationKind::ScaleTarget => true,
                RelationKind::Selector => {
                    object.group == PodDisruptionBudget::GROUP
                        && object.kind == PodDisruptionBudget::KIND
                }
                RelationKind::EnvReference | RelationKind::EnvImport | RelationKind::Volume => {
                    config
                }
                RelationKind::ClaimTemplate
                | RelationKind::ImagePullSecret
                | RelationKind::Owner
                | RelationKind::ThroughOwner => false,
            };
            let workload = relation.workload.kind;
            let (true, Some(object), Some(workload)) = (
                places,
                self.find(&object.group, &object.kind, &object.name),
                self.find(
                    group_of(workload),
                    workload.as_str(),
                    &relation.workload.name,
                ),
            ) else {
                continue;
            };
            out.entry(object).or_default().push(workload);
        }
        let tops: Vec<(ObjectKey, Vec<ObjectKey>)> = out
            .iter()
            .filter_map(|(key, parents)| {
                let top = self.graph.root(key);
                (top != key).then(|| (top.clone(), parents.clone()))
            })
            .collect();
        for (top, parents) in tops {
            out.entry(top).or_default().extend(parents);
        }
        out
    }
}

fn is(key: &ObjectKey, group: &str, kind: &str) -> bool {
    key.group == group && key.kind == kind
}

fn local(key: &ObjectKey) -> LocalObjectRef {
    LocalObjectRef::new(&key.group, &key.kind, &key.name)
}

const fn group_of(kind: WorkloadKind) -> &'static str {
    match kind {
        WorkloadKind::CronJob | WorkloadKind::Job => "batch",
        WorkloadKind::DaemonSet | WorkloadKind::Deployment | WorkloadKind::StatefulSet => "apps",
    }
}

/// The value at a dot-delimited field `path` of `object`.
///
/// Edge: `path` comes from a catalogue declaration, so the field has no type here.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "`path` comes from a catalogue declaration, so the field has no type here"
)]
fn field<'v>(object: &'v Value, path: &str) -> Option<&'v Value> {
    path.split('.').try_fold(object, |at, name| at.get(name))
}
