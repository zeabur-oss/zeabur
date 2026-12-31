//! Which object belongs to which: the controller owner references of a snapshot's objects,
//! walked by UID up to a root, and the root classified by `zeabur-model`'s database operators.
//!
//! An object's parent is its controller [k8s-owners]; a persistent volume claim without one is
//! the StatefulSet's whose claim template named it (`<template>-<set>-<ordinal>`), since a
//! StatefulSet adds owner references to its claims only under a `Delete` retention policy
//! [k8s-sts-retention].
//! A reference names its owner by API group, kind, name and UID in the dependent's namespace;
//! an object that differs in any of these, such as a replacement of the same name, is not that
//! owner. An owner that was not read, such as a database operator's custom object, is still a
//! node: its dependents name it, so it can be classified.
//!
//! [k8s-owners]: https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/
//! [k8s-sts-retention]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#persistentvolumeclaim-retention

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::apps::v1::StatefulSet;
use k8s_openapi::api::core::v1::PersistentVolumeClaim;
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use k8s_openapi::{Metadata, Resource};
use serde::Serialize;
use zeabur_model::adapters::api_group;
use zeabur_model::adapters::error_pages::MAINTENANCE_PORT;
use zeabur_model::adapters::operators::{Engine, database_engine};
use zeabur_model::{WorkloadKind, WorkloadSummary};
/// The Ingress that shows the maintenance page for some hostnames of another Ingress: the reference
/// to that Ingress and the hostnames. `None` for any other Ingress.
///
/// Compare the `uid` of the reference, because a new Ingress can have the name. Such an Ingress has
/// an owner reference to the other Ingress, and every path sends to the Service port named
/// [`MAINTENANCE_PORT`].
#[must_use]
pub fn maintenance_of(ingress: &Ingress) -> Option<(&OwnerReference, Vec<String>)> {
    let owner = ingress
        .metadata
        .owner_references
        .iter()
        .flatten()
        .find(|o| o.kind == "Ingress" && o.api_version == "networking.k8s.io/v1")?;
    let rules = ingress.spec.as_ref()?.rules.as_deref()?;
    let paths: Vec<_> = rules
        .iter()
        .flat_map(|r| r.http.iter().flat_map(|h| &h.paths))
        .collect();
    let shows_page = !paths.is_empty()
        && paths.iter().all(|p| {
            p.backend
                .service
                .as_ref()
                .and_then(|s| s.port.as_ref())
                .and_then(|port| port.name.as_deref())
                == Some(MAINTENANCE_PORT)
        });
    shows_page.then(|| {
        let hosts = rules.iter().filter_map(|r| r.host.clone()).collect();
        (owner, hosts)
    })
}
/// The object's controller: the owner reference with `controller: true`, of which there is at
/// most one [k8s-owners]. Other owners only keep the object from garbage collection.
///
/// [k8s-owners]: https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/
#[must_use]
pub fn controller_of(meta: &ObjectMeta) -> Option<&OwnerReference> {
    OwnerGraph::references(meta)
        .iter()
        .find(|owner| owner.controller == Some(true))
}

use crate::Snapshot;
use crate::attribution::created_by_claim_template;
use crate::snapshot::name_of;

const POD: (&str, &str) = ("", "Pod");

/// The kinds controllers create on their own, as `(group, kind)`.
const GENERATED: [(&str, &str); 4] = [
    ("apps", "ReplicaSet"),
    POD,
    ("apps", "ControllerRevision"),
    ("discovery.k8s.io", "EndpointSlice"),
];

/// An object's identity: two objects are the same only when all of it matches.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ObjectKey {
    /// Its namespace.
    pub namespace: String,
    /// Its API group, empty for the core group.
    pub group: String,
    /// Its kind.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its UID.
    pub uid: String,
}

impl ObjectKey {
    /// The key of a typed object.
    #[must_use]
    pub fn of<K: Resource + Metadata<Ty = ObjectMeta>>(object: &K) -> Self {
        let meta = object.metadata();
        Self {
            namespace: meta.namespace.clone().unwrap_or_default(),
            group: K::GROUP.to_owned(),
            kind: K::KIND.to_owned(),
            name: name_of(meta).to_owned(),
            uid: meta.uid.clone().unwrap_or_default(),
        }
    }

    /// The key of an object of any kind.
    #[must_use]
    pub fn of_meta(api_version: &str, kind: &str, meta: &ObjectMeta) -> Self {
        Self {
            namespace: meta.namespace.clone().unwrap_or_default(),
            group: api_group(api_version).to_owned(),
            kind: kind.to_owned(),
            name: name_of(meta).to_owned(),
            uid: meta.uid.clone().unwrap_or_default(),
        }
    }

    fn is(&self, (group, kind): (&str, &str)) -> bool {
        self.group == group && self.kind == kind
    }

    /// The controller among the `owners` of an object in `namespace`, for a read that decodes only
    /// a part of the metadata; with all of it, use [`OwnerGraph`] or [`controller_of`].
    #[must_use]
    pub fn controller(namespace: &str, owners: &[OwnerReference]) -> Option<Self> {
        let owner = owners.iter().find(|owner| owner.controller == Some(true))?;
        Some(Self::owner(namespace, owner))
    }

    /// The key of the owner that `owner` names, for an object of `namespace`.
    pub(crate) fn owner(namespace: &str, owner: &OwnerReference) -> Self {
        Self {
            namespace: namespace.to_owned(),
            group: api_group(&owner.api_version).to_owned(),
            kind: owner.kind.clone(),
            name: owner.name.clone(),
            uid: owner.uid.clone(),
        }
    }
}

/// The ownership graph of a snapshot.
#[derive(Debug, Clone, Default)]
pub struct OwnerGraph {
    /// Every object read and every owner named, with its parent.
    parents: BTreeMap<ObjectKey, Option<ObjectKey>>,
    read: BTreeSet<ObjectKey>,
    /// Every object the snapshot holds, with all its owner references, controller or not.
    references: BTreeMap<ObjectKey, Vec<ObjectKey>>,
}

impl OwnerGraph {
    /// All references, including non-controller owners used for garbage collection.
    #[must_use]
    pub fn references(meta: &ObjectMeta) -> &[OwnerReference] {
        meta.owner_references.as_deref().unwrap_or_default()
    }

    /// The controller retained on a projected workload.
    #[must_use]
    pub fn workload_controller(workload: &WorkloadSummary) -> Option<&OwnerReference> {
        workload
            .owner_references
            .iter()
            .find(|r| r.controller == Some(true))
    }

    /// A controlled Job is a run, not an independent service.
    #[must_use]
    pub fn is_owned_job(workload: &WorkloadSummary) -> bool {
        workload.kind == WorkloadKind::Job && Self::workload_controller(workload).is_some()
    }

    /// The graph of the snapshot's objects.
    #[must_use]
    pub fn new(snapshot: &Snapshot) -> Self {
        let objects = read_objects(snapshot);
        let mut graph = Self::default();
        for (key, meta) in objects {
            let parent = match controller_of(meta) {
                Some(owner) => Some(ObjectKey::owner(&key.namespace, owner)),
                None if key.group.is_empty() && key.kind == PersistentVolumeClaim::KIND => {
                    claim_template_set(&snapshot.stateful_sets, &key)
                }
                None => None,
            };
            graph.reference(&key, meta);
            graph.insert(key, parent, true);
        }
        for owner in &snapshot.owners {
            let key = ObjectKey::of_meta(&owner.api_version, &owner.kind, &owner.metadata);
            let parent = controller_of(&owner.metadata)
                .map(|parent| ObjectKey::owner(&key.namespace, parent));
            graph.reference(&key, &owner.metadata);
            graph.insert(key, parent, owner.status.is_some());
        }
        graph
    }

    /// Adds an object read apart from the snapshot, such as a `ReplicaSet` or an `HTTPRoute`.
    pub fn insert_object(&mut self, api_version: &str, kind: &str, meta: &ObjectMeta) {
        let key = ObjectKey::of_meta(api_version, kind, meta);
        let parent = controller_of(meta).map(|owner| ObjectKey::owner(&key.namespace, owner));
        self.reference(&key, meta);
        self.insert(key, parent, true);
    }

    fn reference(&mut self, key: &ObjectKey, meta: &ObjectMeta) {
        let owners = meta
            .owner_references
            .iter()
            .flatten()
            .map(|owner| ObjectKey::owner(&key.namespace, owner))
            .collect();
        self.references.insert(key.clone(), owners);
    }

    fn insert(&mut self, key: ObjectKey, parent: Option<ObjectKey>, read: bool) {
        if let Some(parent) = &parent {
            self.parents.entry(parent.clone()).or_insert(None);
        }
        self.parents.insert(key.clone(), parent);
        if read {
            self.read.insert(key);
        }
    }

    /// The owners that objects other than pods name, and the owners of those, without the kinds
    /// controllers generate (`ReplicaSet`, `Pod`, `ControllerRevision`, `EndpointSlice`).
    #[must_use]
    pub fn named_owners(&self) -> BTreeSet<&ObjectKey> {
        self.parents
            .iter()
            .filter(|(child, _)| !child.is(POD))
            .filter_map(|(_, parent)| parent.as_ref())
            .filter(|parent| !GENERATED.iter().any(|kind| parent.is(*kind)))
            .collect()
    }

    /// The nodes with a parent, without the kinds controllers generate, in key order.
    pub fn dependents(&self) -> impl Iterator<Item = &ObjectKey> {
        self.parents
            .iter()
            .filter(|(child, parent)| {
                parent.is_some() && !GENERATED.iter().any(|kind| child.is(*kind))
            })
            .map(|(child, _)| child)
    }

    /// The objects other than pods whose parent is `key`, in key order.
    pub fn children<'a>(&'a self, key: &'a ObjectKey) -> impl Iterator<Item = &'a ObjectKey> {
        self.parents
            .iter()
            .filter(move |(child, parent)| parent.as_ref() == Some(key) && !child.is(POD))
            .map(|(child, _)| child)
    }

    /// Where `key`'s walk up its owners ends: the first node with no parent, or for an owner
    /// cycle the least node on the cycle. An unknown key is its own root.
    #[must_use]
    pub fn root<'a>(&'a self, key: &'a ObjectKey) -> &'a ObjectKey {
        let path = self.walk(key);
        let last = path.last().copied().unwrap_or(key);
        self.parent(last)
            .and_then(|parent| path.iter().position(|seen| *seen == parent))
            .and_then(|start| path.get(start..))
            .and_then(|cycle| cycle.iter().min().copied())
            .unwrap_or(last)
    }

    /// The owners of `key`, from its parent up, each once.
    #[must_use]
    pub fn owners<'a>(&'a self, key: &'a ObjectKey) -> Vec<&'a ObjectKey> {
        self.walk(key).into_iter().skip(1).collect()
    }

    /// The owners of `key` that it reaches through owner references alone, from its parent up.
    /// The walk stops at a parent the graph chose without one, such as the StatefulSet of a claim
    /// its claim template named.
    #[must_use]
    pub fn referenced_owners<'a>(&'a self, key: &'a ObjectKey) -> Vec<&'a ObjectKey> {
        let referenced = |child: &ObjectKey, parent: &ObjectKey| {
            self.references
                .get(child)
                .is_none_or(|owners| owners.contains(parent))
        };
        let path = self.walk(key);
        path.windows(2)
            .take_while(|pair| matches!(pair, [child, parent] if referenced(child, parent)))
            .filter_map(|pair| pair.get(1).copied())
            .collect()
    }

    /// `key`, then its owners until the walk ends or comes back to a node it passed.
    fn walk<'a>(&'a self, key: &'a ObjectKey) -> Vec<&'a ObjectKey> {
        let mut path = vec![key];
        let mut at = key;
        while let Some(parent) = self.parent(at) {
            if path.contains(&parent) {
                break;
            }
            path.push(parent);
            at = parent;
        }
        path
    }

    fn parent(&self, key: &ObjectKey) -> Option<&ObjectKey> {
        self.parents.get(key).and_then(Option::as_ref)
    }

    /// Every node: each object read and each owner named, in key order.
    pub fn nodes(&self) -> impl Iterator<Item = &ObjectKey> {
        self.parents.keys()
    }

    /// Every root, in key order.
    pub fn roots(&self) -> impl Iterator<Item = &ObjectKey> {
        self.parents.keys().filter(|key| self.root(key) == *key)
    }

    /// The nodes whose root is `root`, other than itself, in key order.
    pub fn members<'a>(&'a self, root: &'a ObjectKey) -> impl Iterator<Item = &'a ObjectKey> {
        self.parents
            .keys()
            .filter(move |key| *key != root && self.root(key) == root)
    }

    /// What the garbage collector deletes after `key` goes: the objects with an owner reference,
    /// controller or not, to `key` or another object it deletes, and no owner left that the
    /// snapshot holds, owners before what they own, in key order within one level [k8s-gc]. A
    /// reference to an owner the snapshot does not hold, such as one already deleted, keeps
    /// nothing. A claim that only its StatefulSet's claim template names stays.
    ///
    /// [k8s-gc]: https://kubernetes.io/docs/concepts/architecture/garbage-collection/
    #[must_use]
    pub fn deleted_with<'a>(&'a self, key: &ObjectKey) -> Vec<&'a ObjectKey> {
        let mut out: Vec<&ObjectKey> = Vec::new();
        loop {
            let next: Vec<&ObjectKey> = self
                .references
                .iter()
                .filter(|(child, owners)| {
                    let goes = |owner: &ObjectKey| owner == key || out.contains(&owner);
                    *child != key
                        && !out.contains(child)
                        && owners.iter().any(goes)
                        && owners
                            .iter()
                            .all(|owner| goes(owner) || !self.references.contains_key(owner))
                })
                .map(|(child, _)| child)
                .collect();
            if next.is_empty() {
                return out;
            }
            out.extend(next);
        }
    }

    /// Whether `key` was read, rather than only named by a dependent.
    #[must_use]
    pub fn is_read(&self, key: &ObjectKey) -> bool {
        self.read.contains(key)
    }

    /// The engine of the database `key` belongs to: its root's, when a database kind.
    #[must_use]
    pub fn database(&self, key: &ObjectKey) -> Option<Engine> {
        let root = self.root(key);
        database_engine(&root.group, &root.kind)
    }
}

/// Every object `snapshot` holds, with its key, owners named by them left out.
pub(crate) fn read_objects(snapshot: &Snapshot) -> Vec<(ObjectKey, &ObjectMeta)> {
    let mut objects = Vec::new();
    add(&mut objects, &snapshot.deployments);
    add(&mut objects, &snapshot.stateful_sets);
    add(&mut objects, &snapshot.daemon_sets);
    add(&mut objects, &snapshot.jobs);
    add(&mut objects, &snapshot.cron_jobs);
    add(&mut objects, &snapshot.pods);
    add(&mut objects, &snapshot.services);
    add(&mut objects, &snapshot.config_maps);
    add(&mut objects, &snapshot.secrets);
    add(&mut objects, &snapshot.persistent_volume_claims);
    add(&mut objects, &snapshot.ingresses);
    add(&mut objects, &snapshot.horizontal_pod_autoscalers);
    add(&mut objects, &snapshot.pod_disruption_budgets);
    objects.extend(snapshot.others.iter().map(|other| {
        (
            ObjectKey::of_meta(&other.api_version, &other.kind, &other.metadata),
            &other.metadata,
        )
    }));
    objects.extend(snapshot.declared.iter().map(|declared| {
        (
            ObjectKey::of_meta(&declared.api_version, &declared.kind, &declared.metadata),
            &declared.metadata,
        )
    }));
    objects
}

fn add<'a, K: Resource + Metadata<Ty = ObjectMeta>>(
    out: &mut Vec<(ObjectKey, &'a ObjectMeta)>,
    objects: &'a [K],
) {
    out.extend(
        objects
            .iter()
            .map(|object| (ObjectKey::of(object), object.metadata())),
    );
}

/// The StatefulSet of the claim's namespace whose claim template named it, when exactly one did.
fn claim_template_set(sets: &[StatefulSet], claim: &ObjectKey) -> Option<ObjectKey> {
    let mut named = sets
        .iter()
        .map(ObjectKey::of)
        .zip(sets)
        .filter(|(key, set)| {
            key.namespace == claim.namespace
                && set
                    .spec
                    .iter()
                    .flat_map(|spec| spec.volume_claim_templates.iter().flatten())
                    .any(|template| {
                        created_by_claim_template(
                            &claim.name,
                            name_of(&template.metadata),
                            &key.name,
                        )
                    })
        });
    match (named.next(), named.next()) {
        (Some((key, _)), None) => Some(key),
        _ => None,
    }
}
