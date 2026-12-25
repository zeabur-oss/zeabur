//! Whose disk each claim is, and which disks nothing uses: one set of rules for the disks of the
//! whole cluster (`crate::cluster::disk_list`) and of one project.
//!
//! | Kind | The claims of |
//! | --- | --- |
//! | `service` | one volume of a workload: one claim, or one for each replica of a StatefulSet |
//! | `database` | a database that an operator runs, by the owner references that lead to it |
//! | `unused` | nothing: no pod template, pod or owner names the claim |
//! | `other` | anything else, such as a pod that no service runs, or a cluster component |
//!
//! "Unused" leads people to delete data, so it is said only when every list that can name a claim
//! was read to its end: pods, the workloads, KEDA's `ScaledJob`s, databases and the claims. A kind
//! Zeabur does not read (a `ReplicaSet` without an owner, another project's custom resource) shows
//! only through its pods, so while it runs none its disk is taken for unused.
//!
//! An operator's own workload is no service: its claims are its database's.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_graph::{ObjectKey, created_by_claim_template};
use zeabur_kube::k8s_openapi::api::core::v1::{
    PersistentVolumeClaim, PersistentVolumeClaimVolumeSource, VolumeMount,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use zeabur_model::adapters::images::{DataStore, data_store_image};
use zeabur_model::adapters::operators::database_engine;
use zeabur_model::adapters::{Conventions, api_group};
use zeabur_model::{WorkloadKind, display_name};
use zeabur_modules::databases::{Database, Engine};

use crate::projects::storage::ClaimStorage;

/// What uses a disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DiskUse {
    /// Services of a project.
    #[serde(rename_all = "camelCase")]
    Service {
        /// The services, by kind and name.
        users: Vec<DiskUser>,
        /// The folder the first of them keeps on it.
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
    /// Nothing refers to it, and everything that could was read.
    Unused,
    /// Something that is no service, or it is not known.
    Other,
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

/// A disk before its place and room are known.
pub(crate) struct Disk<'a> {
    pub used_by: DiskUse,
    /// The names of its claims, sorted; one that does not exist yet is among them.
    pub names: Vec<String>,
    /// The claims of those that exist.
    pub claims: Vec<&'a Claim>,
    pub storage_class: Option<String>,
    pub size: Option<String>,
    /// A node a replica that uses it runs on, for a disk that all replicas share.
    pub node: Option<String>,
}

/// The parts of an object's metadata that the rules read.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Meta {
    pub name: String,
    pub namespace: String,
    pub uid: String,
    pub labels: BTreeMap<String, String>,
    pub annotations: BTreeMap<String, String>,
    pub owner_references: Vec<OwnerReference>,
}

impl Meta {
    fn key(&self, group: &str, kind: &str) -> ObjectKey {
        ObjectKey {
            namespace: self.namespace.clone(),
            group: group.to_owned(),
            kind: kind.to_owned(),
            name: self.name.clone(),
            uid: self.uid.clone(),
        }
    }
}

/// The controller among `owners` of an object in `namespace`.
fn controller(namespace: &str, owners: &[OwnerReference]) -> Option<ObjectKey> {
    let owner = owners.iter().find(|o| o.controller == Some(true))?;
    Some(ObjectKey {
        namespace: namespace.to_owned(),
        group: api_group(&owner.api_version).to_owned(),
        kind: owner.kind.clone(),
        name: owner.name.clone(),
        uid: owner.uid.clone(),
    })
}

/// A workload, or a KEDA `ScaledJob`, as far as it says which claims its pods use.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct WorkloadObject {
    metadata: Meta,
    spec: WorkloadSpec,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct WorkloadSpec {
    template: PodTemplate,
    /// A CronJob's.
    job_template: JobTemplate,
    /// A `ScaledJob`'s.
    job_target_ref: JobSpec,
    volume_claim_templates: Vec<PersistentVolumeClaim>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct JobTemplate {
    spec: JobSpec,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct JobSpec {
    template: PodTemplate,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PodTemplate {
    spec: PodSpec,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct PodSpec {
    containers: Vec<Container>,
    init_containers: Vec<Container>,
    volumes: Vec<Volume>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Container {
    image: String,
    volume_mounts: Vec<VolumeMount>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Volume {
    name: String,
    persistent_volume_claim: Option<PersistentVolumeClaimVolumeSource>,
}

impl WorkloadObject {
    /// Each claim the volumes of a `ScaledJob`'s pods name, with its namespace.
    pub(crate) fn scaled_job_claims(self) -> Vec<(String, String)> {
        let namespace = self.metadata.namespace;
        claimed(self.spec.job_target_ref.template.spec.volumes)
            .map(|(_, claim)| (namespace.clone(), claim))
            .collect()
    }
}

/// The volumes that are claims: the name of each and its claim.
fn claimed(volumes: Vec<Volume>) -> impl Iterator<Item = (String, String)> {
    volumes
        .into_iter()
        .filter_map(|volume| Some((volume.name, volume.persistent_volume_claim?.claim_name)))
}

/// A workload, reduced to what the rules read.
pub(crate) struct Workload {
    pub key: ObjectKey,
    pub kind: WorkloadKind,
    owner: Option<ObjectKey>,
    user: DiskUser,
    /// The claims its volumes name, by volume.
    volumes: BTreeMap<String, String>,
    /// The size and class of its claim templates, by name.
    templates: BTreeMap<String, (Option<String>, Option<String>)>,
    /// The name of the volume and the path of each mount outside its init containers.
    mounts: Vec<(String, String)>,
}

impl Workload {
    pub(crate) fn of(kind: WorkloadKind, group: &str, object: WorkloadObject) -> Self {
        let WorkloadObject { metadata, spec } = object;
        let pod = if kind == WorkloadKind::CronJob {
            spec.job_template.spec.template.spec
        } else {
            spec.template.spec
        };
        let image = pod
            .containers
            .iter()
            .chain(&pod.init_containers)
            .find_map(|container| data_store_image(&container.image));
        // A StatefulSet has a row here only for a disk, which makes it a data store.
        let by_storage = (kind == WorkloadKind::StatefulSet).then_some(DataStore::Other);
        Self {
            key: metadata.key(group, kind.as_str()),
            kind,
            owner: controller(&metadata.namespace, &metadata.owner_references),
            user: DiskUser {
                kind,
                display_name: display_name(Some(&metadata.annotations), &Conventions::ZEABUR),
                app_name: metadata
                    .labels
                    .get("app.kubernetes.io/name")
                    .filter(|name| !name.is_empty() && **name != metadata.name)
                    .cloned(),
                data_store: image.or(by_storage),
                name: metadata.name,
            },
            volumes: claimed(pod.volumes).collect(),
            templates: spec
                .volume_claim_templates
                .into_iter()
                .map(|template| {
                    let spec = template.spec.unwrap_or_default();
                    let size = spec
                        .resources
                        .and_then(|r| r.requests?.remove("storage"))
                        .map(|quantity| quantity.0);
                    let name = template.metadata.name.unwrap_or_default();
                    (name, (size, spec.storage_class_name))
                })
                .collect(),
            mounts: pod
                .containers
                .into_iter()
                .flat_map(|container| container.volume_mounts)
                .map(|mount| (mount.name, mount.mount_path))
                .collect(),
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
    owner: Option<ObjectKey>,
}

impl Claim {
    pub(crate) fn of(storage: ClaimStorage, claim: &PersistentVolumeClaim) -> Self {
        let namespace = claim.metadata.namespace.clone().unwrap_or_default();
        let owners = claim.metadata.owner_references.as_deref();
        Self {
            owner: controller(&namespace, owners.unwrap_or_default()),
            namespace,
            storage,
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.storage.claim
    }
}

/// A database, reduced to what the rules read.
pub(crate) struct DatabaseDisk {
    pub key: ObjectKey,
    used_by: DiskUse,
    size: Option<String>,
    storage_class: Option<String>,
}

impl DatabaseDisk {
    pub(crate) fn of(key: ObjectKey, database: Database) -> Self {
        Self {
            key,
            used_by: DiskUse::Database {
                name: database.name,
                engine: database.engine,
                provider: database.provider,
                unmanaged: database.unmanaged,
            },
            size: database.storage,
            storage_class: database.storage_class,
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
    /// The claims that pods and `ScaledJob`s name.
    pub named: BTreeSet<&'a str>,
    /// The node of a pod of each workload, by its kind and name.
    pub nodes: BTreeMap<(&'a str, &'a str), &'a str>,
    /// Every list that can name a claim was read to its end.
    pub complete: bool,
}

/// The disks of a project's namespace: its services', its databases', then the claims left.
pub(crate) fn disks<'a>(namespace: &Namespace<'a>) -> Vec<Disk<'a>> {
    let mut found = service_disks(namespace);
    let mut covered: BTreeSet<&str> = found
        .iter()
        .flat_map(|disk| disk.claims.iter().map(|claim| claim.name()))
        .collect();
    let mut owned: BTreeMap<&ObjectKey, Vec<&Claim>> = BTreeMap::new();
    for claim in namespace.claims {
        let owner = claim.owner.as_ref().or_else(|| namespace.maker(claim));
        if let Some(top) = namespace
            .top(owner)
            .filter(|_| !covered.contains(claim.name()))
        {
            owned.entry(top).or_default().push(claim);
        }
    }
    for database in &namespace.databases {
        let claims = owned.remove(&database.key).unwrap_or_default();
        let Some(first) = claims.first() else {
            continue;
        };
        covered.extend(claims.iter().map(|claim| claim.name()));
        found.push(Disk {
            used_by: database.used_by.clone(),
            names: claims.iter().map(|claim| claim.name().to_owned()).collect(),
            storage_class: (database.storage_class.clone())
                .or_else(|| first.storage.storage_class.clone()),
            size: database.size.clone(),
            node: None,
            claims,
        });
    }
    let left = namespace
        .claims
        .iter()
        .filter(|claim| !covered.contains(claim.name()))
        .map(|claim| {
            let unused = namespace.complete && !namespace.uses(claim);
            loose(
                claim,
                if unused {
                    DiskUse::Unused
                } else {
                    DiskUse::Other
                },
            )
        });
    found.extend(left);
    found
}

/// The disk of one claim that no service or database has.
pub(crate) fn loose(claim: &Claim, used_by: DiskUse) -> Disk<'_> {
    let storage = &claim.storage;
    Disk {
        used_by,
        names: vec![storage.claim.clone()],
        claims: vec![claim],
        storage_class: storage.storage_class.clone(),
        size: storage
            .capacity
            .clone()
            .or_else(|| storage.requested.clone()),
        node: None,
    }
}

/// One disk for each set of claims a service mounts; services that share one are its users.
fn service_disks<'a>(namespace: &Namespace<'a>) -> Vec<Disk<'a>> {
    let mut found: Vec<Disk<'a>> = Vec::new();
    // A StatefulSet's claims are its own, though another's templates have the same names.
    let mut at: BTreeMap<(&str, Vec<String>), usize> = BTreeMap::new();
    for workload in &namespace.workloads {
        let top = namespace.top(workload.owner.as_ref());
        if top.is_some_and(|top| database_engine(&top.group, &top.kind).is_some()) {
            continue;
        }
        let set =
            (workload.kind == WorkloadKind::StatefulSet).then_some(workload.key.name.as_str());
        let mut seen = BTreeSet::new();
        for (volume, mount_path) in &workload.mounts {
            let template = workload.templates.get(volume);
            let named = match (workload.volumes.get(volume), template) {
                (Some(claim), _) => claim,
                (None, Some(_)) => volume,
                (None, None) => continue,
            };
            if !seen.insert(named) {
                continue;
            }
            let claims: Vec<&Claim> = (namespace.claims.iter())
                .filter(|claim| {
                    claim.name() == named
                        || set
                            .is_some_and(|set| created_by_claim_template(claim.name(), named, set))
                })
                .collect();
            let names: Vec<String> = if claims.is_empty() {
                vec![named.clone()]
            } else {
                claims.iter().map(|claim| claim.name().to_owned()).collect()
            };
            let key = (set.unwrap_or_default(), names.clone());
            if let Some(shared) = at.get(&key).and_then(|at| found.get_mut(*at)) {
                if let DiskUse::Service { users, .. } = &mut shared.used_by {
                    users.push(workload.user.clone());
                }
                continue;
            }
            at.insert(key, found.len());
            let first = claims.first().map(|claim| &claim.storage);
            let (size, storage_class) = first.map_or_else(
                || template.cloned().unwrap_or_default(),
                |first| (first.requested.clone(), first.storage_class.clone()),
            );
            found.push(Disk {
                used_by: DiskUse::Service {
                    users: vec![workload.user.clone()],
                    mount_path: mount_path.clone(),
                },
                names,
                claims,
                storage_class,
                size,
                node: (namespace.nodes)
                    .get(&(workload.kind.as_str(), workload.key.name.as_str()))
                    .filter(|_| set.is_none())
                    .map(|node| (*node).to_owned()),
            });
        }
    }
    found
}

impl<'a> Namespace<'a> {
    /// Whether something names `claim`: an owner, a pod template, a pod or a claim template.
    fn uses(&self, claim: &Claim) -> bool {
        let name = claim.name();
        claim.storage.owned
            || self.named.contains(name)
            || (self.workloads.iter())
                .any(|w| w.volumes.values().any(|v| v == name) || w.made(name))
    }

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
