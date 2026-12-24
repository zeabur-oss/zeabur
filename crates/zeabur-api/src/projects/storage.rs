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
//! [k8s-sc]: https://kubernetes.io/docs/concepts/storage/storage-classes/
//! [local-path]: https://github.com/rancher/local-path-provisioner/blob/master/README.md
//! [longhorn]: https://longhorn.io/docs/1.9.0/concepts/
//! [longhorn-locality]: https://longhorn.io/docs/1.9.0/high-availability/data-locality/

use std::collections::BTreeMap;

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolume, PersistentVolumeClaim};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::{Cluster, ClusterExt, ResourceRef};
use zeabur_model::{Listed, ObjectReference};
use zeabur_modules::{Reading, longhorn};

use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// The annotation marking the cluster's default `StorageClass` [k8s-default-class].
///
/// [k8s-default-class]: https://kubernetes.io/docs/tasks/administer-cluster/change-default-storage-class/
const DEFAULT_CLASS: &str = "storageclass.kubernetes.io/is-default-class";

/// The node label a local volume's node affinity names its node by.
const HOSTNAME: &str = "kubernetes.io/hostname";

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
    fn of(class: &StorageClass) -> Self {
        match class.provisioner.as_str() {
            "rancher.io/local-path" | "openebs.io/local" | "kubernetes.io/no-provisioner" => {
                Self::Local
            }
            "driver.longhorn.io" if strict_local(class) => Self::Local,
            "driver.longhorn.io" => Self::Replicated,
            _ => Self::Other,
        }
    }
}

/// Whether a Longhorn class keeps one replica on the node that uses the volume.
fn strict_local(class: &StorageClass) -> bool {
    let parameter = |key| class.parameters.as_ref().and_then(|p| p.get(key));
    parameter("numberOfReplicas").is_some_and(|n| n == "1")
        && parameter("dataLocality").is_some_and(|l| l == "strict-local")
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
    /// The cluster's default (`storageclass.kubernetes.io/is-default-class`).
    pub default: bool,
    /// `allowVolumeExpansion`: its claims may grow.
    pub allow_expansion: bool,
    /// `reclaimPolicy`: what becomes of a volume when its claim is deleted (`Delete`, `Retain`).
    pub reclaim_policy: String,
    /// `volumeBindingMode`: `WaitForFirstConsumer` makes the volume where its first pod runs,
    /// `Immediate` when the claim is made.
    pub binding_mode: String,
}

/// Where one claim's data is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaimStorage {
    /// The PersistentVolumeClaim.
    pub origin: ObjectReference,
    /// Its name.
    pub claim: String,
    /// `spec.storageClassName`; absent when it names none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    /// The size it has (`status.capacity.storage`), once bound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity: Option<String>,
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
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectStorage>, ApiError> {
    if !zeabur_core::dns::is_dns_label(&project) {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("{project:?} is not a project's name."),
        )));
    }
    read(cluster.as_ref(), &project).await.map(Json)
}

async fn read(cluster: &dyn Cluster, project: &str) -> Result<ProjectStorage, ApiError> {
    let classes = match cluster.list::<StorageClass>(None).await {
        Ok(list) => {
            let mut classes: Vec<StorageClassView> = list.iter().map(view).collect();
            classes.sort_by(|a, b| b.default.cmp(&a.default).then_with(|| a.name.cmp(&b.name)));
            Listed::Items(classes)
        }
        Err(error) => Listed::Error(refused(error, list_of::<StorageClass>(None))?),
    };
    let mut errors = Vec::new();
    let claims = match cluster.list::<PersistentVolumeClaim>(Some(project)).await {
        Ok(list) => {
            let mut claims: Vec<ClaimStorage> = list.iter().map(|c| claim(project, c)).collect();
            claims.sort_by(|a, b| a.claim.cmp(&b.claim));
            errors.extend(place(cluster, &mut claims).await?);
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

/// Whether `class` is the cluster's default.
pub(crate) fn is_default(class: &StorageClass) -> bool {
    class
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get(DEFAULT_CLASS))
        .is_some_and(|v| v == "true")
}

fn view(class: &StorageClass) -> StorageClassView {
    let name = class.metadata.name.clone().unwrap_or_default();
    StorageClassView {
        origin: ObjectReference::complete("storage.k8s.io/v1", "StorageClass", None, &name),
        name,
        kind: StorageKind::of(class),
        provisioner: class.provisioner.clone(),
        default: is_default(class),
        allow_expansion: class.allow_volume_expansion == Some(true),
        reclaim_policy: class
            .reclaim_policy
            .clone()
            .unwrap_or_else(|| "Delete".to_owned()),
        binding_mode: class
            .volume_binding_mode
            .clone()
            .unwrap_or_else(|| "Immediate".to_owned()),
    }
}

fn claim(project: &str, claim: &PersistentVolumeClaim) -> ClaimStorage {
    let name = claim.metadata.name.clone().unwrap_or_default();
    let spec = claim.spec.as_ref();
    ClaimStorage {
        origin: ObjectReference::complete("v1", "PersistentVolumeClaim", Some(project), &name),
        claim: name,
        storage_class: spec.and_then(|s| s.storage_class_name.clone()),
        capacity: claim
            .status
            .as_ref()
            .and_then(|s| s.capacity.as_ref())
            .and_then(|c| c.get("storage"))
            .map(|q| q.0.clone()),
        volume: spec.and_then(|s| s.volume_name.clone()),
        pinned: None,
        node: None,
        longhorn: None,
    }
}

/// Whether a PersistentVolume is pinned by a required node affinity, and the node, when its only
/// term names one by hostname.
fn placement(volume: &PersistentVolume) -> (bool, Option<String>) {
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
        let kind = |provisioner| StorageKind::of(&class(provisioner, &json!({})));
        assert_eq!(kind("rancher.io/local-path"), StorageKind::Local);
        assert_eq!(kind("driver.longhorn.io"), StorageKind::Replicated);
        assert_eq!(kind("ebs.csi.aws.com"), StorageKind::Other);
    }

    #[test]
    fn a_longhorn_class_with_one_strict_local_replica_is_local() {
        let longhorn = |parameters| StorageKind::of(&class("driver.longhorn.io", &parameters));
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
