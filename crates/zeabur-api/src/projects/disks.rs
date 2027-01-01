//! Whose disk each claim is, for a project's document (`crate::projects::get`) and for the list of
//! the whole cluster (`crate::cluster::disk_list`).
//!
//! | Kind | The claims of |
//! | --- | --- |
//! | `service` | one volume of a workload: one claim, or one for each replica of a StatefulSet |
//! | `database` | a database that an operator runs, by the owner references that lead to it |
//! | `other` | no service or database that is known, such as a cluster component |
//!
//! An operator's own workload is no service: its claims are its database's.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_graph::{ObjectKey, OwnerGraph, Snapshot, created_by_claim_template};
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, PodSpec};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_model::adapters::Conventions;
use zeabur_model::adapters::images::{DataStore, data_store_image};
use zeabur_model::adapters::operators::database_engine;
use zeabur_model::{Ownership, ResourceKind, WorkloadKind, display_name};
use zeabur_modules::databases::{Database, Engine};

use crate::projects::databases::Found;
use crate::projects::storage::{self, ClaimStorage};
use crate::projects::{members, workloads_unread};
use crate::views::ProjectDocument;

/// A disk, and what uses it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    /// Names it among the disks of its namespace.
    pub key: String,
    /// What uses it.
    pub used_by: DiskUse,
    /// The names of its claims: one, or one for each replica that a StatefulSet has had. A claim
    /// that a service names is among them before it exists.
    pub claims: Vec<String>,
    /// The class it asks for; absent for the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    /// Its size, a Kubernetes quantity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    /// A node one of the replicas that share it runs on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

/// What uses a disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DiskUse {
    /// Services of a project.
    #[serde(rename_all = "camelCase")]
    Service {
        /// The services, by kind and name.
        users: Vec<DiskUser>,
        /// The container of the first of them that mounts it.
        container: String,
        /// The folder that container keeps on it.
        mount_path: String,
    },
    /// A database.
    Database {
        /// Its name.
        name: String,
        /// Its engine.
        engine: Engine,
        /// The provider (module id).
        provider: String,
        /// Zeabur shows it and cannot create or change it.
        unmanaged: bool,
    },
    /// No service or database that is known.
    Other {
        /// No Pod mounts it and no object owns or names it, so it can be deleted. Said only in a
        /// project's document, and only when everything that could use it was read.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        removable: bool,
    },
}

/// A service that uses a disk, with the fields of `Service`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiskUser {
    /// Its kind.
    pub kind: WorkloadKind,
    /// Its name.
    pub name: String,
    /// The name to show instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// The app it says it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    /// The kind of data store it is, if it is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_store: Option<DataStore>,
}

/// A workload, reduced to what the rules read.
pub(crate) struct Workload {
    pub key: ObjectKey,
    pub user: DiskUser,
    pub owner: Option<ObjectKey>,
    /// The size and class of its claim templates, by name.
    pub templates: BTreeMap<String, (Option<String>, Option<String>)>,
    /// The first mount of each claim and claim template outside its init containers.
    pub mounts: Vec<Mount>,
}

pub(crate) struct Mount {
    /// The claim, or the claim template.
    pub claim: String,
    pub template: bool,
    pub container: String,
    pub path: String,
}

impl Workload {
    /// `claim_templates` are those of a StatefulSet.
    pub(crate) fn of(
        kind: WorkloadKind,
        key: ObjectKey,
        meta: &ObjectMeta,
        pod: Option<&PodSpec>,
        claim_templates: &[PersistentVolumeClaim],
    ) -> Self {
        let containers = pod.map_or(&[][..], |pod| &pod.containers);
        let init_containers = pod.and_then(|pod| pod.init_containers.as_ref());
        let image = containers
            .iter()
            .chain(init_containers.into_iter().flatten())
            .find_map(|container| data_store_image(container.image.as_deref()?));
        // A StatefulSet has a row here only for a disk, which makes it a data store.
        let by_storage = (kind == WorkloadKind::StatefulSet).then_some(DataStore::Other);
        let app = (meta.labels.as_ref()).and_then(|labels| labels.get("app.kubernetes.io/name"));
        let templates: BTreeMap<_, _> = (claim_templates.iter())
            .map(|template| {
                let spec = template.spec.as_ref();
                let requests = spec.and_then(|s| s.resources.as_ref()?.requests.as_ref());
                let size = requests.and_then(|r| r.get("storage")).map(|q| q.0.clone());
                let name = template.metadata.name.clone().unwrap_or_default();
                let class = spec.and_then(|s| s.storage_class_name.clone());
                (name, (size, class))
            })
            .collect();
        let claim_of = |volume: &str| {
            // A claim template takes precedence over a volume with the same name.
            if templates.contains_key(volume) {
                return Some((volume.to_owned(), true));
            }
            let mut volumes = pod?.volumes.iter().flatten();
            let source = volumes.find(|v| v.name == volume)?;
            let claim = source.persistent_volume_claim.as_ref()?;
            Some((claim.claim_name.clone(), false))
        };
        let mut mounts: Vec<Mount> = Vec::new();
        for container in containers {
            for mount in container.volume_mounts.iter().flatten() {
                if let Some((claim, template)) = claim_of(&mount.name)
                    && !mounts
                        .iter()
                        .any(|m| (&m.claim, m.template) == (&claim, template))
                {
                    mounts.push(Mount {
                        claim,
                        template,
                        container: container.name.clone(),
                        path: mount.mount_path.clone(),
                    });
                }
            }
        }
        Self {
            owner: ObjectKey::controller(&key.namespace, OwnerGraph::references(meta)),
            user: DiskUser {
                kind,
                name: key.name.clone(),
                display_name: display_name(meta.annotations.as_ref(), &Conventions::ZEABUR),
                app_name: app
                    .filter(|app| !app.is_empty() && **app != key.name)
                    .cloned(),
                data_store: image.or(by_storage),
            },
            key,
            templates,
            mounts,
        }
    }

    /// Whether a claim template of this StatefulSet made `claim`.
    fn made(&self, claim: &str) -> bool {
        self.templates
            .keys()
            .any(|template| created_by_claim_template(claim, template, &self.key.name))
    }
}

/// A claim: where its data is, and what controls it.
pub(crate) struct Claim {
    pub namespace: String,
    pub storage: ClaimStorage,
    pub owner: Option<ObjectKey>,
    /// Whether it can be deleted when no service or database has it.
    pub removable: bool,
}

impl Claim {
    pub(crate) fn of(storage: ClaimStorage, claim: &PersistentVolumeClaim) -> Self {
        let namespace = claim.metadata.namespace.clone().unwrap_or_default();
        Self {
            owner: ObjectKey::controller(&namespace, OwnerGraph::references(&claim.metadata)),
            namespace,
            storage,
            removable: false,
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.storage.claim
    }
}

/// A database, reduced to what the rules read.
pub(crate) struct DatabaseDisk {
    pub key: ObjectKey,
    pub used_by: DiskUse,
    pub size: Option<String>,
    pub storage_class: Option<String>,
}

impl DatabaseDisk {
    pub(crate) fn of(key: ObjectKey, database: Database) -> Self {
        Self {
            key,
            used_by: DiskUse::Database {
                name: database.id.name,
                engine: database.id.engine,
                provider: database.id.provider,
                unmanaged: database.id.unmanaged,
            },
            size: database.overview.storage,
            storage_class: database.overview.storage_class,
        }
    }
}

/// What the rules read of one namespace.
#[derive(Default)]
pub(crate) struct Namespace<'a> {
    /// By name.
    pub claims: &'a [Claim],
    /// By kind and name.
    pub workloads: Vec<&'a Workload>,
    pub databases: Vec<&'a DatabaseDisk>,
    /// The node of a pod of each workload, by its kind and name.
    pub nodes: BTreeMap<(WorkloadKind, &'a str), &'a str>,
}

/// The disks of the project that `snapshot` and `document` were read for, with its `databases`.
pub(crate) fn of_project(
    snapshot: &Snapshot,
    document: &ProjectDocument,
    databases: &Found,
) -> Vec<Disk> {
    let project = &document.project;
    let read = !workloads_unread(&document.errors) && databases.errors.is_empty();
    let mounted = storage::mounted(&snapshot.pods);
    let orphans: BTreeSet<&str> = (project.resources.iter())
        .filter(|r| r.kind == ResourceKind::PersistentVolumeClaim)
        .filter(|r| r.attribution.ownership == Ownership::Orphan)
        .map(|r| r.name.as_str())
        .collect();
    let mut claims: Vec<Claim> = (snapshot.persistent_volume_claims.iter())
        .map(|claim| {
            let storage = storage::claim(&project.namespace, claim, &[], &BTreeSet::new());
            let name = storage.claim.as_str();
            let unused = orphans.contains(name) && !mounted.contains(name);
            let removable = read && unused && !storage.owned;
            Claim {
                removable,
                ..Claim::of(storage, claim)
            }
        })
        .collect();
    claims.sort_by(|a, b| a.name().cmp(b.name()));
    let workloads: Vec<Workload> = (zeabur_graph::workloads(snapshot).into_iter())
        .map(|w| {
            Workload::of(
                w.kind(),
                w.key(),
                w.meta(),
                w.pod_spec(),
                w.claim_templates(),
            )
        })
        .collect();
    let known: Vec<DatabaseDisk> = (databases.items.iter())
        .filter_map(|d| Some(DatabaseDisk::of(members::key_of(&d.object)?, d.clone())))
        .collect();
    let nodes = project.services.iter().filter_map(|service| {
        let node = service.pods.iter().find_map(|pod| pod.node.as_deref())?;
        let workload = &service.workload;
        Some(((workload.kind, workload.name.as_str()), node))
    });
    disks(&Namespace {
        claims: &claims,
        workloads: workloads.iter().collect(),
        databases: known.iter().collect(),
        nodes: nodes.collect(),
    })
}

/// The disks of a project's namespace: its services', its databases', then the claims left.
pub(crate) fn disks(namespace: &Namespace<'_>) -> Vec<Disk> {
    let mut found = service_disks(namespace);
    let mut covered: BTreeSet<String> = found.iter().flat_map(|d| d.claims.clone()).collect();
    let mut under: BTreeMap<&ObjectKey, Vec<&Claim>> = BTreeMap::new();
    for claim in namespace.claims {
        let owner = claim.owner.as_ref().or_else(|| namespace.maker(claim));
        if !covered.contains(claim.name())
            && let Some(top) = namespace.top(owner)
        {
            under.entry(top).or_default().push(claim);
        }
    }
    for database in &namespace.databases {
        let claims = under.remove(&database.key).unwrap_or_default();
        let Some(first) = claims.first() else {
            continue;
        };
        let names: Vec<String> = claims.iter().map(|c| c.name().to_owned()).collect();
        covered.extend(names.iter().cloned());
        found.push(Disk {
            key: format!("{}/{}", database.key.kind, database.key.name),
            used_by: database.used_by.clone(),
            storage_class: (database.storage_class.clone())
                .or_else(|| first.storage.storage_class.clone()),
            size: (database.size.clone()).or_else(|| first.storage.requested.clone()),
            node: None,
            claims: names,
        });
    }
    let left = (namespace.claims.iter())
        .filter(|claim| !covered.contains(claim.name()))
        .map(loose);
    found.extend(left);
    found
}

/// The disk of one claim that no service or database has.
pub(crate) fn loose(claim: &Claim) -> Disk {
    let storage = &claim.storage;
    Disk {
        key: storage.claim.clone(),
        used_by: DiskUse::Other {
            removable: claim.removable,
        },
        claims: vec![storage.claim.clone()],
        storage_class: storage.storage_class.clone(),
        size: (storage.capacity.clone()).or_else(|| storage.requested.clone()),
        node: None,
    }
}

/// One disk for each claim or claim template a service mounts; services that share one are its
/// users.
fn service_disks(namespace: &Namespace<'_>) -> Vec<Disk> {
    let mut found: Vec<Disk> = Vec::new();
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    for workload in &namespace.workloads {
        let (kind, name) = (workload.key.kind.as_str(), workload.key.name.as_str());
        // The CronJob of a run is the user, also of the disk that a finished run mounted.
        if workload.user.kind == WorkloadKind::Job && workload.owner.is_some() {
            continue;
        }
        let top = namespace.top(workload.owner.as_ref());
        if top.is_some_and(|top| database_engine(&top.group, &top.kind).is_some()) {
            continue;
        }
        let is_set = workload.user.kind == WorkloadKind::StatefulSet;
        for mount in &workload.mounts {
            // A template's claims are its StatefulSet's own, though another's has the same name.
            let key = if mount.template {
                format!("{kind}/{name}/{}", mount.claim)
            } else {
                mount.claim.clone()
            };
            if let Some(shared) = at.get(&key).and_then(|at| found.get_mut(*at)) {
                if let DiskUse::Service { users, .. } = &mut shared.used_by {
                    users.push(workload.user.clone());
                }
                continue;
            }
            at.insert(key.clone(), found.len());
            let made = |c: &&Claim| created_by_claim_template(c.name(), &mount.claim, name);
            let (claims, first): (Vec<String>, _) = if mount.template {
                let made: Vec<&Claim> = namespace.claims.iter().filter(made).collect();
                let names = made.iter().map(|c| c.name().to_owned()).collect();
                (names, made.first().copied())
            } else {
                (
                    vec![mount.claim.clone()],
                    find(namespace.claims, &mount.claim),
                )
            };
            // Before a claim exists, its template says what it asks for.
            let asked = || workload.templates.get(&mount.claim).cloned();
            let (size, storage_class) = first
                .map(|Claim { storage: s, .. }| (s.requested.clone(), s.storage_class.clone()))
                .or_else(|| mount.template.then(asked)?)
                .unwrap_or_default();
            found.push(Disk {
                key,
                used_by: DiskUse::Service {
                    users: vec![workload.user.clone()],
                    container: mount.container.clone(),
                    mount_path: mount.path.clone(),
                },
                claims,
                storage_class,
                size,
                node: (namespace.nodes.get(&(workload.user.kind, name)))
                    .filter(|_| !is_set)
                    .map(|node| (*node).to_owned()),
            });
        }
    }
    found
}

impl<'a> Namespace<'a> {
    /// The StatefulSet whose claim template made `claim`, when exactly one did.
    fn maker(&self, claim: &Claim) -> Option<&'a ObjectKey> {
        let mut made = self.workloads.iter().filter(|w| w.made(claim.name()));
        match (made.next(), made.next()) {
            (Some(set), None) => Some(&set.key),
            _ => None,
        }
    }

    /// Where the walk up the controllers from `owner` ends: at the first object that is no
    /// workload, such as a database, or at a workload that nothing controls.
    fn top<'k>(&self, owner: Option<&'k ObjectKey>) -> Option<&'k ObjectKey>
    where
        'a: 'k,
    {
        let mut top = owner?;
        // The bound ends a cycle: a workload is at most a few steps from its top.
        for _ in 0..WorkloadKind::ALL.len() {
            let workload = self.workloads.iter().find(|w| w.key == *top);
            let Some(owner) = workload.and_then(|w| w.owner.as_ref()) else {
                break;
            };
            top = owner;
        }
        Some(top)
    }
}

/// The claim called `name` among `claims`, which are by name.
pub(crate) fn find<'a>(claims: &'a [Claim], name: &str) -> Option<&'a Claim> {
    let at = claims.binary_search_by(|claim| claim.name().cmp(name));
    claims.get(at.ok()?)
}
