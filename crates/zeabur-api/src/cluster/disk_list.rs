//! Every disk of the cluster in one answer: whose it is (the rules are in
//! `crate::projects::disks`), whether a Pod mounts it, where it is and how full it is.
//!
//! Read as the person, in lists over the whole cluster, so the number of reads does not follow the
//! number of projects. Each object is reduced as it arrives to the few fields a row needs, and a
//! list stops at 5,000 objects.
//!
//! Without the right to list the claims there are no rows. Any other list that is refused or cut is
//! named in `errors` and the rows stay. The claims are read before the Pods: a disk made in between
//! is not listed yet, rather than listed without its Pod.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use futures_util::future::{join, join_all};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::isolation::PLATFORM_LABEL;
use zeabur_core::names::{LABEL_PROJECT, is_system_namespace};
use zeabur_core::problem::Status;
use zeabur_graph::ObjectKey;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use zeabur_kube::k8s_openapi::api::core::v1::{
    Container, Namespace, PersistentVolume, PersistentVolumeClaim, Pod, PodSpec,
    Volume as PodVolume, VolumeMount,
};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use zeabur_kube::{Cluster, ClusterExt as _, ClusterPod, DynamicObject, ResourceRef};
use zeabur_model::{Listed, ProjectDetails, WorkloadKind};
use zeabur_modules::databases::{Database, DatabaseProvider, Objects, PROVIDERS};
use zeabur_modules::longhorn;

use super::{WIDE_LIMIT, disks};
use crate::error::{ApiError, Problems, list_of};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::projects::disks::{self as rules, Claim, DatabaseDisk, Disk, Workload};
use crate::projects::storage::{self, ClaimStorage, StorageClassView};
use crate::projects::usage::{VolumeUsage, volume_usage};
use crate::views::{refused, unread};

const ID: &str = "cluster/disks";

/// The disks of the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterDisks {
    /// `cluster/disks`.
    pub id: String,
    /// Each disk, by namespace. Not read: the refusal of `list` on the claims of every namespace.
    pub disks: Listed<ClusterDisk>,
    /// The cluster's `StorageClasses`, the default first.
    pub classes: Vec<StorageClassView>,
    /// The list of claims stopped at 5,000: there are more.
    pub partial: bool,
    /// Why how full the disks are was not read: `404` when there is no metrics store.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_error: Option<Status>,
    /// The other lists that were refused, or cut at 5,000.
    pub errors: Vec<Status>,
}

/// One disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterDisk {
    /// Its namespace.
    pub namespace: String,
    /// The project or namespace as people know it; absent for one that holds cluster components:
    /// Kubernetes' own and the ones Zeabur's catalogue installs into.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its namespace is a project. Without `list` on namespaces, each one may be.
    pub project: bool,
    /// The disk and what uses it.
    #[serde(flatten)]
    pub disk: Disk,
    /// Where the data of each claim that exists is.
    pub storage: Vec<ClaimStorage>,
    /// How full each claim is that the metrics store has values for.
    pub usage: Vec<VolumeUsage>,
}

/// Every disk of the cluster, read as you. The answer has no rows when you may not list the claims
/// of every namespace, and names in `errors` what else could not be read.
#[utoipa::path(get, path = "/api/v1/cluster/disks", tag = "cluster",
    operation_id = "listClusterDisks",
    responses((status = 200, body = ClusterDisks), Problems<403>))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ClusterDisks>, ApiError> {
    let cluster = cluster.as_ref();
    let resource = ResourceRef::of::<StorageClass>();
    let read_classes = read(cluster, &resource, None, std::convert::identity).await;
    let known = &read_classes.items;
    let local = super::components::local_path_drivers(&state, known).await;
    let classes = storage::views(known, &local);

    let resource = ResourceRef::of::<PersistentVolumeClaim>();
    let keep = |claim: PersistentVolumeClaim| {
        let namespace = claim.metadata.namespace.as_deref().unwrap_or_default();
        Claim::of(storage::claim(namespace, &claim, known, &local), &claim)
    };
    let mut claims = match cluster
        .list_reduced(&resource, None, WIDE_LIMIT, keep)
        .await
    {
        Ok(claims) => claims.unwrap_or_default(),
        Err(error) => {
            let refusal = error
                .into_unreadable(resource.listed_in(None))
                .map_err(|e| ApiError::from(e.into_problem("the cluster's claims")))?;
            return Ok(Json(ClusterDisks {
                id: ID.to_owned(),
                disks: Listed::Error(refusal.into()),
                classes,
                partial: false,
                usage_error: None,
                errors: Vec::new(),
            }));
        }
    };
    claims
        .items
        .sort_by(|a, b| (&a.namespace, a.name()).cmp(&(&b.namespace, b.name())));

    let resource = ResourceRef::of::<Namespace>();
    let (mut users, namespaces, (volumes, unplaced), asked) = futures_util::join!(
        Users::read(cluster),
        read(cluster, &resource, None, Place::of),
        volumes(cluster),
        disks::ask(cluster, &state, disks::Disks::Volumes(None)),
    );
    // Without the namespaces, each one may be a project.
    let unnamed = namespaces.error.is_some();
    let errors = (read_classes.error.into_iter())
        .chain(std::mem::take(&mut users.errors))
        .chain(namespaces.error)
        .chain(unplaced)
        .collect();
    let (usage, usage_error) = match asked.samples {
        Ok(samples) => (volume_usage(&samples), None),
        Err(error) => (BTreeMap::new(), Some(error)),
    };
    let mounted = users.mounted();
    for claim in &mut claims.items {
        let found = mounted.contains(&(claim.namespace.as_str(), claim.name()));
        claim
            .storage
            .set_mounted((found || users.pods_known).then_some(found));
        let volume = claim.storage.volume.as_ref();
        if let Some(volume) = volume.and_then(|name| volumes.get(name)) {
            claim.storage.pinned = Some(volume.pinned);
            claim.storage.node.clone_from(&volume.node);
            claim.storage.longhorn.clone_from(&volume.longhorn);
        }
    }

    let places: BTreeMap<String, Place> = namespaces.items.into_iter().collect();
    let mut by_namespace = users.by_namespace();
    let mut rows = Vec::new();
    for claims in claims.items.chunk_by(|a, b| a.namespace == b.namespace) {
        let Some(name) = claims.first().map(|claim| claim.namespace.as_str()) else {
            continue;
        };
        let place = places.get(name);
        let project = place.map_or(unnamed, |place| place.project);
        let title = place.map_or_else(
            || (project || !is_system_namespace(name)).then(|| name.to_owned()),
            |place| (project || !place.component).then(|| place.title.clone()),
        );
        let found = if project {
            rules::disks(&rules::Namespace {
                claims,
                ..by_namespace.remove(name).unwrap_or_default()
            })
        } else {
            claims.iter().map(rules::loose).collect()
        };
        rows.extend(
            found
                .into_iter()
                .map(|disk| row(disk, name, claims, title.clone(), project, &usage)),
        );
    }
    Ok(Json(ClusterDisks {
        id: ID.to_owned(),
        disks: Listed::Items(rows),
        classes,
        partial: claims.truncated,
        usage_error,
        errors,
    }))
}

fn row(
    disk: Disk,
    namespace: &str,
    claims: &[Claim],
    title: Option<String>,
    project: bool,
    usage: &BTreeMap<(String, String), VolumeUsage>,
) -> ClusterDisk {
    ClusterDisk {
        namespace: namespace.to_owned(),
        title,
        project,
        usage: (disk.claims.iter())
            .filter_map(|claim| usage.get(&(namespace.to_owned(), claim.clone())).cloned())
            .collect(),
        storage: (disk.claims.iter())
            .filter_map(|claim| Some(rules::find(claims, claim)?.storage.clone()))
            .collect(),
        disk,
    }
}

/// What a list gave, and why it is not all of it.
struct Read<K> {
    items: Vec<K>,
    error: Option<Status>,
}

/// The objects of `resource`, each reduced by `keep`; none when its API is not installed.
async fn read<T: DeserializeOwned, K: Send>(
    cluster: &dyn Cluster,
    resource: &ResourceRef,
    namespace: Option<&str>,
    keep: impl FnMut(T) -> K + Send,
) -> Read<K> {
    match cluster
        .list_reduced(resource, namespace, WIDE_LIMIT, keep)
        .await
    {
        Ok(read) => {
            let read = read.unwrap_or_default();
            Read {
                items: read.items,
                error: read.truncated.then(|| cut(resource)),
            }
        }
        Err(error) => Read {
            items: Vec::new(),
            error: Some(unread(resource.listed_in(namespace), error)),
        },
    }
}

/// The objects of several lists, with why some are missing added to `errors`.
fn all_of<K>(reads: impl IntoIterator<Item = Read<K>>, errors: &mut Vec<Status>) -> Vec<K> {
    let mut items = Vec::new();
    for read in reads {
        errors.extend(read.error);
        items.extend(read.items);
    }
    items
}

/// The list of `resource` stopped at [`WIDE_LIMIT`].
fn cut(resource: &ResourceRef) -> Status {
    let status = Status::new(
        413,
        "RequestEntityTooLarge",
        format!("There are more than {WIDE_LIMIT}, too many to read here."),
    );
    refused(resource.listed_in(None), status)
}

/// A namespace as the page names it.
struct Place {
    project: bool,
    component: bool,
    title: String,
}

impl Place {
    fn of(namespace: Namespace) -> (String, Self) {
        let metadata = namespace.metadata;
        let labels = metadata.labels.unwrap_or_default();
        let name = metadata.name.unwrap_or_default();
        let project = labels.contains_key(LABEL_PROJECT);
        let shown = ProjectDetails::from_annotations(metadata.annotations.as_ref()).display_name;
        let place = Self {
            project,
            component: is_system_namespace(&name) || labels.contains_key(PLATFORM_LABEL),
            title: shown.filter(|_| project).unwrap_or_else(|| name.clone()),
        };
        (name, place)
    }
}

/// What uses claims, over the whole cluster.
struct Users {
    /// The ones that have not finished.
    pods: Vec<ClusterPod>,
    /// Every one of them was read.
    pods_known: bool,
    workloads: Vec<Workload>,
    databases: Vec<DatabaseDisk>,
    errors: Vec<Status>,
}

impl Users {
    async fn read(cluster: &dyn Cluster) -> Self {
        let kinds = [
            (WorkloadKind::CronJob, ResourceRef::of::<CronJob>()),
            (WorkloadKind::DaemonSet, ResourceRef::of::<DaemonSet>()),
            (WorkloadKind::Deployment, ResourceRef::of::<Deployment>()),
            (WorkloadKind::Job, ResourceRef::of::<Job>()),
            (WorkloadKind::StatefulSet, ResourceRef::of::<StatefulSet>()),
        ];
        let (pods, workloads, databases) = futures_util::join!(
            cluster.cluster_pods(WIDE_LIMIT),
            join_all(kinds.iter().map(|(kind, resource)| {
                read(cluster, resource, None, |object: Slim<SlimSpec>| {
                    object.workload(*kind, resource)
                })
            })),
            join_all(
                PROVIDERS
                    .iter()
                    .map(|provider| databases(cluster, provider))
            ),
        );
        let mut errors = Vec::new();
        let pods_known = pods.as_ref().is_ok_and(|read| !read.truncated);
        let pods = match pods {
            Ok(read) => {
                errors.extend(read.truncated.then(|| cut(&ResourceRef::of::<Pod>())));
                read.pods
            }
            Err(error) => {
                errors.push(unread(list_of::<Pod>(None), error));
                Vec::new()
            }
        };
        let workloads = all_of(workloads, &mut errors);
        let databases = all_of(databases, &mut errors);
        Self {
            pods,
            pods_known,
            workloads,
            databases,
            errors,
        }
    }

    /// The namespace and name of each claim a Pod mounts.
    fn mounted(&self) -> BTreeSet<(&str, &str)> {
        self.pods
            .iter()
            .flat_map(|pod| pod.claims.iter().map(|claim| (&*pod.namespace, &**claim)))
            .collect()
    }

    /// What the rules read of each namespace, but for its claims.
    fn by_namespace(&self) -> BTreeMap<&str, rules::Namespace<'_>> {
        let mut all: BTreeMap<&str, rules::Namespace<'_>> = BTreeMap::new();
        for workload in &self.workloads {
            let namespace = all.entry(&workload.key.namespace).or_default();
            namespace.workloads.push(workload);
        }
        for database in &self.databases {
            let namespace = all.entry(&database.key.namespace).or_default();
            namespace.databases.push(database);
        }
        for pod in &self.pods {
            if let (Some(workload), Some(node)) = (&pod.workload, &pod.node_name)
                && let Some(kind) = WorkloadKind::of(&workload.object.group, &workload.object.kind)
            {
                let nodes = &mut all.entry(&pod.namespace).or_default().nodes;
                nodes.insert((kind, &workload.object.name), node);
            }
        }
        for namespace in all.values_mut() {
            namespace
                .workloads
                .sort_by_key(|w| (w.user.kind, &w.key.name));
        }
        all
    }
}

/// An object with only the fields that [`Workload::of`] reads. Decoding whole workloads, with their
/// `managedFields` and environments, makes the list a fifth slower.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Slim<S> {
    metadata: SlimMeta,
    spec: S,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SlimMeta {
    name: Option<String>,
    namespace: Option<String>,
    uid: Option<String>,
    labels: Option<BTreeMap<String, String>>,
    annotations: Option<BTreeMap<String, String>>,
    owner_references: Option<Vec<OwnerReference>>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SlimSpec {
    template: Slim<SlimPod>,
    /// A CronJob's.
    job_template: Option<Box<Slim<Self>>>,
    volume_claim_templates: Vec<PersistentVolumeClaim>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SlimPod {
    containers: Vec<SlimContainer>,
    init_containers: Vec<SlimContainer>,
    volumes: Option<Vec<PodVolume>>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SlimContainer {
    name: String,
    image: Option<String>,
    volume_mounts: Option<Vec<VolumeMount>>,
}

impl Slim<SlimSpec> {
    fn workload(self, kind: WorkloadKind, resource: &ResourceRef) -> Workload {
        let Self { metadata, spec } = self;
        let SlimMeta {
            name,
            namespace,
            uid,
            labels,
            annotations,
            owner_references,
        } = metadata;
        let meta = ObjectMeta {
            name,
            namespace,
            uid,
            labels,
            annotations,
            owner_references,
            ..ObjectMeta::default()
        };
        let job = spec.job_template;
        let pod = job.map_or(spec.template, |job| job.spec.template).spec;
        let whole = |slim: SlimContainer| Container {
            name: slim.name,
            image: slim.image,
            volume_mounts: slim.volume_mounts,
            ..Container::default()
        };
        let pod = PodSpec {
            containers: pod.containers.into_iter().map(whole).collect(),
            init_containers: Some(pod.init_containers.into_iter().map(whole).collect()),
            volumes: pod.volumes,
            ..PodSpec::default()
        };
        let key = ObjectKey::of_meta(&resource.api_version(), &resource.kind, &meta);
        Workload::of(kind, key, &meta, Some(&pod), &spec.volume_claim_templates)
    }
}

/// The databases `provider` runs, before their backups and members.
#[expect(
    clippy::disallowed_types,
    reason = "a provider reads its database from the object as stored"
)]
async fn databases(cluster: &dyn Cluster, provider: &DatabaseProvider) -> Read<DatabaseDisk> {
    let resource = provider.clusters.resource();
    read(cluster, &resource, None, |object: DynamicObject| {
        let key = ObjectKey::of_meta(&resource.api_version(), &resource.kind, &object.metadata);
        let database = (provider.database)(&key.namespace, &object, &Objects::default())
            .unwrap_or_else(|e| Database::unreadable(provider, &key.namespace, &object, &e));
        DatabaseDisk::of(key, database)
    })
    .await
}

/// A PersistentVolume, reduced to where its data is.
struct Volume {
    pinned: bool,
    node: Option<String>,
    longhorn: Option<longhorn::Volume>,
}

/// The PersistentVolumes, and Longhorn's volumes when it provides one of them.
#[expect(
    clippy::disallowed_types,
    reason = "`longhorn` reads its objects from the generic list"
)]
async fn volumes(cluster: &dyn Cluster) -> (BTreeMap<String, Volume>, Vec<Status>) {
    let resource = ResourceRef::of::<PersistentVolume>();
    let read_all = read(cluster, &resource, None, |volume: PersistentVolume| {
        let (pinned, node) = storage::placement(&volume);
        let handle = longhorn::handle(&volume).map(str::to_owned);
        let name = volume.metadata.name.unwrap_or_default();
        (name, handle, pinned, node)
    });
    let found = read_all.await;
    let mut errors = Vec::from_iter(found.error);
    let mut copies = BTreeMap::new();
    if found.items.iter().any(|(_, handle, ..)| handle.is_some()) {
        let (volumes, replicas) = (longhorn::VOLUMES.resource(), longhorn::REPLICAS.resource());
        let within = Some(longhorn::NAMESPACE);
        let (volumes, replicas) = join(
            read(cluster, &volumes, within, |o: DynamicObject| {
                longhorn::volume(&o)
            }),
            read(cluster, &replicas, within, |o: DynamicObject| {
                longhorn::replica(&o)
            }),
        )
        .await;
        // Without all the replicas, a volume would show fewer healthy copies than it has.
        if replicas.error.is_none() {
            let known =
                longhorn::with_replicas(volumes.items, replicas.items.into_iter().flatten());
            copies.extend(known.into_iter().map(|v| (v.name.clone(), v)));
        }
        errors.extend(volumes.error);
        errors.extend(replicas.error);
    }
    let by_name = (found.items.into_iter())
        .map(|(name, handle, pinned, node)| {
            let longhorn = handle.and_then(|handle| copies.get(&handle).cloned());
            let volume = Volume {
                pinned,
                node,
                longhorn,
            };
            (name, volume)
        })
        .collect();
    (by_name, errors)
}
