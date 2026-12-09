//! Where each object of a snapshot belongs: under a service, database or volume and on one of
//! its tabs, or in Other resources.
//!
//! An object goes where the first of these puts it:
//!
//! 1. Its controller owner reference [k8s-owners]: it stays with its owner, and the top of the
//!    chain decides. The runs below a root or a placed object are listed with it.
//! 2. The catalog's declaration for its `apiVersion` and kind: the tab, and the field that names
//!    its parent in its own namespace. The parent's root is the object's root.
//! 3. A reference of a built-in kind ([`crate::relations`]): an Ingress routes to the workload
//!    (Domains), a `HorizontalPodAutoscaler` or `PodDisruptionBudget` targets it (Scaling), a
//!    ConfigMap or Secret is an environment variable source or a volume (Variables). This also
//!    places an object that has an owner, such as the Secret a database operator creates for an app
//!    to read, unless an object above it is placed. The top of its owner chain, when no rule above
//!    places it, goes with it: an `ExternalSecret` goes with the Secret it writes.
//! 4. Otherwise a declared object, or an owner read through discovery, is in Other resources.
//!
//! An object whose parent the snapshot does not hold, such as one created first, is in Other
//! resources; a later snapshot that holds the parent places it.
//!
//! An object's readiness is kstatus's [`readiness::generic`] for a custom object and
//! [`readiness::job`] for a Job; a run's is also the worst of the Jobs it controls. An object whose
//! readiness Zeabur cannot judge has none. A tab's health is the worst health of its items that
//! count, and a root's the worst of its tabs; an object with no readiness is idle and never makes
//! a root worse. Of the runs of one kind on a tab or under one item, only the newest counts.
//!
//! [k8s-owners]: https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use k8s_openapi::Resource;
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{ConfigMap, PersistentVolumeClaim, Pod, Secret};
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta, Time};
#[expect(
    clippy::disallowed_types,
    reason = "the graph reads objects of any kind as on the wire"
)]
use serde_json::Value;
use zeabur_catalog_format::placement::{
    Capability as Declared, NameField, Parent, Placement as Declaration, RefField, Selects,
};
use zeabur_model::adapters::operators::database_engine;
use zeabur_model::adapters::{api_group, selector};
use zeabur_model::placement::{
    Capability, OtherResource, PlacedItem, PlacedRoot, PlacedRun, PlacementRule, ProjectPlacement,
    RootRole, Tab, health, worst,
};
use zeabur_model::readiness::{self, Readiness};
use zeabur_model::{Health, LocalObjectRef, RelationKind, WorkloadKind};

use crate::ownership::{ObjectKey, OwnerGraph, read_objects};
use crate::{Snapshot, relations};

/// The kinds of a service root: a workload's.
const WORKLOADS: [(&str, &str); 5] = [
    ("apps", "Deployment"),
    ("apps", "StatefulSet"),
    ("apps", "DaemonSet"),
    ("batch", "CronJob"),
    ("batch", "Job"),
];

/// Where each object of `snapshot` belongs, by `declarations`.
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
    /// The nodes each node controls, pods left out.
    children: BTreeMap<ObjectKey, Vec<ObjectKey>>,
    /// The roots of the workloads.
    workload_roots: BTreeSet<ObjectKey>,
}

/// An object on a tab of a root, before the tabs are put together.
struct Entry {
    root: ObjectKey,
    capability: Capability,
    object: ObjectKey,
    parent: Option<ObjectKey>,
    rule: PlacementRule,
}

impl<'a> Placer<'a> {
    fn new(snapshot: &'a Snapshot, declarations: &'a [Declaration]) -> Self {
        let graph = OwnerGraph::new(snapshot);
        let mut facts = BTreeMap::new();
        for (key, metadata) in read_objects(snapshot) {
            let readiness = (key.group == Job::GROUP && key.kind == Job::KIND)
                .then(|| {
                    snapshot
                        .jobs
                        .iter()
                        .find(|job| job.metadata.uid == metadata.uid)
                })
                .flatten()
                .map(readiness::job);
            facts.insert(
                key,
                Facts {
                    metadata,
                    api_version: String::new(),
                    readiness,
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
                    && d.capability != Declared::Unknown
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
        let mut children: BTreeMap<ObjectKey, Vec<ObjectKey>> = BTreeMap::new();
        let mut workload_roots = BTreeSet::new();
        for key in graph.nodes() {
            if let Some(parent) = graph.owners(key).first()
                && !is(key, Pod::GROUP, Pod::KIND)
            {
                children
                    .entry((*parent).clone())
                    .or_default()
                    .push(key.clone());
            }
            if WORKLOADS.iter().any(|(group, kind)| is(key, group, kind)) {
                workload_roots.insert(graph.root(key).clone());
            }
        }
        Self {
            snapshot,
            graph,
            facts,
            named,
            children,
            workload_roots,
        }
    }

    fn place(&self) -> ProjectPlacement {
        let roots: BTreeMap<&ObjectKey, RootRole> = self
            .graph
            .roots()
            .filter_map(|key| Some((key, self.role(key)?)))
            .collect();
        let core = self.core_parents();
        let mut entries = Vec::new();
        let mut other = Vec::new();
        for root in roots.keys() {
            entries.extend(
                self.nearest_below(root, true)
                    .into_iter()
                    .map(|object| Entry {
                        root: (*root).clone(),
                        capability: self.run_capability(&object),
                        object,
                        parent: None,
                        rule: PlacementRule::Owner,
                    }),
            );
        }
        for key in self.graph.roots() {
            if roots.contains_key(key) || !self.graph.is_read(key) {
                continue;
            }
            let placed = self
                .declared_parents(key)
                .or_else(|| core.get(key).cloned())
                .unwrap_or_default();
            let mut any = false;
            for (capability, parent) in placed {
                let root = self.graph.root(&parent);
                if !roots.contains_key(root) {
                    continue;
                }
                any = true;
                entries.push(Entry {
                    root: root.clone(),
                    capability,
                    object: key.clone(),
                    parent: (parent != *root).then_some(parent),
                    rule: if self.declaration(key).is_some() {
                        PlacementRule::Declared
                    } else {
                        PlacementRule::Core
                    },
                });
            }
            if !any && let Some(facts) = self.facts.get(key).filter(|f| f.custom) {
                other.push(OtherResource {
                    object: local(key),
                    api_version: facts.api_version.clone(),
                    readiness: facts.readiness,
                    health: health(facts.readiness),
                    cells: Vec::new(),
                });
            }
        }
        let placed: BTreeSet<ObjectKey> = entries.iter().map(|e| e.object.clone()).collect();
        for (key, parents) in &core {
            if self.graph.root(key) == key
                || self
                    .graph
                    .owners(key)
                    .iter()
                    .any(|owner| placed.contains(*owner))
            {
                continue;
            }
            for (capability, parent) in parents {
                let root = self.graph.root(parent);
                if !roots.contains_key(root) {
                    continue;
                }
                entries.push(Entry {
                    root: root.clone(),
                    capability: *capability,
                    object: key.clone(),
                    parent: (parent != root).then(|| parent.clone()),
                    rule: PlacementRule::Core,
                });
            }
        }
        other.sort_by(|a, b| a.object.cmp(&b.object));
        let mut by_root: BTreeMap<ObjectKey, Vec<Entry>> = BTreeMap::new();
        for entry in entries {
            by_root.entry(entry.root.clone()).or_default().push(entry);
        }
        ProjectPlacement {
            roots: roots
                .into_iter()
                .map(|(root, role)| {
                    let entries = by_root.get(root).map_or(&[][..], Vec::as_slice);
                    self.root(root, role, entries)
                })
                .collect(),
            other,
            columns: Vec::new(),
        }
    }

    /// What `key` is as a root, when it is one: a database operator's database, a claim, a
    /// workload or a custom object that controls one. An object of a declared kind is placed
    /// instead, even when it controls a workload.
    fn role(&self, key: &ObjectKey) -> Option<RootRole> {
        if database_engine(&key.group, &key.kind).is_some() {
            return Some(RootRole::Database);
        }
        if self.declaration(key).is_some() {
            return None;
        }
        if is(
            key,
            PersistentVolumeClaim::GROUP,
            PersistentVolumeClaim::KIND,
        ) {
            return Some(RootRole::Volume);
        }
        if self.workload_roots.contains(key) {
            return Some(RootRole::Service);
        }
        None
    }

    fn declaration(&self, key: &ObjectKey) -> Option<&'a Declaration> {
        self.facts.get(key).and_then(|facts| facts.declaration)
    }

    /// The tab and parents the declaration of `key` names; `None` when it has no declaration or
    /// names no parent the snapshot holds.
    fn declared_parents(&self, key: &ObjectKey) -> Option<Vec<(Capability, ObjectKey)>> {
        let facts = self.facts.get(key)?;
        let declaration = facts.declaration?;
        let capability = capability(declaration.capability)?;
        let object = facts.object?;
        let parent = declaration.parent.as_ref()?;
        let parents: Vec<(Capability, ObjectKey)> = self
            .parents(parent, object)
            .into_iter()
            .map(|parent| (capability, parent))
            .collect();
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

    /// The tab and workloads of each object of a built-in kind that references a workload, and of
    /// the top of its owner chain.
    fn core_parents(&self) -> BTreeMap<ObjectKey, Vec<(Capability, ObjectKey)>> {
        let mut out: BTreeMap<ObjectKey, Vec<(Capability, ObjectKey)>> = BTreeMap::new();
        for relation in relations(self.snapshot) {
            let object = &relation.object;
            let config = (object.group.is_empty()
                && (object.kind == ConfigMap::KIND || object.kind == Secret::KIND))
                .then_some(Capability::Variables);
            let capability = match relation.kind {
                RelationKind::Route => Some(Capability::Domains),
                RelationKind::ScaleTarget => Some(Capability::Scaling),
                RelationKind::Selector
                    if object.group == PodDisruptionBudget::GROUP
                        && object.kind == PodDisruptionBudget::KIND =>
                {
                    Some(Capability::Scaling)
                }
                RelationKind::EnvReference | RelationKind::EnvImport | RelationKind::Volume => {
                    config
                }
                RelationKind::Selector
                | RelationKind::ClaimTemplate
                | RelationKind::ImagePullSecret
                | RelationKind::Owner
                | RelationKind::ThroughOwner => None,
            };
            let workload = relation.workload.kind;
            let (Some(capability), Some(object), Some(workload)) = (
                capability,
                self.find(&object.group, &object.kind, &object.name),
                self.find(
                    group_of(workload),
                    workload.as_str(),
                    &relation.workload.name,
                ),
            ) else {
                continue;
            };
            let parents = out.entry(object).or_default();
            if !parents.contains(&(capability, workload.clone())) {
                parents.push((capability, workload));
            }
        }
        let tops: Vec<(ObjectKey, Vec<(Capability, ObjectKey)>)> = out
            .iter()
            .filter_map(|(key, parents)| {
                let top = self.graph.root(key);
                (top != key).then(|| (top.clone(), parents.clone()))
            })
            .collect();
        for (top, parents) in tops {
            let placed = out.entry(top).or_default();
            for parent in parents {
                if !placed.contains(&parent) {
                    placed.push(parent);
                }
            }
        }
        out
    }

    /// Whether `key` is a run: an object of a kind declared with `run` whose `unlessSet` field is
    /// not set, or a Job a CronJob controls.
    fn is_run(&self, key: &ObjectKey) -> bool {
        if let Some(facts) = self.facts.get(key)
            && let Some(declaration) = facts.declaration
        {
            let Some(run) = &declaration.run else {
                return false;
            };
            let set = run.unless_set.as_deref().is_some_and(|path| {
                facts
                    .object
                    .and_then(|object| field(object, path))
                    .is_some_and(|value| !value.is_null())
            });
            return !set;
        }
        is(key, Job::GROUP, Job::KIND)
            && self
                .graph
                .owners(key)
                .first()
                .is_some_and(|owner| is(owner, CronJob::GROUP, CronJob::KIND))
    }

    /// The tab of a run below a root: its declared one, or Runs.
    fn run_capability(&self, key: &ObjectKey) -> Capability {
        self.declaration(key)
            .and_then(|declaration| capability(declaration.capability))
            .unwrap_or(Capability::Runs)
    }

    /// The runs below `key` with no run between them and `key`, in key order.
    fn nearest_runs(&self, key: &ObjectKey) -> Vec<ObjectKey> {
        self.nearest_below(key, false)
    }

    /// The objects `key` controls that the project lists: runs, and with `items` also the
    /// objects of a declared kind that are not runs, such as a scheduled `Backup`. Nothing is
    /// listed below a run or such an object, which lists its own runs.
    fn nearest_below(&self, key: &ObjectKey, items: bool) -> Vec<ObjectKey> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::from([key.clone()]);
        let mut queue = VecDeque::from([key.clone()]);
        while let Some(at) = queue.pop_front() {
            for child in self.children_of(&at) {
                if !seen.insert(child.clone()) {
                    continue;
                }
                if self.is_run(child) {
                    out.push(child.clone());
                    continue;
                }
                if items && self.declaration(child).is_some() {
                    out.push(child.clone());
                    continue;
                }
                queue.push_back(child.clone());
            }
        }
        out.sort();
        out
    }

    /// The readiness of `key`; for a run, also of the Jobs it controls, since some operators do
    /// not mark a failed run's own conditions the way kstatus reads them (a mariadb-operator
    /// `Backup` sets `Complete` with reason `JobFailed`).
    fn readiness(&self, key: &ObjectKey) -> Option<Readiness> {
        let own = self.facts.get(key).and_then(|facts| facts.readiness);
        if !self.is_run(key) {
            return own;
        }
        self.children_of(key)
            .iter()
            .filter(|child| is(child, Job::GROUP, Job::KIND))
            .map(|job| self.facts.get(job).and_then(|facts| facts.readiness))
            .fold(own, worst)
    }

    fn children_of(&self, key: &ObjectKey) -> &[ObjectKey] {
        self.children.get(key).map_or(&[], Vec::as_slice)
    }

    fn created(&self, key: &ObjectKey) -> Option<&Time> {
        self.facts
            .get(key)
            .and_then(|facts| facts.metadata.creation_timestamp.as_ref())
    }

    /// Of `runs`, the newest of each kind, by creation time and then name.
    fn newest<'k>(&self, runs: impl Iterator<Item = &'k ObjectKey>) -> BTreeSet<&'k ObjectKey> {
        let mut newest: BTreeMap<(&str, &str), &ObjectKey> = BTreeMap::new();
        for run in runs {
            let slot = newest.entry((&run.group, &run.kind)).or_insert(run);
            let order = |key: &ObjectKey| (self.created(key).map(|t| t.0), key.name.clone());
            if order(run) > order(slot) {
                *slot = run;
            }
        }
        newest.into_values().collect()
    }

    fn item(&self, entry: &Entry, counts: bool) -> PlacedItem {
        let below = if self.is_run(&entry.object) {
            Vec::new()
        } else {
            self.nearest_runs(&entry.object)
        };
        let counting = self.newest(below.iter());
        let mut newest_first: Vec<&ObjectKey> = below.iter().collect();
        newest_first.sort_by_key(|key| std::cmp::Reverse(self.created(key).map(|t| t.0)));
        let runs = newest_first
            .into_iter()
            .map(|run| PlacedRun {
                object: local(run),
                readiness: self.readiness(run),
                counts: counting.contains(run),
            })
            .collect();
        PlacedItem {
            object: local(&entry.object),
            parent: entry.parent.as_ref().map(local),
            rule: entry.rule,
            readiness: self.readiness(&entry.object),
            run: self.is_run(&entry.object),
            counts,
            runs,
        }
    }

    fn root(&self, root: &ObjectKey, role: RootRole, entries: &[Entry]) -> PlacedRoot {
        let mut by_tab: BTreeMap<Capability, Vec<&Entry>> = BTreeMap::new();
        for entry in entries {
            let tab = by_tab.entry(entry.capability).or_default();
            if !tab.iter().any(|seen| seen.object == entry.object) {
                tab.push(entry);
            }
        }
        let tabs: Vec<Tab> = by_tab
            .into_iter()
            .map(|(capability, entries)| {
                let counting = self.newest(
                    entries
                        .iter()
                        .map(|entry| &entry.object)
                        .filter(|key| self.is_run(key)),
                );
                let mut items: Vec<PlacedItem> = entries
                    .iter()
                    .map(|entry| {
                        let counts =
                            !self.is_run(&entry.object) || counting.contains(&entry.object);
                        self.item(entry, counts)
                    })
                    .collect();
                items.sort_by(|a, b| a.object.cmp(&b.object));
                let worst_health = items
                    .iter()
                    .filter(|item| item.counts)
                    .flat_map(|item| {
                        std::iter::once(item.readiness).chain(
                            item.runs
                                .iter()
                                .filter(|run| run.counts)
                                .map(|run| run.readiness),
                        )
                    })
                    .map(health)
                    .fold(Health::Idle, Ord::min);
                Tab {
                    capability,
                    health: worst_health,
                    items,
                }
            })
            .collect();
        PlacedRoot {
            object: local(root),
            role,
            health: tabs
                .iter()
                .map(|tab| tab.health)
                .fold(Health::Idle, Ord::min),
            tabs,
        }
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

/// Zeabur's tab for a declared one; `None` for one this build does not know.
const fn capability(declared: Declared) -> Option<Capability> {
    match declared {
        Declared::Backups => Some(Capability::Backups),
        Declared::Domains => Some(Capability::Domains),
        Declared::Scaling => Some(Capability::Scaling),
        Declared::Variables => Some(Capability::Variables),
        Declared::Runs => Some(Capability::Runs),
        Declared::Unknown => None,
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
