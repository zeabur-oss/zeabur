//! Longhorn: how many copies of each volume's data are healthy, from its `Volume` and `Replica`
//! objects in `longhorn-system` [lh-volume] [lh-replica].
//!
//! A PersistentVolume of the CSI driver `driver.longhorn.io` names its Longhorn volume in
//! `spec.csi.volumeHandle` [lh-csi]. Longhorn lists a volume's replicas by the label
//! `longhornvolume` [lh-labels], and counts a replica as healthy when `healthyAt` is set,
//! `failedAt` is not, it is active and it is not being deleted [lh-healthy]. It writes the
//! outcome to the volume's `status.robustness`: `degraded` with fewer healthy replicas than
//! `numberOfReplicas`, `faulted` with none [lh-healthy].
//!
//! Reading `longhorn-system` is a right a project member may not have. Without it, a volume shows
//! without these details and has no gap.
//!
//! [lh-volume]: https://github.com/longhorn/longhorn-manager/blob/v1.13.0/k8s/pkg/apis/longhorn/v1beta2/volume.go
//! [lh-replica]: https://github.com/longhorn/longhorn-manager/blob/v1.13.0/k8s/pkg/apis/longhorn/v1beta2/replica.go
//! [lh-csi]: https://github.com/longhorn/longhorn-manager/blob/v1.13.0/csi/controller_server.go
//! [lh-labels]: https://github.com/longhorn/longhorn-manager/blob/v1.13.0/datastore/longhorn.go
//! [lh-healthy]: https://github.com/longhorn/longhorn-manager/blob/v1.13.0/controller/volume_controller.go

use k8s_openapi::api::core::v1::PersistentVolume;
use serde::Serialize;
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::{
    Citation, Fix, Gap, GapRule, Message, ObjectReference, Severity, Status, WorkloadRef,
};

pub use self::crd::Robustness;
use crate::{Module, Read, try_parsed};

pub mod crd;

/// The module.
pub static MODULE: Module = Module {
    id: "longhorn",
    component: Some("longhorn"),
    capability: "replicated-storage",
    reads: &[VOLUMES, REPLICAS],
    http: &[],
};

/// The namespace Longhorn keeps its objects in.
pub const NAMESPACE: &str = "longhorn-system";

/// The CSI driver of Longhorn's PersistentVolumes.
pub const DRIVER: &str = "driver.longhorn.io";

/// `longhorn.io/v1beta2` `Volume`, in [`NAMESPACE`].
pub const VOLUMES: Read = Read {
    group: "longhorn.io",
    version: "v1beta2",
    resource: "volumes",
    kind: "Volume",
};

/// `longhorn.io/v1beta2` `Replica`, in [`NAMESPACE`].
pub const REPLICAS: Read = Read {
    group: "longhorn.io",
    version: "v1beta2",
    resource: "replicas",
    kind: "Replica",
};

/// The label Longhorn puts the volume's name in on each of its replicas.
const VOLUME_LABEL: &str = "longhornvolume";

/// Where Longhorn sets `status.robustness`.
const VOLUME_CONTROLLER: &str =
    "https://github.com/longhorn/longhorn-manager/blob/v1.13.0/controller/volume_controller.go";

/// A Longhorn volume and its copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = LonghornVolume)]
pub struct Volume {
    /// The `Volume`.
    pub origin: ObjectReference,
    /// Its name.
    pub name: String,
    /// `status.state`: `attached`, `detached` and others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// `status.robustness`.
    pub robustness: Robustness,
    /// `spec.numberOfReplicas`: the copies it asks for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i64>,
    /// The healthy copies, as Longhorn counts them.
    pub ready_replicas: i64,
    /// The nodes that hold a healthy copy, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<String>,
    /// The volume or a replica of it that does not read, so the fields above are not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Status>,
}

/// Each volume of `volumes`, with its healthy copies among `replicas`, by name.
///
/// A volume that does not read has an unknown robustness and the reason in `errors`; so does
/// one with a replica that does not read.
///
/// Edge: takes the generic lists ([`crate::Reading::Objects`]); each object reads alone, so one
/// that does not read is named.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic lists (`crate::Reading::Objects`)"
)]
pub fn volumes(volumes: &[DynamicObject], replicas: &[DynamicObject]) -> Vec<Volume> {
    with_replicas(
        volumes.iter().map(volume).collect(),
        replicas.iter().filter_map(replica),
    )
}

/// `volumes` by name, each with its healthy copies among `replicas`.
#[must_use]
pub fn with_replicas(
    mut volumes: Vec<Volume>,
    replicas: impl IntoIterator<Item = VolumeReplica>,
) -> Vec<Volume> {
    volumes.sort_by(|a, b| a.name.cmp(&b.name));
    for replica in replicas {
        let Some(owner) = volumes
            .binary_search_by(|v| v.name.cmp(&replica.volume))
            .ok()
            .and_then(|at| volumes.get_mut(at))
        else {
            continue;
        };
        match replica.healthy {
            Ok(true) => {
                owner.ready_replicas += 1;
                owner.nodes.extend(replica.node);
            }
            Ok(false) => {}
            Err(error) => {
                owner.robustness = Robustness::Unknown;
                owner.errors.push(error);
            }
        }
    }
    for volume in &mut volumes {
        volume.nodes.sort();
        volume.nodes.dedup();
    }
    volumes
}

/// One copy of a Longhorn volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeReplica {
    /// The volume it is a copy of.
    volume: String,
    /// The node that holds it.
    node: Option<String>,
    /// Whether Longhorn counts it as healthy, or why it does not read.
    healthy: Result<bool, Status>,
}

/// The copy `object`, a Longhorn `Replica`, is; `None` when it names no volume.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list and reads it as its kind"
)]
pub fn replica(object: &DynamicObject) -> Option<VolumeReplica> {
    let volume = object.metadata.labels.as_ref()?.get(VOLUME_LABEL)?.clone();
    let (node, healthy) = match try_parsed::<crd::Replica>(object) {
        Ok(replica) => (
            crate::filled(replica.spec.node_id.as_ref()),
            Ok(healthy(&replica)),
        ),
        Err(error) => (None, Err(error.status())),
    };
    Some(VolumeReplica {
        volume,
        node,
        healthy,
    })
}

/// The Longhorn `Volume` `object`, before its copies are counted.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list and reads it as its kind"
)]
pub fn volume(object: &DynamicObject) -> Volume {
    let name = object.metadata.name.clone().unwrap_or_default();
    let origin = ObjectReference::complete(
        &VOLUMES.resource().api_version(),
        VOLUMES.kind,
        Some(NAMESPACE),
        &name,
    );
    let mut volume = Volume {
        origin,
        name,
        state: None,
        robustness: Robustness::Unknown,
        replicas: None,
        ready_replicas: 0,
        nodes: Vec::new(),
        errors: Vec::new(),
    };
    match try_parsed::<crd::Volume>(object) {
        Ok(parsed) => {
            let status = parsed.status.unwrap_or_default();
            volume.state = crate::filled(status.state.as_ref());
            volume.robustness = status.robustness.unwrap_or_default();
            volume.replicas = parsed.spec.number_of_replicas;
        }
        Err(error) => volume.errors.push(error.status()),
    }
    volume
}

fn healthy(replica: &crd::Replica) -> bool {
    let set = |value: Option<&String>| value.is_some_and(|v| !v.is_empty());
    set(replica.spec.healthy_at.as_ref())
        && !set(replica.spec.failed_at.as_ref())
        && replica.spec.active == Some(true)
        && replica.metadata.deletion_timestamp.is_none()
}

/// The Longhorn volume handle of `volume`, a PersistentVolume; `None` when another driver
/// provides it.
#[must_use]
pub fn handle(volume: &PersistentVolume) -> Option<&str> {
    let csi = volume.spec.as_ref()?.csi.as_ref()?;
    (csi.driver == DRIVER).then_some(csi.volume_handle.as_str())
}

/// Whether Longhorn provides `volume`, a PersistentVolume.
#[must_use]
pub fn is_longhorn(volume: &PersistentVolume) -> bool {
    handle(volume).is_some()
}

/// The Longhorn volume of `volume`, a PersistentVolume, among `volumes`; `None` when another
/// driver provides it. The slice must be sorted by name, as returned by [`volumes`].
#[must_use]
pub fn of_persistent_volume<'a>(
    volume: &PersistentVolume,
    volumes: &'a [Volume],
) -> Option<&'a Volume> {
    let handle = handle(volume)?;
    volumes
        .binary_search_by(|v| v.name.as_str().cmp(handle))
        .ok()
        .and_then(|i| volumes.get(i))
}

/// A claim of the project, its Longhorn volume and the workloads that mount it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimVolume {
    /// The PersistentVolumeClaim's name.
    pub claim: String,
    /// Its Longhorn volume.
    pub volume: Volume,
    /// The workloads that mount it.
    pub owners: Vec<WorkloadRef>,
}

/// The workloads that mount the claim `name`, as the project's attribution says.
#[must_use]
pub fn claim_owners(project: &zeabur_model::Project, name: &str) -> Vec<WorkloadRef> {
    project
        .resources
        .iter()
        .find(|r| r.kind == zeabur_model::ResourceKind::PersistentVolumeClaim && r.name == name)
        .map_or_default(|r| r.attribution.owners.clone())
}

/// The rules `degraded-volume` and `faulted-volume`, once for each workload that mounts the claim.
///
/// A `degraded` volume is advice: the data is still there, on fewer nodes than asked for. A
/// `faulted` volume is a warning: it cannot be attached. The fix opens the workload's storage,
/// which shows the healthy copies.
#[must_use]
pub fn gaps(namespace: &str, claims: &[ClaimVolume]) -> Vec<Gap> {
    let mut gaps = Vec::new();
    for claim in claims {
        let (rule, severity, key) = match claim.volume.robustness {
            Robustness::Degraded => (
                GapRule::DegradedVolume,
                Severity::Advice,
                "gap.degradedVolume.degraded",
            ),
            Robustness::Faulted => (
                GapRule::FaultedVolume,
                Severity::Warning,
                "gap.degradedVolume.faulted",
            ),
            Robustness::Healthy | Robustness::Unknown => continue,
        };
        let gap = |owner: Option<&WorkloadRef>| Gap {
            rule,
            severity,
            subject: ObjectReference::object("PersistentVolumeClaim", &claim.claim),
            service: owner.map(|o| zeabur_model::id::service(namespace, o.kind, &o.name)),
            message: Message::new(key)
                .with("claim", &claim.claim)
                .with("ready", claim.volume.ready_replicas.to_string())
                .with(
                    "replicas",
                    claim.volume.replicas.unwrap_or_default().to_string(),
                ),
            fix: Fix::SeeVolumeHealth {
                claim: claim.claim.clone(),
                workload: owner.cloned(),
            },
            citations: vec![Citation {
                title: "Longhorn: volume controller".to_owned(),
                url: VOLUME_CONTROLLER.to_owned(),
            }],
        };
        if claim.owners.is_empty() {
            gaps.push(gap(None));
        }
        gaps.extend(claim.owners.iter().map(|owner| gap(Some(owner))));
    }
    gaps
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn object(value: serde_json::Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn replica(name: &str, volume: &str, spec: &serde_json::Value) -> DynamicObject {
        object(json!({
            "apiVersion": "longhorn.io/v1beta2", "kind": "Replica",
            "metadata": {"name": name, "namespace": NAMESPACE,
                "labels": {VOLUME_LABEL: volume}},
            "spec": spec,
        }))
    }

    fn degraded() -> DynamicObject {
        object(json!({
            "apiVersion": "longhorn.io/v1beta2", "kind": "Volume",
            "metadata": {"name": "pvc-1", "namespace": NAMESPACE},
            "spec": {"numberOfReplicas": 3},
            "status": {"state": "attached", "robustness": "degraded"},
        }))
    }

    #[test]
    fn only_active_replicas_healthy_since_their_last_rebuild_count() {
        let healthy = json!({"healthyAt": "2026-12-01T00:00:00Z", "active": true,
            "nodeID": "vps-1"});
        let failed = json!({"healthyAt": "2026-12-01T00:00:00Z", "failedAt": "2026-12-02T00:00:00Z",
            "active": true, "nodeID": "vps-2"});
        let rebuilding = json!({"healthyAt": "", "active": true});
        let volumes = volumes(
            &[degraded()],
            &[
                replica("r-1", "pvc-1", &healthy),
                replica("r-2", "pvc-1", &failed),
                replica("r-3", "pvc-1", &rebuilding),
                replica("r-4", "pvc-other", &healthy),
            ],
        );
        assert_eq!(volumes[0].ready_replicas, 1);
        assert_eq!(volumes[0].nodes, ["vps-1"]);
        assert_eq!(volumes[0].replicas, Some(3));
        assert_eq!(volumes[0].robustness, Robustness::Degraded);
        assert_eq!(volumes[0].state.as_deref(), Some("attached"));
        assert_eq!(volumes[0].errors, []);
    }

    #[test]
    fn a_replica_that_does_not_read_makes_its_volume_unknown() {
        let volumes = volumes(
            &[degraded()],
            &[replica("r-1", "pvc-1", &json!({"active": "yes"}))],
        );
        assert_eq!(volumes[0].robustness, Robustness::Unknown);
        assert_ne!(volumes[0].errors, []);
        let claim = ClaimVolume {
            claim: "data".to_owned(),
            volume: volumes[0].clone(),
            owners: Vec::new(),
        };
        assert_eq!(gaps("shop", &[claim]), []);
    }

    #[test]
    fn volume_handles_match_exact_names_in_sorted_volumes() {
        let objects = ["pvc-30", "pvc-1", "pvc-20"].map(|name| {
            let mut object = degraded();
            object.metadata.name = Some(name.to_owned());
            object
        });
        let found = volumes(&objects, &[]);
        for handle in ["pvc-1", "pvc-20", "pvc-30", "pvc-2"] {
            let pv = serde_json::from_value(
                json!({"spec":{"csi":{"driver":DRIVER,"volumeHandle":handle}}}),
            )
            .unwrap();
            assert_eq!(
                of_persistent_volume(&pv, &found).map(|v| v.name.as_str()),
                (handle != "pvc-2").then_some(handle)
            );
        }
    }

    #[test]
    fn a_volume_of_another_driver_has_no_longhorn_volume() {
        let found = volumes(&[degraded()], &[]);
        let pv = |driver: &str| -> PersistentVolume {
            serde_json::from_value(json!({"metadata": {"name": "pvc-1"},
                "spec": {"csi": {"driver": driver, "volumeHandle": "pvc-1"}}}))
            .unwrap()
        };
        assert_eq!(
            of_persistent_volume(&pv(DRIVER), &found).map(|v| v.name.as_str()),
            Some("pvc-1")
        );
        assert_eq!(of_persistent_volume(&pv("ebs.csi.aws.com"), &found), None);
    }
}
