//! What storage a project can use and what its volumes are on: the cluster's `StorageClasses`
//! and, for each PersistentVolumeClaim, its class and the PersistentVolume behind it.
//!
//! Both are cluster-scoped and read as the person. A refusal leaves the classes empty, or the
//! claims without their volume's node, and names what was refused in `unreadable`.
//!
//! How a class behaves comes from its provisioner [k8s-sc]: k3s's local-path provisioner keeps a
//! volume in a directory of one node and pins it there with the PersistentVolume's node affinity
//! [local-path]; Longhorn keeps replicas on several nodes and runs a volume's engine on the node
//! of the pod that uses it [longhorn], unless its class asks for one replica with
//! `dataLocality: strict-local`, which keeps the one replica on the engine's node
//! [longhorn-locality].
//!
//! Where a volume is kept does not say whether its size is a limit. The local-path provisioner
//! ignores the size a claim asks for: "No support for the volume capacity limit currently"
//! [local-path-cons], so its volumes share the free space of their node. Of the provisioners
//! Zeabur knows, it is the only one documented so. The provisioner of a claim is in the claim's own
//! annotation [k8s-provisioner], else its class names it.
//!
//! [local-path-cons]: https://github.com/rancher/local-path-provisioner#cons
//! [k8s-provisioner]: https://kubernetes.io/docs/reference/labels-annotations-taints/#volume-kubernetes-io-storage-provisioner
//! [k8s-sc]: https://kubernetes.io/docs/concepts/storage/storage-classes/
//! [local-path]: https://github.com/rancher/local-path-provisioner/blob/master/README.md
//! [longhorn]: https://longhorn.io/docs/1.9.0/concepts/
//! [longhorn-locality]: https://longhorn.io/docs/1.9.0/high-availability/data-locality/

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolume, PersistentVolumeClaim, Pod};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt, ResourceRef};
use zeabur_model::node_match::HOSTNAME;
use zeabur_model::{Listed, ObjectReference};
use zeabur_modules::{Reading, longhorn};

use crate::cluster::components::local_path_drivers;
use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// The annotation marking the cluster's default `StorageClass` [k8s-default-class].
///
/// [k8s-default-class]: https://kubernetes.io/docs/tasks/administer-cluster/change-default-storage-class/
const DEFAULT_CLASS: &str = "storageclass.kubernetes.io/is-default-class";

/// The annotation naming the plugin that provisions a claim's volume [k8s-provisioner].
///
/// [k8s-provisioner]: https://kubernetes.io/docs/reference/labels-annotations-taints/#volume-kubernetes-io-storage-provisioner
const PROVISIONER: &str = "volume.kubernetes.io/storage-provisioner";

/// k3s's local-path provisioner.
const LOCAL_PATH: &str = "rancher.io/local-path";

/// What kind of disk a `StorageClass` gives, from its provisioner and its parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum StorageKind {
    /// A directory or disk of one node (`rancher.io/local-path`, `openebs.io/local`,
    /// `kubernetes.io/no-provisioner`), or a Longhorn class with one replica and
    /// `dataLocality: strict-local`: a volume stays on the node it was made on.
    Local,
    /// Longhorn (`driver.longhorn.io`): copies on several nodes; a volume follows its pod.
    Replicated,
    /// Any other provisioner: what it does is up to its driver.
    Other,
}

impl StorageKind {
    fn of(class: &StorageClass, local: &BTreeSet<&str>) -> Self {
        match class.provisioner.as_str() {
            p if is_local_path(p, local) => Self::Local,
            "openebs.io/local" | "kubernetes.io/no-provisioner" => Self::Local,
            longhorn::DRIVER if strict_local(class) => Self::Local,
            longhorn::DRIVER => Self::Replicated,
            _ => Self::Other,
        }
    }
}

fn parameter<'a>(class: &'a StorageClass, key: &str) -> Option<&'a str> {
    class.parameters.as_ref()?.get(key).map(String::as_str)
}

/// Whether a Longhorn class keeps one replica on the node that uses the volume.
fn strict_local(class: &StorageClass) -> bool {
    copies(class) == Some(1) && parameter(class, "dataLocality") == Some("strict-local")
}

/// How many copies a Longhorn class asks for (`numberOfReplicas`) [longhorn-parameters]; `None`
/// when it leaves that to Longhorn's own setting, or another driver provides it.
///
/// [longhorn-parameters]: https://github.com/longhorn/longhorn-manager/blob/v1.13.0/csi/util.go
fn copies(class: &StorageClass) -> Option<u32> {
    (class.provisioner == longhorn::DRIVER)
        .then(|| parameter(class, "numberOfReplicas")?.parse().ok())
        .flatten()
}

/// Whether `provisioner` is known to ignore the size a claim asks for.
fn is_local_path(provisioner: &str, local: &BTreeSet<&str>) -> bool {
    provisioner == LOCAL_PATH || local.contains(provisioner)
}

/// A `StorageClass`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageClassView {
    /// The `StorageClass`.
    pub origin: ObjectReference,
    /// Its name.
    pub name: String,
    /// `provisioner`.
    pub provisioner: String,
    /// What kind of disk it gives.
    pub kind: StorageKind,
    /// How many nodes keep a copy of a volume's data, when the class says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copies: Option<u32>,
    /// The provisioner is known to ignore the size a claim asks for: its volumes have no limit of
    /// their own and share the free space of their node. `false` says only that this is not known.
    pub ignores_size: bool,
    /// The cluster's default (`storageclass.kubernetes.io/is-default-class`).
    pub default: bool,
    /// `allowVolumeExpansion`: its claims may grow.
    pub allow_expansion: bool,
    /// `reclaimPolicy`: what becomes of a volume when its claim is deleted (`Delete`, `Retain`).
    pub reclaim_policy: String,
}

/// Where one claim's data is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaimStorage {
    /// The PersistentVolumeClaim.
    pub origin: ObjectReference,
    /// Its name.
    pub claim: String,
    /// Another object owns it (`metadata.ownerReferences`), such as a database that its operator
    /// runs. It is that object's to delete.
    pub owned: bool,
    /// A Pod that has not finished mounts it, also a Pod that no service runs; absent when none is
    /// known to and not every Pod could be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mounted: Option<bool>,
    /// Since when no Pod uses it, from its `Unused` condition; the real time can be earlier.
    /// Absent while a Pod mounts it, and in a cluster that does not set the condition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unused_since: Option<Timestamp>,
    /// `spec.storageClassName`; absent when it names none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    /// The size it has (`status.capacity.storage`), once bound. No limit where `ignoresSize`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity: Option<String>,
    /// The size it asks for (`spec.resources.requests.storage`): larger than `capacity` while the
    /// disk grows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested: Option<String>,
    /// Its provisioner is known to ignore the size it asks for; absent when its provisioner is
    /// not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignores_size: Option<bool>,
    /// Its PersistentVolume (`spec.volumeName`), once bound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    /// Whether the PersistentVolume may be used only on some nodes (a required node affinity);
    /// absent when it could not be read or there is none yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// The one node the PersistentVolume's node affinity names, by `kubernetes.io/hostname`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Its Longhorn volume and the healthy copies of it; absent when another driver provides the
    /// PersistentVolume or the person may not read `longhorn-system`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longhorn: Option<longhorn::Volume>,
}

impl ClaimStorage {
    /// Says whether a Pod mounts it. One that does overrules the `Unused` condition, which stays
    /// as it was in a cluster that no longer updates it [k8s-unused].
    ///
    /// [k8s-unused]: https://github.com/kubernetes/enhancements/tree/master/keps/sig-storage/5541-pvc-last-used-time-status-field
    pub(crate) fn set_mounted(&mut self, mounted: Option<bool>) {
        self.mounted = mounted;
        if mounted == Some(true) {
            self.unused_since = None;
        }
    }
}

/// A project's storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectStorage {
    /// `projects/{project}/storage`.
    pub id: String,
    /// The cluster's `StorageClasses`, the default first.
    pub classes: Listed<StorageClassView>,
    /// The project's PersistentVolumeClaims, by name.
    pub claims: Listed<ClaimStorage>,
    /// The size a new disk starts at, a Kubernetes quantity.
    pub new_disk_size: String,
    /// What could not be read besides the lists: a PersistentVolume of a claim.
    pub errors: Vec<Status>,
}

/// The `StorageClasses` a new volume of the project can use, and what each of its claims is
/// on: the class, and the node its PersistentVolume is pinned to. Read as you: listing
/// `StorageClasses` and getting PersistentVolumes are cluster-wide rights, and a refusal stands in
/// its place instead of failing the answer.
#[utoipa::path(get, path = "/api/v1/projects/{project}/storage", tag = "projects",
    operation_id = "getProjectStorage",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectStorage),
              Problems<400>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectStorage>, ApiError> {
    if !zeabur_core::dns::is_dns_label(&project) {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("{project:?} is not a project's name."),
        )));
    }
    read(&state, cluster.as_ref(), &project).await.map(Json)
}

async fn read(
    state: &AppState,
    cluster: &dyn Cluster,
    project: &str,
) -> Result<ProjectStorage, ApiError> {
    let (known, refused_classes) = match cluster.list::<StorageClass>(None).await {
        Ok(list) => (list, None),
        Err(error) => (
            Vec::new(),
            Some(refused(error, list_of::<StorageClass>(None))?),
        ),
    };
    let local = local_path_drivers(state, &known).await;
    let classes =
        refused_classes.map_or_else(|| Listed::Items(views(&known, &local)), Listed::Error);
    let mut errors = Vec::new();
    let claims = match cluster.list::<PersistentVolumeClaim>(Some(project)).await {
        Ok(list) => {
            let mut claims: Vec<ClaimStorage> = list
                .iter()
                .map(|c| claim(project, c, &known, &local))
                .collect();
            claims.sort_by(|a, b| a.claim.cmp(&b.claim));
            errors.extend(place(cluster, &mut claims).await?);
            errors.extend(mounts(cluster, project, &mut claims).await?);
            Listed::Items(claims)
        }
        Err(error) => Listed::Error(refused(
            error,
            list_of::<PersistentVolumeClaim>(Some(project)),
        )?),
    };
    Ok(ProjectStorage {
        id: format!("projects/{project}/storage"),
        classes,
        claims,
        new_disk_size: zeabur_model::starting::DISK.to_owned(),
        errors,
    })
}

/// Fills in whether a Pod mounts each of `claims`; the refusal when the person may not list Pods.
async fn mounts(
    cluster: &dyn Cluster,
    project: &str,
    claims: &mut [ClaimStorage],
) -> Result<Option<Status>, ApiError> {
    let pods = match cluster.list::<Pod>(Some(project)).await {
        Ok(pods) => pods,
        Err(error) => return refused(error, list_of::<Pod>(Some(project))).map(Some),
    };
    let mounted = mounted(&pods);
    for claim in claims {
        claim.set_mounted(Some(mounted.contains(claim.claim.as_str())));
    }
    Ok(None)
}

/// The names of the claims that a Pod among `pods` that has not finished mounts.
pub(crate) fn mounted(pods: &[Pod]) -> BTreeSet<&str> {
    (pods.iter())
        .filter(|pod| !finished(pod))
        .flat_map(claims_of)
        .collect()
}

/// Whether every container of `pod` has ended for good, which releases its volumes.
fn finished(pod: &Pod) -> bool {
    pod.status
        .as_ref()
        .and_then(|status| status.phase.as_deref())
        .is_some_and(|phase| matches!(phase, "Succeeded" | "Failed"))
}

/// The claims `pod` mounts by name.
fn claims_of(pod: &Pod) -> impl Iterator<Item = &str> {
    pod.spec
        .iter()
        .flat_map(|spec| spec.volumes.iter().flatten())
        .filter_map(|volume| Some(volume.persistent_volume_claim.as_ref()?.claim_name.as_str()))
}

/// Fills in where the data of each of `claims` is, from its PersistentVolume; the refusal when
/// the person may not read one.
async fn place(
    cluster: &dyn Cluster,
    claims: &mut [ClaimStorage],
) -> Result<Option<Status>, ApiError> {
    let mut refusal = None;
    let mut volumes = Vec::new();
    for claim in claims.iter_mut() {
        let Some(name) = claim.volume.as_deref() else {
            continue;
        };
        match persistent_volume(cluster, name).await {
            Ok(Some(volume)) => {
                let (pinned, node) = placement(&volume);
                claim.pinned = Some(pinned);
                claim.node = node;
                volumes.push(volume);
            }
            Ok(None) => {}
            Err(error) => {
                refusal = Some(refused(
                    error,
                    ResourceRef::of::<PersistentVolume>().got(None, name),
                )?);
                break;
            }
        }
    }
    let longhorn = longhorn_volumes(cluster, &volumes).await?;
    for claim in claims {
        claim.longhorn = claim
            .volume
            .as_ref()
            .and_then(|name| longhorn.get(name))
            .cloned();
    }
    Ok(refusal)
}

/// The PersistentVolume `name`, read as the person.
pub(crate) async fn persistent_volume(
    cluster: &dyn Cluster,
    name: &str,
) -> Result<Option<PersistentVolume>, zeabur_kube::ClusterError> {
    let found = cluster
        .find_object(&ResourceRef::of::<PersistentVolume>(), None, name)
        .await?;
    Ok(found.map(|volume| volume.try_parse::<PersistentVolume>().unwrap_or_default()))
}

/// The Longhorn volume of each of `persistent_volumes`, by PersistentVolume name. Longhorn is
/// read only when one of them is Longhorn's. It is empty when Longhorn is not installed or the
/// person may not read `longhorn-system`: the volumes then show without these details, and this
/// is no error.
pub(crate) async fn longhorn_volumes(
    cluster: &dyn Cluster,
    persistent_volumes: &[PersistentVolume],
) -> Result<BTreeMap<String, longhorn::Volume>, ApiError> {
    if !persistent_volumes.iter().any(longhorn::is_longhorn) {
        return Ok(BTreeMap::new());
    }
    let read = |what| crate::cluster::modules::read_in(cluster, what, Some(longhorn::NAMESPACE));
    let (volumes, replicas) =
        futures_util::future::try_join(read(&longhorn::VOLUMES), read(&longhorn::REPLICAS))
            .await
            .map_err(|e| ApiError::from(e.into_problem("volumes.longhorn.io")))?;
    let (Reading::Objects(volumes), Reading::Objects(replicas)) = (volumes, replicas) else {
        return Ok(BTreeMap::new());
    };
    let volumes = longhorn::volumes(&volumes, &replicas);
    Ok(persistent_volumes
        .iter()
        .filter_map(|pv| {
            let name = pv.metadata.name.clone()?;
            longhorn::of_persistent_volume(pv, &volumes).map(|v| (name, v.clone()))
        })
        .collect())
}

fn refused(error: zeabur_kube::ClusterError, request: Denied) -> Result<Status, ApiError> {
    let what = request.resource.clone();
    error
        .into_unreadable(request)
        .map(zeabur_kube::Unreadable::into_status)
        .map_err(|e| ApiError::from(e.into_problem(&what)))
}

/// Storage classes, the default first, then by name.
pub(crate) fn views(raw: &[StorageClass], local: &BTreeSet<&str>) -> Vec<StorageClassView> {
    let mut classes: Vec<_> = raw.iter().map(|class| view(class, local)).collect();
    classes.sort_by(|a, b| b.default.cmp(&a.default).then_with(|| a.name.cmp(&b.name)));
    classes
}

/// Whether `class` is the cluster's default.
pub(crate) fn is_default(class: &StorageClass) -> bool {
    class
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get(DEFAULT_CLASS))
        .is_some_and(|v| v == "true")
}

fn view(class: &StorageClass, local: &BTreeSet<&str>) -> StorageClassView {
    let name = class.metadata.name.clone().unwrap_or_default();
    StorageClassView {
        origin: ObjectReference::complete("storage.k8s.io/v1", "StorageClass", None, &name),
        name,
        kind: StorageKind::of(class, local),
        copies: copies(class),
        ignores_size: is_local_path(&class.provisioner, local),
        provisioner: class.provisioner.clone(),
        default: is_default(class),
        allow_expansion: class.allow_volume_expansion == Some(true),
        reclaim_policy: class
            .reclaim_policy
            .clone()
            .unwrap_or_else(|| "Delete".to_owned()),
    }
}

pub(crate) fn provisioner<'a>(
    claim: &'a PersistentVolumeClaim,
    classes: &'a [StorageClass],
) -> Option<&'a str> {
    if let Some(driver) = claim
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get(PROVISIONER))
    {
        return Some(driver);
    }
    let name = claim.spec.as_ref()?.storage_class_name.as_deref()?;
    classes
        .iter()
        .find(|c| c.metadata.name.as_deref() == Some(name))
        .map(|c| c.provisioner.as_str())
}

/// `claim`, before its PersistentVolume and its Pods are read, with the `classes` that could be.
pub(crate) fn claim(
    project: &str,
    claim: &PersistentVolumeClaim,
    classes: &[StorageClass],
    local: &BTreeSet<&str>,
) -> ClaimStorage {
    let name = claim.metadata.name.clone().unwrap_or_default();
    let spec = claim.spec.as_ref();
    let storage_class = spec.and_then(|s| s.storage_class_name.clone());
    let ignores_size = provisioner(claim, classes).map(|driver| is_local_path(driver, local));
    ClaimStorage {
        origin: ObjectReference {
            uid: claim.metadata.uid.clone(),
            ..ObjectReference::complete("v1", "PersistentVolumeClaim", Some(project), &name)
        },
        claim: name,
        mounted: None,
        unused_since: unused_since(claim),
        owned: !zeabur_graph::OwnerGraph::references(&claim.metadata).is_empty(),
        storage_class,
        capacity: claim
            .status
            .as_ref()
            .and_then(|s| s.capacity.as_ref())
            .and_then(|c| c.get("storage"))
            .map(|q| q.0.clone()),
        requested: spec
            .and_then(|s| s.resources.as_ref())
            .and_then(|r| r.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .map(|q| q.0.clone()),
        ignores_size,
        volume: spec.and_then(|s| s.volume_name.clone()),
        pinned: None,
        node: None,
        longhorn: None,
    }
}

/// When the `Unused` condition of `claim` became `True`: no Pod that has not finished names it.
/// Kubernetes sets the condition by default from v1.37 [k8s-unused].
///
/// [k8s-unused]: https://github.com/kubernetes/enhancements/tree/master/keps/sig-storage/5541-pvc-last-used-time-status-field
fn unused_since(claim: &PersistentVolumeClaim) -> Option<Timestamp> {
    let conditions = claim.status.as_ref()?.conditions.as_ref()?;
    conditions
        .iter()
        .find(|condition| condition.type_ == "Unused" && condition.status == "True")?
        .last_transition_time
        .as_ref()
        .map(|time| time.0)
}

/// Whether a PersistentVolume is pinned by a required node affinity, and the node, when its only
/// term names one by hostname.
pub(crate) fn placement(volume: &PersistentVolume) -> (bool, Option<String>) {
    let terms = volume
        .spec
        .as_ref()
        .and_then(|s| s.node_affinity.as_ref())
        .and_then(|a| a.required.as_ref())
        .map_or(&[][..], |r| r.node_selector_terms.as_slice());
    let node = match terms {
        [term] => term
            .match_expressions
            .iter()
            .flatten()
            .find(|e| e.key == HOSTNAME && e.operator == "In")
            .and_then(|e| match e.values.as_deref() {
                Some([one]) => Some(one.clone()),
                _ => None,
            }),
        _ => None,
    };
    (!terms.is_empty(), node)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn class(provisioner: &str, parameters: &serde_json::Value) -> StorageClass {
        let class = json!({"provisioner": provisioner, "parameters": parameters});
        serde_json::from_value(class).unwrap()
    }

    #[test]
    fn a_class_kind_follows_its_provisioner() {
        let kind = |provisioner| StorageKind::of(&class(provisioner, &json!({})), &BTreeSet::new());
        assert_eq!(kind("rancher.io/local-path"), StorageKind::Local);
        assert_eq!(kind("driver.longhorn.io"), StorageKind::Replicated);
        assert_eq!(kind("ebs.csi.aws.com"), StorageKind::Other);
    }

    #[test]
    fn a_longhorn_class_with_one_strict_local_replica_is_local() {
        let longhorn = |parameters| {
            StorageKind::of(&class("driver.longhorn.io", &parameters), &BTreeSet::new())
        };
        assert_eq!(
            longhorn(json!({"numberOfReplicas": "1", "dataLocality": "strict-local"})),
            StorageKind::Local
        );
        assert_eq!(
            longhorn(json!({"numberOfReplicas": "1", "dataLocality": "best-effort"})),
            StorageKind::Replicated
        );
        assert_eq!(
            longhorn(json!({"numberOfReplicas": "3", "dataLocality": "strict-local"})),
            StorageKind::Replicated
        );
    }

    #[test]
    fn a_disk_of_one_node_can_have_a_size_that_holds() {
        let longhorn = view(
            &class(
                "driver.longhorn.io",
                &json!({"numberOfReplicas": "1", "dataLocality": "strict-local"}),
            ),
            &BTreeSet::new(),
        );
        assert_eq!(longhorn.kind, StorageKind::Local);
        assert_eq!((longhorn.copies, longhorn.ignores_size), (Some(1), false));
        let local_path = view(
            &class("rancher.io/local-path", &json!({})),
            &BTreeSet::new(),
        );
        assert_eq!(local_path.kind, StorageKind::Local);
        assert_eq!((local_path.copies, local_path.ignores_size), (None, true));
    }

    fn volume(value: serde_json::Value) -> PersistentVolume {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_local_volume_names_its_node_and_a_zonal_one_only_says_it_is_pinned() {
        let local = volume(
            json!({"spec": {"nodeAffinity": {"required": {"nodeSelectorTerms": [
            {"matchExpressions": [{"key": HOSTNAME, "operator": "In", "values": ["vps-3"]}]}]}}}}),
        );
        assert_eq!(placement(&local), (true, Some("vps-3".to_owned())));
        let zonal = volume(
            json!({"spec": {"nodeAffinity": {"required": {"nodeSelectorTerms": [
            {"matchExpressions": [{"key": "topology.kubernetes.io/zone", "operator": "In",
                "values": ["a"]}]}]}}}}),
        );
        assert_eq!(placement(&zonal), (true, None));
        assert_eq!(
            placement(&volume(json!({"spec": {"csi": {}}}))),
            (false, None)
        );
    }
}
