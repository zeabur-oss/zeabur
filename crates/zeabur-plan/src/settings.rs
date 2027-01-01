//! The planner for rollbacks, storage, probes, start commands, compute and YAML edits.
//!
//! Every change here edits an object that exists (or creates a new PersistentVolumeClaim), so it
//! is written as a JSON Patch guarded by `test` operations, like the environment edits (see the
//! `plan` module): server-side apply could not remove or replace fields other managers own.
//!
//! - **Rollback** replaces the pod template with the release's, as `kubectl rollout undo`
//!   [kubectl-undo]; ConfigMap and Secret contents are not part of a template and stay.
//! - **A claim grows** by its `spec.resources.requests.storage`, when its `StorageClass` allows
//!   expansion; claims never shrink [k8s-expand].
//! - **A new volume** is a new claim, `ReadWriteOnce` and named `<workload>-<volume>` unless the
//!   person chooses otherwise, created before the workload's template mounts it; a claim that
//!   exists is refused rather than shared. A StatefulSet's `volumeClaimTemplates` cannot change
//!   after creation [k8s-sts-limitations], so a StatefulSet gets no new volume here.
//! - **A volume is removed** by unmounting it, and dropping it from the pod template once no
//!   container mounts it; the claim and its data stay until deleted on their own.
//! - **A claim is swapped** for another, such as one restored from a backup, in each pod template
//!   volume that names it. A Deployment's strategy becomes `Recreate`, so the old pod lets go of a
//!   `ReadWriteOnce` claim before the new one mounts its replacement [k8s-recreate]; a rolling
//!   update could leave the new pod waiting for a node the old one holds.
//! - **Probes** follow the container's declared ports [k8s-probes].
//! - **A start command** is the container's `command` and `args` together ([`StartCommand`]); the
//!   image's own command runs when neither is set [k8s-command].
//! - **Scaling** sets `spec.replicas` of a Deployment or StatefulSet.
//! - **A YAML edit** becomes the patch between the object as read and as edited ([`crate::edit`]);
//!   a ConfigMap's or Secret's keys become key changes, so a Secret value shown masked is never
//!   written. What kube-apiserver does not let change (a Secret's `type`, the keys of an
//!   `immutable` one [k8s-secret-immutable]) is planned as edited and refused by its dry run.
//!
//! [kubectl-undo]: https://kubernetes.io/docs/reference/kubectl/generated/kubectl_rollout/kubectl_rollout_undo/
//! [k8s-expand]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#expanding-persistent-volumes-claims
//! [k8s-sts-limitations]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#limitations
//! [k8s-probes]: https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/
//! [k8s-command]: https://kubernetes.io/docs/tasks/inject-data-application/define-command-argument-container/#notes
//! [k8s-secret-immutable]: https://kubernetes.io/docs/concepts/configuration/secret/#secret-immutable
//! [k8s-recreate]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#recreate-deployment

use std::collections::BTreeMap;

use base64::Engine as _;
use json_patch::PatchOperation;
use k8s_openapi::api::core::v1::{
    Container, PersistentVolumeClaim, PersistentVolumeClaimSpec, PersistentVolumeClaimVolumeSource,
    PodSpec, Probe, ResourceRequirements, Volume, VolumeMount, VolumeResourceRequirements,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde_json::{Map, Value, json};
use zeabur_graph::manifest::read_options;
use zeabur_graph::{ObjectKey, OwnerGraph, Workload};
use zeabur_model::adapters::group::PART_OF_LABEL;
use zeabur_model::adapters::label;
use zeabur_model::kernel::names::REPLICAS;
use zeabur_model::kernel::quantity;
use zeabur_model::{Message, RelationKind, StartCommand, WorkloadKind, WorkloadRef};

use crate::change::{DataKind, ProbeKind, Target, Warning};
use crate::checks::{
    AccessMode, COMPUTE, ProbeRequest, ResourceRef, VolumeRequest, probe_config,
    reconcile_identity, resource_allowed, validate_mount_path, validate_resources,
    validate_storage,
};
use crate::edit::{edit_operations, rebased};
use crate::json::{add, list_at, pointer, read_at, remove, replace, test, value_of};
use crate::plan::{
    ErrorKind, PlanError, Planner, Words, Working, error, to_json, workload_json, workload_target,
};
use crate::project::set_key;
use crate::rules::Refusal;

/// A container of a workload: its name, position and spec.
pub(crate) struct Found {
    pub(crate) name: String,
    pub(crate) position: usize,
    pub(crate) spec: Container,
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "called as `map_err(|r| bad(r, …))`"
)]
fn bad(refusal: Refusal, detail: &str) -> PlanError {
    error(ErrorKind::BadRequest, &refusal.0, detail)
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl<'a> Planner<'a> {
    // ── Shared lookups ───────────────────────────────────────────────────────────────────────

    /// The workload, refused when a tool manages it. A change the API server will not take, such
    /// as a Job's pod template, is refused by the dry run.
    pub(crate) fn editable_workload(
        &self,
        reference: &WorkloadRef,
    ) -> Result<Workload<'a>, PlanError> {
        let found = self.workload(reference)?;
        Self::refuse_managed(found.meta(), reference.kind.as_str(), &reference.name)?;
        Ok(found)
    }

    /// The workload's pod spec with the plan's changes so far.
    pub(crate) fn pod_spec(&self, found: Workload<'_>) -> Result<PodSpec, PlanError> {
        let target = workload_target(found);
        let spec = match self.objects.iter().find(|w| w.target == target) {
            Some(working) => read_at::<PodSpec>(
                &working.current,
                &format!("{}/spec", pointer(found.kind().pod_template_path())),
            )?,
            None => found.pod_spec().cloned(),
        };
        Ok(spec.unwrap_or_default())
    }

    pub(crate) fn container(
        &self,
        found: Workload<'_>,
        reference: &WorkloadRef,
        container: Option<&str>,
    ) -> Result<Found, PlanError> {
        let containers = self.pod_spec(found)?.containers;
        let position = match container {
            Some(name) => containers.iter().position(|c| c.name == name),
            None if containers.len() == 1 => Some(0),
            None => {
                return Err(error(
                    ErrorKind::BadRequest,
                    "container_required",
                    "The workload has several containers; name one.",
                ));
            }
        };
        let Some((position, spec)) =
            position.and_then(|p| containers.get(p).cloned().map(|c| (p, c)))
        else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_container",
                format!(
                    "{} has no container {}.",
                    reference.name,
                    container.unwrap_or_default()
                ),
            ));
        };
        Ok(Found {
            name: spec.name.clone(),
            position,
            spec,
        })
    }

    /// The working copy of the workload and its container's JSON pointer.
    pub(crate) fn container_slot(
        &mut self,
        found: Workload<'_>,
        container: &Found,
    ) -> Result<(usize, String), PlanError> {
        let object = workload_json(found)?;
        let index = self.working(workload_target(found), object);
        let template = pointer(found.kind().pod_template_path());
        self.impact.insert(found.reference());
        Ok((
            index,
            format!("{template}/spec/containers/{}", container.position),
        ))
    }

    /// Whether `reference` reads a ConfigMap or Secret, into its environment or as files.
    fn reads_configuration(&self, reference: &WorkloadRef) -> bool {
        self.evidence.relations().iter().any(|r| {
            &r.workload == reference
                && r.object.group.is_empty()
                && matches!(r.object.kind.as_str(), "ConfigMap" | "Secret")
                && match r.kind {
                    RelationKind::EnvReference | RelationKind::EnvImport | RelationKind::Volume => {
                        true
                    }
                    RelationKind::ClaimTemplate
                    | RelationKind::ImagePullSecret
                    | RelationKind::Selector
                    | RelationKind::Route
                    | RelationKind::ScaleTarget
                    | RelationKind::Owner
                    | RelationKind::ThroughOwner
                    | RelationKind::Declared => false,
                }
        })
    }

    // ── Rollback ─────────────────────────────────────────────────────────────────────────────

    pub(crate) fn rollback(
        &mut self,
        reference: &WorkloadRef,
        revision: i64,
    ) -> Result<(), PlanError> {
        let found = self.workload(reference)?;
        if !matches!(
            found.kind(),
            WorkloadKind::Deployment | WorkloadKind::StatefulSet | WorkloadKind::DaemonSet
        ) {
            return Err(error(
                ErrorKind::Invalid,
                "not_rollbackable",
                format!(
                    "{} {} keeps no releases to return to.",
                    reference.kind.as_str(),
                    reference.name
                ),
            ));
        }
        Self::refuse_managed(found.meta(), reference.kind.as_str(), &reference.name)?;
        let release = self
            .input
            .reads
            .releases
            .get(reference)
            .and_then(|list| list.iter().find(|r| r.revision == revision))
            .ok_or_else(|| {
                error(
                    ErrorKind::NotFound,
                    "unknown_revision",
                    format!("{} has no release {revision}.", reference.name),
                )
            })?;
        if release.current {
            return Err(error(
                ErrorKind::Unchanged,
                "already_current",
                format!("{} already runs release {revision}.", reference.name),
            ));
        }
        let template = release.template.clone();
        let object = workload_json(found)?;
        let index = self.working(workload_target(found), object);
        self.patch(index, vec![replace("/spec/template", template)])?;
        self.impact.insert(reference.clone());
        if self.reads_configuration(reference) {
            self.warnings.push(Warning::ConfigNotRolledBack {
                workload: reference.clone(),
            });
        }
        Ok(())
    }

    // ── Storage ──────────────────────────────────────────────────────────────────────────────

    pub(crate) fn expand_volume(&mut self, name: &str, size: &str) -> Result<(), PlanError> {
        let Some(claim) = self.input.snapshot.persistent_volume_claim(name).cloned() else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_claim",
                format!("There is no PersistentVolumeClaim named {name}."),
            ));
        };
        Self::refuse_managed(&claim.metadata, "PersistentVolumeClaim", name)?;
        let wanted = quantity::bytes(size).ok_or_else(|| {
            error(
                ErrorKind::BadRequest,
                "invalid_quantity",
                format!("{size:?} is not a size such as 20Gi."),
            )
        })?;
        let requested = claim
            .spec
            .as_ref()
            .and_then(|s| s.resources.as_ref())
            .and_then(|r| r.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .map(|q| q.0.clone());
        if requested
            .as_deref()
            .and_then(quantity::bytes)
            .is_some_and(|now| wanted <= now)
        {
            return Err(error(
                ErrorKind::Invalid,
                "size_not_larger",
                format!(
                    "{name} has {} now; a claim can only grow.",
                    requested.unwrap_or_default()
                ),
            ));
        }
        let class_name = claim
            .spec
            .as_ref()
            .and_then(|s| s.storage_class_name.clone());
        match self.input.cluster.storage_classes {
            Some(classes) => {
                let class = class_name.as_ref().map_or_else(
                    || classes.iter().find(|c| c.default),
                    |wanted| classes.iter().find(|c| &c.name == wanted),
                );
                match class {
                    Some(class) if !class.allow_expansion => {
                        return Err(error(
                            ErrorKind::Invalid,
                            "expansion_not_allowed",
                            format!(
                                "StorageClass {} does not allow its claims to grow \
                                 (allowVolumeExpansion).",
                                class.name
                            ),
                        ));
                    }
                    Some(_) => {}
                    None => self.warnings.push(Warning::StorageClassUnknown {
                        claim: name.to_owned(),
                    }),
                }
            }
            None => self.warnings.push(Warning::StorageClassUnknown {
                claim: name.to_owned(),
            }),
        }
        let index = self.working(Target::of::<PersistentVolumeClaim>(name), to_json(&claim)?);
        let operation = if requested.is_some() {
            replace("/spec/resources/requests/storage", json!(size))
        } else {
            add("/spec/resources", json!({"requests": {"storage": size}}))
        };
        self.patch(index, vec![operation])?;
        self.claim_impact(name, &claim);
        Ok(())
    }

    fn claim_impact(&mut self, name: &str, claim: &PersistentVolumeClaim) {
        let mounting = self
            .project
            .services
            .iter()
            .filter(|s| {
                s.containers.iter().any(|c| {
                    c.mounts.iter().any(|m| {
                        m.claim_name.as_deref() == Some(name)
                            || m.object.as_ref().is_some_and(|o| {
                                o.kind == "PersistentVolumeClaim" && o.name == name
                            })
                    })
                })
            })
            .map(|s| WorkloadRef {
                kind: s.workload.kind,
                name: s.workload.name.clone(),
            });
        let graph = OwnerGraph::new(self.input.snapshot);
        let key = ObjectKey::of(claim);
        let owners = graph.owners(&key);
        self.impact.extend(mounting);
        let owning: Vec<_> = self
            .workloads()
            .iter()
            .copied()
            .filter(|w| owners.contains(&&w.key()))
            .map(Workload::reference)
            .collect();
        self.impact.extend(owning);
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn label_volume(
        &mut self,
        name: &str,
        labels: &BTreeMap<String, String>,
        annotations: &BTreeMap<String, String>,
    ) -> Result<(), PlanError> {
        let Some(claim) = self.input.snapshot.persistent_volume_claim(name).cloned() else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_claim",
                format!("There is no PersistentVolumeClaim named {name}."),
            ));
        };
        Self::refuse_managed(&claim.metadata, "PersistentVolumeClaim", name)?;
        let index = self.working(Target::of::<PersistentVolumeClaim>(name), to_json(&claim)?);
        let mut changed = false;
        for (map, entries) in [("labels", labels), ("annotations", annotations)] {
            for (key, value) in entries {
                let current = self.current(index);
                let path = pointer(&["metadata", map, key]);
                let before = current.pointer(&path).cloned();
                if before.as_ref().and_then(Value::as_str) == Some(value.as_str()) {
                    continue;
                }
                let operations = before.map_or_else(
                    || set_key(current, map, key, value),
                    |before| vec![test(&path, before), replace(&path, json!(value))],
                );
                self.patch(index, operations)?;
                changed = true;
            }
        }
        if changed {
            Ok(())
        } else {
            Err(error(
                ErrorKind::Unchanged,
                "unchanged",
                format!("{name} has these labels and annotations already."),
            ))
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn group(
        &mut self,
        reference: &WorkloadRef,
        group: Option<&str>,
    ) -> Result<(), PlanError> {
        if let Some(group) = group
            && !label_value(group)
        {
            return Err(error(
                ErrorKind::Invalid,
                "group_invalid",
                format!(
                    "{group:?} cannot name a group: use at most 63 letters, digits, '-', '_' or \
                     '.', starting and ending with a letter or digit."
                ),
            ));
        }
        let found = self.editable_workload(reference)?;
        let index = self.working(workload_target(found), workload_json(found)?);
        let key = self.conventions.group_label.clone();
        let current = self.current(index);
        let path = pointer(&["metadata", "labels", &key]);
        let before = current.pointer(&path).cloned();
        // The label holds only what differs from `part-of`: the group `part-of` names needs no
        // label, and no group needs an empty one when `part-of` names a group.
        let part_of = label(found.meta().labels.as_ref(), PART_OF_LABEL);
        let target = match (group, part_of) {
            (Some(group), Some(part_of)) if group == part_of => None,
            (Some(group), _) => Some(group),
            (None, Some(_)) => Some(""),
            (None, None) => None,
        };
        let operations = match (before, target) {
            (Some(before), Some(target)) if before.as_str() == Some(target) => vec![],
            (Some(before), Some(target)) => {
                vec![test(&path, before), replace(&path, json!(target))]
            }
            (None, Some(target)) => set_key(current, "labels", &key, target),
            (Some(before), None) => vec![test(&path, before), remove(&path)],
            (None, None) => vec![],
        };
        if operations.is_empty() {
            let place = if group.is_some() {
                "in this group already"
            } else {
                "in no group"
            };
            return Err(error(
                ErrorKind::Unchanged,
                "unchanged",
                format!("{} {} is {place}.", reference.kind.as_str(), reference.name),
            ));
        }
        self.patch(index, operations)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn add_volume(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        volume: &VolumeRequest,
    ) -> Result<(), PlanError> {
        let found = self.editable_workload(reference)?;
        if found.kind() == WorkloadKind::StatefulSet {
            return Err(error(
                ErrorKind::Invalid,
                "stateful_set_volumes_fixed",
                "A StatefulSet's volumeClaimTemplates cannot change after it is created. Save \
                 the data first, then delete the StatefulSet and create it again with the volume \
                 in its manifest.",
            ));
        }
        let target = self.container(found, reference, container)?;
        // As this plan has left the template so far, so two new volumes cannot collide.
        let (index, container_pointer) = self.container_slot(found, &target)?;
        let working = self.current(index);
        let mounts: Vec<VolumeMount> =
            list_at(working, &format!("{container_pointer}/volumeMounts"))?;
        let paths: Vec<&str> = mounts.iter().map(|m| m.mount_path.as_str()).collect();
        validate_storage(volume, &paths).map_err(|r| bad(r, "The volume is not valid."))?;
        let volume_in_use =
            list_at::<Volume>(working, &format!("{}/volumes", spec_of(&container_pointer)))?
                .iter()
                .any(|v| v.name == volume.name);
        if volume_in_use {
            return Err(error(
                ErrorKind::Conflict,
                "volume_name_in_use",
                format!(
                    "{} already has a volume named {}.",
                    reference.name, volume.name
                ),
            ));
        }
        let claim_name = self.add_claim(reference, volume)?;
        let spec_pointer = spec_of(&container_pointer);
        let current = self.current(index);
        let volume_entry = Volume {
            name: volume.name.clone(),
            persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                claim_name,
                ..PersistentVolumeClaimVolumeSource::default()
            }),
            ..Volume::default()
        };
        let mount_entry = VolumeMount {
            name: volume.name.clone(),
            mount_path: volume.mount_path.clone(),
            ..VolumeMount::default()
        };
        let mut operations = vec![test(
            &format!("{container_pointer}/name"),
            json!(target.name),
        )];
        operations.push(
            if current
                .pointer(&format!("{spec_pointer}/volumes"))
                .is_some()
            {
                add(
                    &format!("{spec_pointer}/volumes/-"),
                    to_json(&volume_entry)?,
                )
            } else {
                add(
                    &format!("{spec_pointer}/volumes"),
                    to_json(&[volume_entry])?,
                )
            },
        );
        operations.push(
            if current
                .pointer(&format!("{container_pointer}/volumeMounts"))
                .is_some()
            {
                add(
                    &format!("{container_pointer}/volumeMounts/-"),
                    to_json(&mount_entry)?,
                )
            } else {
                add(
                    &format!("{container_pointer}/volumeMounts"),
                    to_json(&[mount_entry])?,
                )
            },
        );
        self.patch(index, operations)?;
        let replicas = read_at::<i64>(self.current(index), "/spec/replicas")?.unwrap_or(1);
        if found.kind() == WorkloadKind::DaemonSet || replicas > 1 {
            let workload = reference.clone();
            match volume.access_mode.unwrap_or_default() {
                AccessMode::ReadWriteOnce => {
                    self.warnings
                        .push(Warning::ReadWriteOnceShared { workload });
                }
                AccessMode::ReadWriteOncePod => {
                    self.warnings
                        .push(Warning::ReadWriteOncePodShared { workload });
                }
                AccessMode::ReadWriteMany | AccessMode::ReadOnlyMany => {}
            }
        }
        Ok(())
    }

    fn add_claim(
        &mut self,
        reference: &WorkloadRef,
        volume: &VolumeRequest,
    ) -> Result<String, PlanError> {
        let claim_name = volume
            .claim_name
            .clone()
            .unwrap_or_else(|| format!("{}-{}", reference.name, volume.name));
        let claim_target = Target::of::<PersistentVolumeClaim>(&claim_name);
        if let (Some(class), Some(classes)) =
            (&volume.storage_class, self.input.cluster.storage_classes)
            && !classes.iter().any(|c| &c.name == class)
        {
            return Err(error(
                ErrorKind::BadRequest,
                "unknown_storage_class",
                format!("There is no StorageClass named {class}."),
            ));
        }
        let access_mode = volume.access_mode.unwrap_or_default();
        let claim = PersistentVolumeClaim {
            metadata: ObjectMeta {
                name: Some(claim_name.clone()),
                namespace: Some(self.input.snapshot.namespace.clone()),
                ..ObjectMeta::default()
            },
            spec: Some(PersistentVolumeClaimSpec {
                access_modes: Some(vec![access_mode.to_string()]),
                resources: Some(VolumeResourceRequirements {
                    requests: Some(BTreeMap::from([(
                        "storage".to_owned(),
                        Quantity(volume.size.clone()),
                    )])),
                    limits: None,
                }),
                storage_class_name: volume.storage_class.clone(),
                ..PersistentVolumeClaimSpec::default()
            }),
            ..PersistentVolumeClaim::default()
        };
        let body = to_json(&claim)?;
        self.objects.push(Working {
            target: claim_target,
            original: None,
            current: body,
            operations: Vec::new(),
            deleted: false,
        });
        Ok(claim_name)
    }

    pub(crate) fn edit_mount(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        mount_path: &str,
        new_mount_path: Option<&str>,
        read_only: Option<bool>,
    ) -> Result<(), PlanError> {
        if new_mount_path.is_none() && read_only.is_none() {
            return Err(error(
                ErrorKind::Unchanged,
                "no_changes",
                "Nothing to change on the mount.",
            ));
        }
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, container)?;
        let (index, container_pointer) = self.container_slot(found, &target)?;
        let mounts: Vec<VolumeMount> = list_at(
            self.current(index),
            &format!("{container_pointer}/volumeMounts"),
        )?;
        let Some(at) = mounts.iter().position(|m| m.mount_path == mount_path) else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_mount",
                format!("Container {} mounts nothing at {mount_path}.", target.name),
            ));
        };
        if let Some(path) = new_mount_path {
            let others: Vec<&str> = mounts
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != at)
                .map(|(_, m)| m.mount_path.as_str())
                .collect();
            validate_mount_path(path, &others)
                .map_err(|r| bad(r, "The mount path is not valid."))?;
        }
        let entry = format!("{container_pointer}/volumeMounts/{at}");
        let mut operations = vec![test(&format!("{entry}/mountPath"), json!(mount_path))];
        if let Some(path) = new_mount_path {
            operations.push(replace(&format!("{entry}/mountPath"), json!(path)));
        }
        if let Some(read_only) = read_only {
            operations.push(add(&format!("{entry}/readOnly"), json!(read_only)));
        }
        self.patch(index, operations)
    }

    /// Mounts claim `to` wherever the workload's pod template mounts claim `from`; a Deployment
    /// is set to `Recreate`.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn swap_claim(
        &mut self,
        reference: &WorkloadRef,
        from: &str,
        to: &str,
    ) -> Result<(), PlanError> {
        if from == to {
            return Err(error(
                ErrorKind::Unchanged,
                "no_changes",
                "The workload already mounts that claim.",
            ));
        }
        if self.input.snapshot.persistent_volume_claim(to).is_none() {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_claim",
                format!("There is no PersistentVolumeClaim named {to}."),
            ));
        }
        let found = self.editable_workload(reference)?;
        let object = workload_json(found)?;
        let index = self.working(workload_target(found), object);
        self.impact.insert(found.reference());
        let tokens: Vec<&str> = found
            .kind()
            .pod_template_path()
            .iter()
            .copied()
            .chain(["spec", "volumes"])
            .collect();
        let volumes_pointer = pointer(&tokens);
        let current = self.current(index);
        let volumes = read_at::<Vec<Volume>>(current, &volumes_pointer)?.unwrap_or_default();
        let mounting: Vec<usize> = volumes
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                v.persistent_volume_claim
                    .as_ref()
                    .is_some_and(|c| c.claim_name == from)
            })
            .map(|(i, _)| i)
            .collect();
        if mounting.is_empty() {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_claim",
                format!(
                    "{} {} does not mount {from} from its pod template.",
                    reference.kind.as_str(),
                    reference.name
                ),
            ));
        }
        let mut operations = Vec::new();
        for at in mounting {
            let entry = format!("{volumes_pointer}/{at}/persistentVolumeClaim/claimName");
            operations.push(test(&entry, json!(from)));
            operations.push(replace(&entry, json!(to)));
        }
        if found.kind() == WorkloadKind::Deployment
            && read_at::<String>(current, "/spec/strategy/type")?.as_deref() != Some("Recreate")
        {
            if let Some(strategy) = current.pointer("/spec/strategy") {
                operations.push(test("/spec/strategy", strategy.clone()));
            }
            operations.push(add("/spec/strategy", json!({"type": "Recreate"})));
        }
        self.patch(index, operations)
    }

    /// Unmounts a volume, and drops it from the pod template when no container mounts it any
    /// more; the claim it names is left alone.
    pub(crate) fn remove_volume(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        mount_path: &str,
    ) -> Result<(), PlanError> {
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, container)?;
        let (index, container_pointer) = self.container_slot(found, &target)?;
        let working = self.current(index);
        let mounts: Vec<VolumeMount> =
            list_at(working, &format!("{container_pointer}/volumeMounts"))?;
        let Some(at) = mounts.iter().position(|m| m.mount_path == mount_path) else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_mount",
                format!("Container {} mounts nothing at {mount_path}.", target.name),
            ));
        };
        let name = mounts.get(at).map_or_default(|m| m.name.clone());
        let spec_pointer = spec_of(&container_pointer);
        let volumes: Vec<Volume> = list_at(working, &format!("{spec_pointer}/volumes"))?;
        let Some(volume_at) = volumes.iter().position(|v| v.name == name) else {
            return Err(error(
                ErrorKind::Invalid,
                "stateful_set_volumes_fixed",
                "A StatefulSet's volumeClaimTemplates cannot change after it is created. Save \
                 the data first, then delete the StatefulSet and create it again without the \
                 volume in its manifest.",
            ));
        };
        let entry = format!("{container_pointer}/volumeMounts/{at}");
        let mut operations = vec![
            test(&format!("{entry}/mountPath"), json!(mount_path)),
            remove(&entry),
        ];
        let mut mounted_elsewhere = false;
        for list in ["containers", "initContainers"] {
            let containers = list_at::<Container>(working, &format!("{spec_pointer}/{list}"))?;
            mounted_elsewhere |= containers.iter().enumerate().any(|(position, c)| {
                let this = list == "containers" && position == target.position;
                c.volume_mounts
                    .iter()
                    .flatten()
                    .enumerate()
                    .any(|(i, m)| m.name == name && !(this && i == at))
            });
        }
        if !mounted_elsewhere {
            let volume = format!("{spec_pointer}/volumes/{volume_at}");
            operations.push(test(&format!("{volume}/name"), json!(name)));
            operations.push(remove(&volume));
        }
        self.patch(index, operations)
    }

    // ── Probes and compute ───────────────────────────────────────────────────────────────────

    pub(crate) fn probe(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        kind: ProbeKind,
        set: Option<&ProbeRequest>,
    ) -> Result<(), PlanError> {
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, container)?;
        let ports: Vec<i32> = target
            .spec
            .ports
            .iter()
            .flatten()
            .map(|p| p.container_port)
            .collect();
        let (index, slot) = self.container_slot(found, &target)?;
        let current: Option<Probe> =
            read_at(self.current(index), &format!("{slot}/{}", kind.field()))?;
        if set.is_none() && current.is_none() {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_probe",
                format!("Container {} has no {}.", target.name, kind.field()),
            ));
        }
        let probe = set
            .map(|request| probe_config(request, current.unwrap_or_default(), &ports))
            .transpose()
            .map_err(|r| bad(r, "The probe is not valid."))?;
        self.set_in_container(
            index,
            &slot,
            &target.name,
            &[(kind.field(), probe.as_ref().map(value_of))],
        )
    }

    /// Sets what the container runs. Without `set`, or when it names nothing to run, that is its
    /// image's own command.
    pub(crate) fn start_command(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        set: Option<&StartCommand>,
    ) -> Result<(), PlanError> {
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, container)?;
        let (index, slot) = self.container_slot(found, &target)?;
        let (command, args) = set
            .filter(|command| !command.is_empty())
            .map_or((None, None), StartCommand::fields);
        self.set_in_container(
            index,
            &slot,
            &target.name,
            &[
                ("command", command.map(|words| json!(words))),
                ("args", args.map(|words| json!(words))),
            ],
        )
    }

    /// Writes what `fields` change in the container at `slot`; one without a value is removed.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn set_in_container(
        &mut self,
        index: usize,
        slot: &str,
        name: &str,
        fields: &[(&str, Option<Value>)],
    ) -> Result<(), PlanError> {
        let current = self.current(index);
        let mut edited = current.clone();
        if let Some(container) = edited.pointer_mut(slot).and_then(Value::as_object_mut) {
            for (field, value) in fields {
                match value {
                    Some(value) => container.insert((*field).to_owned(), value.clone()),
                    None => container.remove(*field),
                };
            }
        }
        let changes = edit_operations(current, &edited);
        if changes.is_empty() {
            return Err(error(
                ErrorKind::Unchanged,
                "no_changes",
                format!("Container {name} already has these values."),
            ));
        }
        let named = test(&format!("{slot}/name"), json!(name));
        self.patch(
            index,
            std::iter::once(named)
                .chain(changes.into_iter().flatten())
                .collect(),
        )
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn scale(
        &mut self,
        reference: &WorkloadRef,
        replicas: i32,
    ) -> Result<(), PlanError> {
        let found = self.workload(reference)?;
        if !matches!(
            found.kind(),
            WorkloadKind::Deployment | WorkloadKind::StatefulSet
        ) {
            return Err(error(
                ErrorKind::Invalid,
                "not_scalable",
                format!(
                    "A {} runs as many pods as it needs; it has no replica count.",
                    reference.kind.as_str()
                ),
            ));
        }
        if replicas < 0 {
            return Err(error(
                ErrorKind::BadRequest,
                "invalid_replicas",
                "Replicas cannot be negative.",
            ));
        }
        Self::refuse_managed(found.meta(), reference.kind.as_str(), &reference.name)?;
        let before = zeabur_graph::replicas(found).map_or(0, |r| r.desired);
        let object = workload_json(found)?;
        let index = self.working(workload_target(found), object);
        self.impact.insert(reference.clone());
        let current = self.current(index);
        let mut operations = vec![if current.pointer("/spec/replicas").is_some() {
            replace("/spec/replicas", json!(replicas))
        } else {
            add("/spec/replicas", json!(replicas))
        }];
        // A stop notes how many replicas to start again with.
        let noted = pointer(&["metadata", "annotations", REPLICAS]);
        if replicas > 0 {
            operations.extend(current.pointer(&noted).map(|_| remove(&noted)));
        } else if before > 0 {
            let before = before.to_string();
            if current.pointer("/metadata/annotations").is_some() {
                operations.push(add(&noted, json!(before)));
            } else {
                operations.extend(set_key(current, "annotations", REPLICAS, &before));
            }
        }
        self.patch(index, operations)
    }

    pub(crate) fn resources(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        requests: &BTreeMap<String, Option<String>>,
        limits: &BTreeMap<String, Option<String>>,
    ) -> Result<(), PlanError> {
        if let Some(name) = requests
            .keys()
            .chain(limits.keys())
            .find(|name| !COMPUTE.contains(&name.as_str()))
        {
            return Err(error(
                ErrorKind::BadRequest,
                "unknown_resource",
                format!("{name} is not cpu, memory or ephemeral-storage; edit it as YAML."),
            ));
        }
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, container)?;
        let (index, slot) = self.container_slot(found, &target)?;
        let mut desired: ResourceRequirements =
            read_at(self.current(index), &format!("{slot}/resources"))?.unwrap_or_default();
        for (section, given) in [
            (&mut desired.requests, requests),
            (&mut desired.limits, limits),
        ] {
            let mut amounts = section.take().unwrap_or_default();
            for (name, amount) in given {
                match amount {
                    Some(amount) => amounts.insert(name.clone(), Quantity(amount.clone())),
                    None => amounts.remove(name),
                };
            }
            *section = (!amounts.is_empty()).then_some(amounts);
        }
        let any = desired != ResourceRequirements::default();
        let desired = value_of(&desired);
        validate_resources(&desired).map_err(|r| bad(r, "The resources are not valid."))?;
        self.set_in_container(
            index,
            &slot,
            &target.name,
            &[("resources", any.then_some(desired))],
        )
    }

    // ── YAML edits ───────────────────────────────────────────────────────────────────────────

    fn edit_target(
        &mut self,
        resource: &ResourceRef,
        name: &str,
    ) -> Result<(Target, usize, Option<DataKind>), PlanError> {
        let allowed = resource_allowed(resource);
        if let Some(reason) = allowed.reason {
            return Err(error(
                ErrorKind::Invalid,
                &reason,
                format!("{} cannot be edited here ({reason}).", resource.resource),
            ));
        }
        let keys = match (resource.group.as_str(), resource.resource.as_str()) {
            ("", "configmaps") => Some(DataKind::ConfigMap),
            ("", "secrets") => Some(DataKind::Secret),
            _ => None,
        };
        let fetched = self
            .input
            .reads
            .objects
            .iter()
            .find(|f| &f.resource == resource && f.name == name)
            .map(|f| f.object.clone());
        // A ConfigMap or Secret the person may list but not read comes from the list (a
        // Secret's metadata and type, without its values).
        let fetched = match (fetched, keys) {
            (Some(object), _) => Some(object),
            (None, Some(DataKind::ConfigMap)) => self
                .input
                .snapshot
                .config_map(name)
                .map(to_json)
                .transpose()?,
            (None, Some(DataKind::Secret)) => {
                self.input.snapshot.secret(name).map(to_json).transpose()?
            }
            (None, None) => None,
        };
        let Some(mut object) = fetched else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_object",
                format!("There is no {} named {name}.", resource.resource),
            ));
        };
        let kind = read_at::<String>(&object, "/kind")?.unwrap_or_default();
        let meta = crate::json::meta_of(&object)?;
        Self::refuse_managed(&meta, &kind, name)?;
        if keys == Some(DataKind::Secret) {
            self.with_secret_values(name, &mut object)?;
        }
        let target = resource.target(&kind, name);
        let index = self.working(target.clone(), object);
        if keys == Some(DataKind::Secret)
            && self
                .objects
                .get(index)
                .is_some_and(|w| !w.operations.is_empty())
        {
            return Err(error(
                ErrorKind::BadRequest,
                "secret_changed_twice",
                format!("Secret {name} has two YAML edits. Plan them apart."),
            ));
        }
        Ok((target, index, keys))
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn edit(
        &mut self,
        resource: &ResourceRef,
        name: &str,
        yaml: &str,
        base: Option<&str>,
        spec_only: bool,
    ) -> Result<Target, PlanError> {
        let edited = object_of(yaml)?;
        let base = base.map(object_of).transpose()?;
        // kube-apiserver folds `stringData` into `data` and never stores it, so it has no
        // counterpart in the object as read to compare with, nor an owner to check.
        if edited.get("stringData").is_some() {
            return Err(error(
                ErrorKind::Invalid,
                "string_data",
                "stringData is not stored; put the value under data, in base64.",
            ));
        }
        let (target, index, keys) = self.edit_target(resource, name)?;
        let kind = &target.kind;
        let namespace = self.input.snapshot.namespace.clone();
        let current = self.current(index);
        let edited = if spec_only {
            edited_spec(current, &edited)?
        } else {
            edited
        };
        reconcile_identity(resource, kind, &namespace, name, &edited)
            .map_err(|r| bad(r, "The YAML names another object."))?;
        let edited = match base {
            Some(base) => rebased(&base, &edited, current).map_err(|field| PlanError {
                field: Some(field.clone()),
                words: Some(Box::new(Words {
                    summary: Message::new("problem.summary.edit.changedSince")
                        .with("field", field.clone()),
                    fix: Message::new("problem.edit.fix.changedSince"),
                })),
                ..error(
                    ErrorKind::Conflict,
                    "changed_since",
                    format!(
                        "{field} of {kind} {name} was changed by someone else after this edit began. Open the object again to edit it as it is now."
                    ),
                )
            })?,
            None => edited,
        };
        let mut wanted = edited;
        // The namespace is the project's, said or not.
        if let Some(metadata) = wanted.get_mut("metadata").and_then(Value::as_object_mut) {
            metadata.insert("namespace".to_owned(), json!(namespace));
        }
        let mut operations = edit_operations(self.current(index), &wanted);
        if keys == Some(DataKind::Secret) {
            as_string_data(&mut operations);
        }
        if operations.is_empty() {
            return Err(error(
                ErrorKind::Unchanged,
                "no_changes",
                "The edited copy is the same as the object.",
            ));
        }
        let changes_keys = operations.iter().flatten().any(|operation| {
            let field = operation.path().tokens().next();
            field.is_some_and(|field| {
                ["data", "stringData", "binaryData"].contains(&&*field.decoded())
            })
        });
        for operation in operations {
            self.patch(index, operation)?;
        }
        if let Some(data_kind) = keys
            && changes_keys
        {
            self.readers(data_kind, name);
        }
        if let Some(workload) = WorkloadKind::parse(kind) {
            self.impact.insert(WorkloadRef {
                kind: workload,
                name: name.to_owned(),
            });
        }
        Ok(target)
    }
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a partial YAML edit merges into the current object of any kind"
)]
fn edited_spec(object: &Value, edited: &Value) -> Result<Value, PlanError> {
    if let (Some(stored), Some(patch)) = (object.get("spec"), edited.get("spec"))
        && let Some(path) = replaced_shape(stored, patch, "spec")
    {
        return Err(error(
            ErrorKind::Invalid,
            "unreadable_field",
            format!(
                "{path} is set to another kind of value than the edit gives, so Zeabur can't tell what it holds. Fix it with kubectl first."
            ),
        ));
    }
    let mut whole = object.clone();
    if let (Some(map), Some(spec)) = (whole.as_object_mut(), edited.get("spec")) {
        json_patch::merge(map.entry("spec").or_insert(Value::Null), spec);
    }
    Ok(whole)
}

/// The object that a person wrote as YAML.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn object_of(yaml: &str) -> Result<Value, PlanError> {
    serde_saphyr::from_str_with_options(yaml, read_options()).map_err(|e| {
        error(
            ErrorKind::BadRequest,
            "invalid_yaml",
            format!("Unable to read the YAML: {e}"),
        )
    })
}

/// A Secret edit's `data` values as one `add` of `/stringData`, in the first operation that sets
/// one: the write carries the values the person typed as text, and kube-apiserver folds them into
/// `data` [k8s-secret]. A value that is not UTF-8 text stays in `data`.
///
/// [k8s-secret]: https://kubernetes.io/docs/reference/kubernetes-api/config-and-storage-resources/secret-v1/
fn as_string_data(operations: &mut [Vec<PatchOperation>]) {
    let mut string_data = Map::new();
    let mut first = None;
    for (at, operation) in operations.iter_mut().enumerate() {
        let moved = string_data.len();
        *operation = std::mem::take(operation)
            .into_iter()
            .filter_map(|patch| without_text_values(patch, &mut string_data))
            .collect();
        if string_data.len() > moved {
            first.get_or_insert(at);
        }
    }
    if let Some(operation) = first.and_then(|at| operations.get_mut(at)) {
        operation.push(add("/stringData", Value::Object(string_data)));
    }
}

/// `patch` without the `data` values it sets that are UTF-8 text, which go to `string_data`;
/// `None` when it sets no other value.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn without_text_values(
    patch: PatchOperation,
    string_data: &mut Map<String, Value>,
) -> Option<PatchOperation> {
    use json_patch::{AddOperation, ReplaceOperation};
    let (PatchOperation::Add(AddOperation { path: at, value })
    | PatchOperation::Replace(ReplaceOperation { path: at, value })) = patch.clone()
    else {
        return Some(patch);
    };
    let tokens: Vec<_> = at.tokens().collect();
    let key = match tokens.as_slice() {
        [map] if map.encoded() == "data" => None,
        [map, key] if map.encoded() == "data" => Some(key.decoded().into_owned()),
        _ => return Some(patch),
    };
    let mut values = match (&key, value) {
        (Some(key), value) => Map::from_iter([(key.clone(), value)]),
        (None, Value::Object(values)) => values,
        _ => return Some(patch),
    };
    values.retain(|key, value| {
        let text = value
            .as_str()
            .and_then(|v| base64::engine::general_purpose::STANDARD.decode(v).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let Some(text) = text else {
            return true;
        };
        string_data.insert(key.clone(), Value::String(text));
        false
    });
    match (key, values.is_empty()) {
        (_, true) => None,
        (Some(_), false) => Some(patch),
        (None, false) => Some(add("/data", Value::Object(values))),
    }
}

/// The first path where the merge patch `patch` gives a list, a map or a text where `stored` holds
/// another of the three: the stored value is not the shape the edit was made for, and the patch
/// would replace it unseen. A number and a text count as one, as a quantity may be either.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn replaced_shape(stored: &Value, patch: &Value, at: &str) -> Option<String> {
    let class = |value: &Value| match value {
        Value::Array(_) => Some(0),
        Value::Object(_) => Some(1),
        Value::String(_) | Value::Number(_) => Some(2),
        Value::Null | Value::Bool(_) => None,
    };
    if let (Some(from), Some(to)) = (class(stored), class(patch))
        && from != to
    {
        return Some(at.to_owned());
    }
    let (Value::Object(stored), Value::Object(patch)) = (stored, patch) else {
        return None;
    };
    patch
        .iter()
        .find_map(|(key, value)| replaced_shape(stored.get(key)?, value, &format!("{at}.{key}")))
}

/// The pod spec's pointer, from one of its containers'.
pub(crate) fn spec_of(container_pointer: &str) -> String {
    container_pointer
        .rsplit_once("/containers/")
        .map_or_else(String::new, |(spec, _)| spec.to_owned())
}

/// A label value Kubernetes accepts, not empty ([labels and selectors]).
///
/// [labels and selectors]: https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/#syntax-and-character-set
fn label_value(value: &str) -> bool {
    let alphanumeric = |c: char| c.is_ascii_alphanumeric();
    value.len() <= 63
        && value.starts_with(alphanumeric)
        && value.ends_with(alphanumeric)
        && value
            .chars()
            .all(|c| alphanumeric(c) || matches!(c, '-' | '_' | '.'))
}
