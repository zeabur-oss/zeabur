//! The objects of a placement: every object read, and every owner one of them names.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::Resource;
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{ConfigMap, PersistentVolumeClaim, Pod, Secret, Service};
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
#[expect(
    clippy::disallowed_types,
    reason = "the graph reads objects of any kind as on the wire"
)]
use serde_json::Value;
use zeabur_catalog_format::placement::{Capability, Placement as Declaration};
use zeabur_model::LocalObjectRef;
use zeabur_model::adapters::operators::{Engine, database_engine};
use zeabur_model::http_route::GATEWAY_GROUP;
use zeabur_model::kernel::object::api_group;
use zeabur_model::placement::{Generated, KindRef, RootKind};
use zeabur_model::readiness::{self, Readiness};

use super::Input;
use crate::attribution::ROOT_CA_CONFIG_MAP;
use crate::ownership::{ObjectKey, OwnerGraph, read_objects};
use crate::snapshot::name_of;
use crate::{Snapshot, is_machinery_secret};

/// A kind that a project's read lists.
#[derive(Debug, Clone, Copy)]
pub struct ListedKind {
    /// Its API group.
    pub group: &'static str,
    /// Its kind.
    pub kind: &'static str,
    /// Its plural resource name.
    pub resource: &'static str,
    /// Its API group and version, as an object writes them.
    pub api_version: &'static str,
}

const fn listed<K: Resource>() -> ListedKind {
    ListedKind {
        group: K::GROUP,
        kind: K::KIND,
        resource: K::URL_PATH_SEGMENT,
        api_version: K::API_VERSION,
    }
}

/// The kinds that a project's read lists besides custom objects.
pub const LISTED_KINDS: [ListedKind; 15] = [
    listed::<Deployment>(),
    listed::<StatefulSet>(),
    listed::<DaemonSet>(),
    listed::<Job>(),
    listed::<CronJob>(),
    listed::<Pod>(),
    listed::<ReplicaSet>(),
    listed::<Service>(),
    listed::<ConfigMap>(),
    listed::<Secret>(),
    listed::<PersistentVolumeClaim>(),
    listed::<Ingress>(),
    listed::<HorizontalPodAutoscaler>(),
    listed::<PodDisruptionBudget>(),
    ListedKind {
        group: GATEWAY_GROUP,
        kind: HTTP_ROUTE,
        resource: "httproutes",
        api_version: "gateway.networking.k8s.io/v1",
    },
];

pub(super) const HTTP_ROUTE: &str = "HTTPRoute";

/// The kinds of a service.
pub(super) const WORKLOADS: [(&str, &str); 5] = [
    ("apps", "Deployment"),
    ("apps", "StatefulSet"),
    ("apps", "DaemonSet"),
    ("batch", "CronJob"),
    ("batch", "Job"),
];

/// One object.
#[expect(
    clippy::disallowed_types,
    reason = "an object of a kind the catalogue declares, read only at the paths it names"
)]
pub(super) struct Node<'a> {
    pub(super) key: ObjectKey,
    /// `None` for an owner that was not read.
    pub(super) metadata: Option<&'a ObjectMeta>,
    pub(super) api_version: String,
    pub(super) resource: Option<String>,
    pub(super) readiness: Option<Readiness>,
    /// Its declaration, for an object of a declared kind.
    pub(super) declaration: Option<&'a Declaration>,
    /// The object, for the fields a declaration names.
    ///
    /// Edge: an object of a kind the catalogue declares, read only at the paths it names.
    pub(super) object: Option<&'a Value>,
    /// From discovery or of a declared kind, rather than one of [`LISTED_KINDS`].
    pub(super) custom: bool,
    /// What it is itself, when other objects belong to it.
    pub(super) role: Option<RootKind>,
}

/// The objects of a placement.
pub(super) struct Objects<'a> {
    pub(super) graph: OwnerGraph,
    pub(super) nodes: BTreeMap<LocalObjectRef, Node<'a>>,
    /// The objects read, by name.
    read: BTreeMap<LocalObjectRef, ObjectKey>,
    read_kinds: &'a BTreeSet<KindRef>,
    /// Service account tokens, Helm's release records and the cluster's root certificate.
    machinery: BTreeSet<LocalObjectRef>,
}

impl<'a> Objects<'a> {
    pub(super) fn new(input: &Input<'a>) -> Self {
        let snapshot = input.snapshot;
        let graph = graph(input);
        let mut read = builtin(input);
        read.extend(custom(input));
        let machinery = machinery(snapshot);
        let mut objects = Self {
            read: read
                .iter()
                .map(|node| (local(&node.key), node.key.clone()))
                .collect(),
            graph,
            nodes: BTreeMap::new(),
            read_kinds: input.read_kinds,
            machinery,
        };
        for node in read {
            let name = local(&node.key);
            if objects.listed(&node.key) == &node.key && !objects.machinery.contains(&name) {
                objects.nodes.insert(name, node);
            }
        }
        for node in unread(input, &objects) {
            objects.nodes.entry(local(&node.key)).or_insert(node);
        }
        let roles: Vec<Option<RootKind>> = objects
            .nodes
            .values()
            .map(|node| objects.role(node))
            .collect();
        for (node, role) in objects.nodes.values_mut().zip(roles) {
            node.role = role;
        }
        objects
    }

    /// The object that lists `key`: itself, or for a pod, a ReplicaSet or a Job with an owner, the
    /// owner that is none of these.
    pub(super) fn listed<'k>(&'k self, key: &'k ObjectKey) -> &'k ObjectKey {
        let mut at = key;
        for owner in self.graph.owners(key) {
            if !is_generated(at) || self.is_replaced(owner) {
                break;
            }
            at = owner;
        }
        at
    }

    /// Whether `key`, an owner by uid, is gone and another object has its name.
    pub(super) fn is_replaced(&self, key: &ObjectKey) -> bool {
        !self.graph.is_read(key) && self.read.contains_key(&local(key))
    }

    /// The object that lists the object named `object`; `object` itself when it was not read.
    pub(super) fn listing(&self, object: &LocalObjectRef) -> LocalObjectRef {
        self.read
            .get(object)
            .map_or_else(|| object.clone(), |key| local(self.listed(key)))
    }

    pub(super) fn is_machinery(&self, object: &LocalObjectRef) -> bool {
        self.machinery.contains(object)
    }

    /// Whether every object of the kind of `object` was read.
    pub(super) fn is_kind_read(&self, object: &LocalObjectRef) -> bool {
        self.read_kinds
            .contains(&KindRef::new(&object.group, &object.kind))
    }

    /// Those of `kinds` that were not read.
    pub(super) fn unread_of<'k>(
        &self,
        kinds: impl IntoIterator<Item = (&'k str, &'k str)>,
    ) -> Vec<KindRef> {
        kinds
            .into_iter()
            .map(|(group, kind)| KindRef::new(group, kind))
            .filter(|kind| !self.read_kinds.contains(kind))
            .collect()
    }

    /// What `node` is itself, when it is a root. A workload that a database operator, another
    /// workload or a declared object controls is a part of that, and so is the claim of a database.
    fn role(&self, node: &Node<'a>) -> Option<RootKind> {
        let key = &node.key;
        if let Some(engine) = database_engine(&key.group, &key.kind) {
            return Some(match engine {
                Engine::SeaweedFs => RootKind::ObjectStore,
                Engine::PostgreSql
                | Engine::MongoDb
                | Engine::MySql
                | Engine::MariaDb
                | Engine::Dragonfly => RootKind::Database,
            });
        }
        if node.custom {
            let controls_workload = node.declaration.is_none()
                && self
                    .graph
                    .members(key)
                    .any(|member| is_workload(member) && self.graph.is_read(member));
            return controls_workload.then_some(RootKind::Owner);
        }
        let owners = self.graph.owners(key);
        let is_claim = is(
            key,
            PersistentVolumeClaim::GROUP,
            PersistentVolumeClaim::KIND,
        );
        let of_database = owners
            .iter()
            .any(|o| database_engine(&o.group, &o.kind).is_some());
        if of_database || !(is_claim || is_workload(key)) {
            return None;
        }
        if is_claim {
            return Some(RootKind::Volume);
        }
        let is_part = owners.iter().any(|owner| {
            is_workload(owner)
                || self
                    .nodes
                    .get(&local(owner))
                    .is_some_and(|node| node.declaration.is_some())
        });
        (!is_part).then_some(RootKind::Service)
    }

    /// How many generated objects each object lists.
    pub(super) fn generated(&self) -> BTreeMap<LocalObjectRef, Vec<Generated>> {
        let mut counts: BTreeMap<LocalObjectRef, BTreeMap<KindRef, usize>> = BTreeMap::new();
        for key in self
            .graph
            .nodes()
            .filter(|key| self.graph.is_read(key) && is_generated(key))
        {
            let by = self.listed(key);
            if by != key {
                *counts
                    .entry(local(by))
                    .or_default()
                    .entry(KindRef::new(&key.group, &key.kind))
                    .or_default() += 1;
            }
        }
        counts
            .into_iter()
            .map(|(by, kinds)| {
                let generated = kinds
                    .into_iter()
                    .map(|(KindRef { group, kind }, count)| Generated { group, kind, count })
                    .collect();
                (by, generated)
            })
            .collect()
    }
}

/// The owners of every object read, also of the ReplicaSets and `HTTPRoute`s.
fn graph(input: &Input<'_>) -> OwnerGraph {
    let mut graph = OwnerGraph::new(input.snapshot);
    for metadata in &input.snapshot.replica_sets {
        graph.insert_object(ReplicaSet::API_VERSION, ReplicaSet::KIND, metadata);
    }
    for route in input.http_routes {
        graph.insert_object(&format!("{GATEWAY_GROUP}/v1"), HTTP_ROUTE, &route.metadata);
    }
    graph
}

/// The objects of [`LISTED_KINDS`].
fn builtin<'a>(input: &Input<'a>) -> Vec<Node<'a>> {
    let replica_sets = input.snapshot.replica_sets.iter().map(|metadata| {
        (
            ObjectKey::of_meta(ReplicaSet::API_VERSION, ReplicaSet::KIND, metadata),
            metadata,
        )
    });
    let http_routes = input.http_routes.iter().map(|route| {
        (
            ObjectKey::of_meta(&format!("{GATEWAY_GROUP}/v1"), HTTP_ROUTE, &route.metadata),
            &route.metadata,
        )
    });
    read_objects(input.snapshot)
        .into_iter()
        .chain(replica_sets)
        .chain(http_routes)
        .filter_map(|(key, metadata)| {
            let listed = LISTED_KINDS.iter().find(|k| is(&key, k.group, k.kind))?;
            Some(Node {
                key,
                metadata: Some(metadata),
                api_version: listed.api_version.to_owned(),
                resource: Some(listed.resource.to_owned()),
                readiness: None,
                declaration: None,
                object: None,
                custom: false,
                role: None,
            })
        })
        .collect()
}

/// The custom objects: those of declared and database kinds, and the owners read by name.
fn custom<'a>(input: &Input<'a>) -> Vec<Node<'a>> {
    let mut out: Vec<Node<'a>> = input
        .snapshot
        .declared
        .iter()
        .map(|declared| Node {
            key: ObjectKey::of_meta(&declared.api_version, &declared.kind, &declared.metadata),
            metadata: Some(&declared.metadata),
            api_version: declared.api_version.clone(),
            resource: Some(declared.resource.clone()),
            readiness: Some(readiness::generic(&declared.metadata, &declared.status).readiness),
            declaration: input.declarations.iter().find(|d| {
                d.api_version == declared.api_version
                    && d.kind == declared.kind
                    && d.capability != Capability::Unknown
            }),
            object: Some(&declared.object),
            custom: true,
            role: None,
        })
        .collect();
    for owner in &input.snapshot.owners {
        let key = ObjectKey::of_meta(&owner.api_version, &owner.kind, &owner.metadata);
        let Some(status) = &owner.status else {
            continue;
        };
        if out.iter().any(|node| node.key == key) {
            continue;
        }
        out.push(Node {
            key,
            metadata: Some(&owner.metadata),
            api_version: owner.api_version.clone(),
            resource: Some(owner.resource.clone()),
            readiness: Some(readiness::generic(&owner.metadata, status).readiness),
            declaration: None,
            object: None,
            custom: true,
            role: None,
        });
    }
    out
}

/// The owners that the objects read name and that were not read.
fn unread<'a>(input: &Input<'a>, objects: &Objects<'a>) -> Vec<Node<'a>> {
    let resource = |key: &ObjectKey| {
        input
            .snapshot
            .owners
            .iter()
            .find(|owner| {
                key.is((api_group(&owner.api_version), &owner.kind))
                    && owner.metadata.uid.as_ref() == Some(&key.uid)
            })
            .map(|owner| owner.resource.clone())
    };
    objects
        .nodes
        .values()
        .filter_map(|node| node.metadata)
        .chain(input.snapshot.pods.iter().map(|pod| &pod.metadata))
        .chain(&input.snapshot.replica_sets)
        .chain(input.snapshot.jobs.iter().map(|job| &job.metadata))
        .flat_map(|metadata| {
            let namespace = metadata.namespace.as_deref().unwrap_or_default();
            OwnerGraph::references(metadata).iter().map(|owner| {
                (
                    ObjectKey::owner(namespace, owner),
                    owner.api_version.clone(),
                )
            })
        })
        .filter(|(key, _)| {
            !objects.graph.is_read(key) && !objects.is_replaced(key) && objects.listed(key) == key
        })
        .map(|(key, api_version)| Node {
            metadata: None,
            resource: resource(&key),
            key,
            api_version,
            readiness: None,
            declaration: None,
            object: None,
            custom: true,
            role: None,
        })
        .collect()
}

fn machinery(snapshot: &Snapshot) -> BTreeSet<LocalObjectRef> {
    snapshot
        .secrets
        .iter()
        .filter(|secret| is_machinery_secret(secret))
        .map(|secret| LocalObjectRef::of::<Secret>(name_of(&secret.metadata)))
        .chain([LocalObjectRef::of::<ConfigMap>(ROOT_CA_CONFIG_MAP)])
        .collect()
}

/// Whether the object that owns `key` lists it as one it generated.
fn is_generated(key: &ObjectKey) -> bool {
    is(key, Pod::GROUP, Pod::KIND)
        || is(key, ReplicaSet::GROUP, ReplicaSet::KIND)
        || is(key, Job::GROUP, Job::KIND)
}

pub(super) fn is_workload(key: &ObjectKey) -> bool {
    WORKLOADS.iter().any(|(group, kind)| is(key, group, kind))
}

pub(super) fn is(key: &ObjectKey, group: &str, kind: &str) -> bool {
    key.group == group && key.kind == kind
}

pub(super) fn local(key: &ObjectKey) -> LocalObjectRef {
    LocalObjectRef::new(&key.group, &key.kind, &key.name)
}
