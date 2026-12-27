//! Velero: backups of namespaces' Kubernetes objects, and of their volumes when snapshots or
//! file-system backup are set up, from its `Schedule` and `Backup` objects [velero-schedule]
//! [velero-backup].
//!
//! Velero's objects live in its own namespace (usually `velero`), so they are read cluster-wide
//! and kept when they hold the project or its volumes. [`holds`] answers that from the filters of
//! the spec. Where only Velero can match a filter, the object is in [`Findings::unclear`].
//!
//! # Volumes
//!
//! Whether a backup of a project also copies a claim's data depends on volume snapshots (a
//! snapshot location and a CSI driver or provider plugin) or on file-system backup [velero-fsb].
//! Zeabur counts the claims as held only when the spec asks for file-system backup of every volume
//! (`defaultVolumesToFsBackup: true`) and takes the pods and the claims; otherwise the schedule
//! holds the project and says that volume data depends on snapshots.
//!
//! # How a run went
//!
//! `status.phase` [velero-backup]: `Completed`; `PartiallyFailed`; `Failed` or
//! `FailedValidation`; the in-progress phases. A backup made by a schedule carries the label
//! `velero.io/schedule-name` [velero-labels].
//!
//! [velero-schedule]: https://velero.io/docs/v1.17/api-types/schedule/
//! [velero-backup]: https://velero.io/docs/v1.17/api-types/backup/
//! [velero-fsb]: https://velero.io/docs/v1.17/file-system-backup/
//! [velero-works]: https://velero.io/docs/v1.17/how-velero-works/
//! [velero-labels]: https://github.com/vmware-tanzu/velero/blob/v1.17.0/pkg/apis/velero/v1/labels_annotations.go

pub mod cluster;
pub mod crd;
pub mod holds;
pub mod server;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::{Status, StatusCause, StatusDetails};

use self::crd::{Backup, BackupPhase, BackupSpec, Schedule as VeleroSchedule};
use self::holds::Holds;
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, Unread};
use crate::{Module, Read, try_parsed};

/// The module.
pub static MODULE: Module = Module {
    id: "velero",
    component: Some("velero"),
    capability: "volume-backup",
    reads: &[SCHEDULES, BACKUPS, cluster::LOCATIONS],
    http: &[],
};

/// `velero.io/v1` `Schedule`, cluster-wide.
pub const SCHEDULES: Read = Read {
    group: "velero.io",
    version: "v1",
    resource: "schedules",
    kind: "Schedule",
};

/// `velero.io/v1` `Backup`, cluster-wide.
pub const BACKUPS: Read = Read {
    group: "velero.io",
    version: "v1",
    resource: "backups",
    kind: "Backup",
};

/// The note on a schedule whose volume data depends on snapshots.
pub const VOLUMES_NEED_SNAPSHOTS: &str = "backups.veleroVolumesNeedSnapshots";

/// What a schedule or backup with one spec holds of a project.
#[derive(Default)]
struct Held {
    /// The targets it holds.
    targets: Vec<Target>,
    /// Those it may hold ([`Holds::Unclear`]).
    unclear: Vec<Target>,
}

impl Held {
    fn of(spec: &BackupSpec, namespace: &str, volumes: &[String]) -> Self {
        let mut out = Self::default();
        let mut add = |holds: Holds, targets: Vec<Target>| match holds {
            Holds::Yes => out.targets.extend(targets),
            Holds::Unclear => out.unclear.extend(targets),
            Holds::No => {}
        };
        add(
            spec.holds_project(namespace),
            vec![target(TargetKind::Namespace, namespace)],
        );
        add(spec.holds_volumes(namespace), volume_targets(volumes));
        out
    }
}

fn target(kind: TargetKind, name: &str) -> Target {
    Target {
        kind,
        name: name.to_owned(),
        engine: None,
    }
}

fn volume_targets(volumes: &[String]) -> Vec<Target> {
    volumes
        .iter()
        .map(|name| target(TargetKind::Volume, name))
        .collect()
}

/// Why Zeabur does not know what the object `name` of `read` holds: only Velero can match what it
/// selects by ([`Holds::Unclear`]).
#[must_use]
pub fn unclear(read: &Read, name: &str) -> Status {
    let why = "it selects by labels, a resource policy or a name pattern";
    let message = format!("Zeabur can't tell what {} {name} holds: {why}.", read.kind);
    Status::new(422, "Invalid", message).with_details(StatusDetails {
        group: read.group.to_owned(),
        kind: read.kind.to_owned(),
        name: name.to_owned(),
        causes: vec![StatusCause::invalid("spec", &why)],
        ..StatusDetails::default()
    })
}

fn may_hold(read: &Read, name: &str, targets: Vec<Target>) -> Unread {
    Unread {
        provider: MODULE.id.to_owned(),
        targets,
        error: unclear(read, name),
    }
}

/// A finished backup can still have skipped objects.
fn backup_outcome(backup: &Backup) -> Outcome {
    let status = backup.status.as_ref();
    let progress = status.and_then(|s| s.progress.as_ref());
    let short = progress
        .and_then(|p| p.items_backed_up.zip(p.total_items))
        .is_some_and(|(done, total)| done < total);
    match status.and_then(|s| s.phase.as_ref()) {
        Some(BackupPhase::Completed)
            if short || status.and_then(|s| s.errors).unwrap_or_default() > 0 =>
        {
            Outcome::PartiallyFailed
        }
        Some(BackupPhase::Completed) => Outcome::Succeeded,
        Some(BackupPhase::PartiallyFailed) => Outcome::PartiallyFailed,
        Some(BackupPhase::Failed | BackupPhase::FailedValidation) => Outcome::Failed,
        Some(
            BackupPhase::New
            | BackupPhase::Queued
            | BackupPhase::ReadyToStart
            | BackupPhase::InProgress
            | BackupPhase::WaitingForPluginOperations
            | BackupPhase::WaitingForPluginOperationsPartiallyFailed
            | BackupPhase::Finalizing
            | BackupPhase::FinalizingPartiallyFailed,
        )
        | None => Outcome::Running,
        Some(BackupPhase::Deleting) => Outcome::Unknown,
    }
}

/// Whether one of `backups` holds the project `namespace` and is in its store. A backup that does
/// not read may be one, so it is [`Holds::Unclear`].
///
/// Velero keeps the `Backup`s in step with its object storage and deletes one with its files when
/// it expires [velero-works], so all of them count, not only the newest runs.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]).
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn stored(namespace: &str, backups: &[DynamicObject]) -> Holds {
    backups
        .iter()
        .map(|object| match try_parsed::<Backup>(object) {
            Ok(backup) if left_a_backup(backup_outcome(&backup)) => {
                backup.spec.holds_project(namespace)
            }
            Ok(_) => Holds::No,
            Err(_) => Holds::Unclear,
        })
        .max()
        .unwrap_or(Holds::No)
}

/// Whether a run that went so is in its store: it succeeded, or some items failed.
pub(crate) const fn left_a_backup(outcome: Outcome) -> bool {
    matches!(outcome, Outcome::Succeeded | Outcome::PartiallyFailed)
}

/// The targets of an object that does not read: it may hold the project and its volumes.
fn unknown_scope(namespace: &str, volumes: &[String]) -> Vec<Target> {
    let mut targets = vec![target(TargetKind::Namespace, namespace)];
    targets.extend(volume_targets(volumes));
    targets
}

fn namespaced_name(metadata: &ObjectMeta) -> (&str, &str) {
    (
        metadata.namespace.as_deref().unwrap_or_default(),
        metadata.name.as_deref().unwrap_or_default(),
    )
}

/// What Velero's objects say about `namespace` and its claims (`volumes`), with every run. An
/// object that does not read is a row of its own that may cover the namespace.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn findings(
    namespace: &str,
    schedules: &[DynamicObject],
    backups: &[DynamicObject],
    volumes: &[String],
) -> Findings {
    let mut out = Findings::default();
    for object in schedules {
        let (object_namespace, object_name) = namespaced_name(&object.metadata);
        let mut row = Schedule {
            object: Some(SCHEDULES.object(object_namespace, object_name)),
            name: format!("{object_namespace}/{object_name}"),
            provider: MODULE.id.to_owned(),
            ..Schedule::default()
        };
        let schedule = match try_parsed::<VeleroSchedule>(object) {
            Ok(schedule) => schedule,
            Err(error) => {
                row.targets = unknown_scope(namespace, volumes);
                row.error = Some(error.status());
                out.schedules.push(row);
                continue;
            }
        };
        if schedule.spec.schedule.is_empty() {
            continue;
        }
        let template = &schedule.spec.template;
        let held = Held::of(template, namespace, volumes);
        row.paused = schedule.spec.paused.unwrap_or(false);
        if !held.unclear.is_empty() && !row.paused {
            out.unclear
                .push(may_hold(&SCHEDULES, object_name, held.unclear));
        }
        if held.targets.is_empty() {
            continue;
        }
        row.targets = held.targets;
        row.note = (template.copies_files() == Holds::No && !volumes.is_empty())
            .then(|| VOLUMES_NEED_SNAPSHOTS.to_owned());
        row.cron = schedule.spec.schedule;
        out.schedules.push(row);
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    let mut unsure: Vec<(String, Target)> = Vec::new();
    for object in backups {
        let (object_namespace, object_name) = namespaced_name(&object.metadata);
        let mut row = Run {
            error: None,
            name: object_name.to_owned(),
            provider: MODULE.id.to_owned(),
            targets: unknown_scope(namespace, volumes),
            outcome: Outcome::Unknown,
            started_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
            finished_at: None,
            message: None,
            restore_from: None,
            location: None,
            location_unknown: false,
            recorded: None,
            object: Some(BACKUPS.object(object_namespace, object_name)),
        };
        let backup = match try_parsed::<Backup>(object) {
            Ok(backup) => backup,
            Err(error) => {
                row.error = Some(error.status());
                out.runs.push(row);
                continue;
            }
        };
        let held = Held::of(&backup.spec, namespace, volumes);
        row.outcome = backup_outcome(&backup);
        if left_a_backup(row.outcome) {
            unsure.extend(held.unclear.into_iter().map(|t| (row.name.clone(), t)));
        }
        if held.targets.is_empty() {
            continue;
        }
        row.targets = held.targets;
        let status = backup.status.unwrap_or_default();
        row.started_at =
            crate::backups::started_at(status.start_timestamp.map(|t| t.0), &object.metadata);
        row.finished_at = status.completion_timestamp.map(|t| t.0);
        row.message = status
            .errors
            .filter(|n| *n > 0)
            .map(|n| format!("{n} errors"));
        out.runs.push(row);
    }
    // One backup that may hold a target is enough, and none is needed beside one that does.
    for (backup, target) in unsure {
        let known = (out.runs.iter())
            .any(|r| left_a_backup(r.outcome) && r.targets.contains(&target))
            || (out.unclear.iter()).any(|u| u.targets.contains(&target));
        if !known {
            out.unclear.push(may_hold(&BACKUPS, &backup, vec![target]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(value: serde_json::Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_schedule_of_every_namespace_covers_the_namespace_but_not_its_volumes() {
        let schedule = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Schedule",
            "metadata": {"name": "daily", "namespace": "velero"},
            "spec": {"schedule": "0 3 * * *", "template": {"includedNamespaces": ["*"]}}
        }));
        let found = findings("shop", &[schedule], &[], &["data".to_owned()]);
        let s = &found.schedules[0];
        assert_eq!(s.name, "velero/daily");
        assert_eq!(s.targets.len(), 1);
        assert_eq!(s.note.as_deref(), Some(VOLUMES_NEED_SNAPSHOTS));
    }

    #[test]
    fn excluded_namespaces_and_fs_backup_are_honoured() {
        let excluded = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Schedule",
            "metadata": {"name": "others", "namespace": "velero"},
            "spec": {"schedule": "0 3 * * *", "template": {"excludedNamespaces": ["shop"]}}
        }));
        let fs = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Schedule",
            "metadata": {"name": "shop-fs", "namespace": "velero"},
            "spec": {"schedule": "0 4 * * *", "template": {
                "includedNamespaces": ["shop"], "defaultVolumesToFsBackup": true}}
        }));
        let found = findings("shop", &[excluded, fs], &[], &["data".to_owned()]);
        assert_eq!(found.schedules.len(), 1);
        assert!(found.schedules[0].targets.iter().any(|t| t.name == "data"));
    }

    #[test]
    fn a_partially_failed_backup_reports_its_errors() {
        let backup = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Backup",
            "metadata": {"name": "daily-1", "namespace": "velero"},
            "spec": {"includedNamespaces": ["shop"]},
            "status": {"phase": "PartiallyFailed", "errors": 2,
                       "startTimestamp": "2026-10-14T03:00:00Z", "completionTimestamp": "2026-10-14T03:02:00Z"}
        }));
        let found = findings("shop", &[], &[backup], &[]);
        assert_eq!(found.runs[0].outcome, Outcome::PartiallyFailed);
        assert_eq!(found.runs[0].message.as_deref(), Some("2 errors"));
    }

    #[test]
    fn each_schedule_and_run_names_its_own_object() {
        use zeabur_model::ObjectReference;
        let schedule = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Schedule",
            "metadata": {"name": "nightly", "namespace": "velero"},
            "spec": {"schedule": "0 3 * * *", "template": {"includedNamespaces": ["shop"]}}
        }));
        let backup = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-1", "namespace": "velero"},
            "spec": {"includedNamespaces": ["shop"]}
        }));
        let found = findings("shop", &[schedule], &[backup], &[]);
        assert_eq!(
            found.schedules[0].object,
            Some(ObjectReference::complete(
                "velero.io/v1",
                "Schedule",
                Some("velero"),
                "nightly"
            ))
        );
        assert_eq!(
            found.runs[0].object,
            Some(ObjectReference::complete(
                "velero.io/v1",
                "Backup",
                Some("velero"),
                "nightly-1"
            ))
        );
    }

    #[test]
    fn a_queued_backup_runs_and_one_being_deleted_is_unknown() {
        let backup = |phase: &str| {
            object(serde_json::json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": "daily-1", "namespace": "velero"},
                "spec": {"includedNamespaces": ["shop"]},
                "status": {"phase": phase}
            }))
        };
        let outcome = |phase| findings("shop", &[], &[backup(phase)], &[]).runs[0].outcome;
        assert_eq!(outcome("Queued"), Outcome::Running);
        assert_eq!(outcome("ReadyToStart"), Outcome::Running);
        assert_eq!(outcome("Deleting"), Outcome::Unknown);
    }

    #[test]
    fn a_backup_velero_has_not_picked_up_yet_is_running() {
        let fresh = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Backup",
            "metadata": {"name": "daily-1", "namespace": "velero"},
            "spec": {"includedNamespaces": ["shop"]}
        }));
        let found = findings("shop", &[], &[fresh], &[]);
        assert_eq!(found.runs[0].outcome, Outcome::Running);
    }

    #[test]
    fn every_completed_backup_of_the_namespace_is_stored_not_only_the_newest() {
        let backup = |n: u32, phase: &str, included: serde_json::Value| {
            object(serde_json::json!({
                "apiVersion": "velero.io/v1", "kind": "Backup",
                "metadata": {"name": format!("daily-{n}"), "namespace": "velero"},
                "spec": {"includedNamespaces": included},
                "status": {"phase": phase,
                           "completionTimestamp": format!("2026-10-{:02}T03:00:00Z", n)}
            }))
        };
        let mut backups: Vec<DynamicObject> = (2..=15)
            .map(|n| backup(n, "Failed", serde_json::json!(["*"])))
            .collect();
        assert_eq!(stored("shop", &backups), Holds::No);
        backups.push(backup(1, "Completed", serde_json::json!(["other"])));
        assert_eq!(stored("shop", &backups), Holds::No);
        backups.push(backup(1, "Completed", serde_json::json!(["shop"])));
        let runs = findings("shop", &[], &backups, &[]).runs;
        assert!(runs.iter().any(|r| r.outcome == Outcome::Succeeded));
        assert_eq!(stored("shop", &backups), Holds::Yes);
    }

    #[test]
    fn a_schedule_or_backup_that_does_not_read_is_its_own_row_and_the_others_stay() {
        let fine = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Schedule",
            "metadata": {"name": "daily", "namespace": "velero"},
            "spec": {"schedule": "0 3 * * *", "template": {"includedNamespaces": ["shop"]}}
        }));
        let odd = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Schedule",
            "metadata": {"name": "odd", "namespace": "velero"},
            "spec": {"schedule": "0 4 * * *"}
        }));
        let done = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Backup",
            "metadata": {"name": "daily-1", "namespace": "velero"},
            "spec": {"includedNamespaces": ["shop"]},
            "status": {"phase": "Completed"}
        }));
        let broken = object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": "Backup",
            "metadata": {"name": "daily-2", "namespace": "velero"},
            "spec": {"includedNamespaces": ["shop"]},
            "status": {"phase": "Completed", "startTimestamp": "yesterday"}
        }));
        let found = findings(
            "shop",
            &[fine, odd],
            &[done.clone(), broken.clone()],
            &["data".to_owned()],
        );
        let odd = found
            .schedules
            .iter()
            .find(|s| s.name == "velero/odd")
            .unwrap();
        assert!(odd.error.is_some());
        assert!(odd.targets.iter().any(|t| t.name == "data"));
        let daily = found
            .schedules
            .iter()
            .find(|s| s.name == "velero/daily")
            .unwrap();
        assert_eq!(daily.error, None);
        let broken_run = found.runs.iter().find(|r| r.name == "daily-2").unwrap();
        assert!(broken_run.error.is_some());
        assert_eq!(broken_run.outcome, Outcome::Unknown);
        let done_run = found.runs.iter().find(|r| r.name == "daily-1").unwrap();
        assert_eq!(done_run.outcome, Outcome::Succeeded);

        assert_eq!(
            stored("shop", std::slice::from_ref(&broken)),
            Holds::Unclear
        );
        assert_eq!(stored("shop", &[done, broken]), Holds::Yes);
    }

    /// How `volume` and the project `shop` stand by `schedules` and `backups`: the state, whether
    /// a backup exists, and the objects named as unclear.
    fn standing(
        schedules: &[DynamicObject],
        backups: &[DynamicObject],
    ) -> Vec<(crate::backups::CoverageState, bool, Vec<String>)> {
        let volumes = ["data".to_owned()];
        let found = findings("shop", schedules, backups, &volumes);
        crate::backups::coverage(
            k8s_openapi::jiff::Timestamp::UNIX_EPOCH,
            &crate::backups::targets("shop", &volumes, &[]),
            std::slice::from_ref(&found),
        )
        .into_iter()
        .map(|c| {
            let named = c.errors.into_iter().filter_map(|e| e.details);
            (c.state, c.backed_up, named.map(|d| d.name).collect())
        })
        .collect()
    }

    fn filtered(kind: &str, name: &str, filters: &serde_json::Value) -> DynamicObject {
        let mut spec = filters.clone();
        spec["defaultVolumesToFsBackup"] = serde_json::json!(true);
        if kind == "Schedule" {
            spec = serde_json::json!({"schedule": "0 3 * * *", "template": spec});
        }
        object(serde_json::json!({
            "apiVersion": "velero.io/v1", "kind": kind,
            "metadata": {"name": name, "namespace": "velero"},
            "spec": spec, "status": {"phase": if kind == "Backup" { "Completed" } else { "Enabled" }}
        }))
    }

    #[test]
    fn a_backup_that_leaves_out_pods_or_claims_is_no_backup_of_a_volume() {
        use crate::backups::CoverageState;
        for left_out in ["pods", "persistentvolumeclaims"] {
            let filters = serde_json::json!({"excludedResources": [left_out]});
            let volume = &standing(
                &[filtered("Schedule", "daily", &filters)],
                &[filtered("Backup", "daily-1", &filters)],
            )[0];
            assert_eq!(volume, &(CoverageState::Unscheduled, false, Vec::new()));
        }
        let settings = serde_json::json!({"includedResources": ["configmaps", "secrets"]});
        for target in standing(
            &[filtered("Schedule", "daily", &settings)],
            &[filtered("Backup", "daily-1", &settings)],
        ) {
            assert_eq!(target, (CoverageState::Unscheduled, false, Vec::new()));
        }
    }

    #[test]
    fn a_backup_by_labels_leaves_the_state_unknown_unless_another_one_holds_everything() {
        use crate::backups::CoverageState;
        let by_label = serde_json::json!({"labelSelector": {"matchLabels": {"app": "web"}}});
        let some = filtered("Schedule", "some", &by_label);
        let some_done = filtered("Backup", "some-1", &by_label);
        let whole = filtered("Schedule", "whole", &serde_json::json!({}));
        let whole_done = filtered("Backup", "whole-1", &serde_json::json!({}));
        for target in standing(std::slice::from_ref(&some), &[]) {
            assert_eq!(
                target,
                (CoverageState::Unknown, false, vec!["some".to_owned()])
            );
        }
        for target in standing(&[], std::slice::from_ref(&some_done)) {
            assert_eq!(
                target,
                (CoverageState::Unknown, false, vec!["some-1".to_owned()])
            );
        }
        for target in standing(&[some, whole], &[some_done, whole_done]) {
            assert_eq!(target, (CoverageState::Ok, true, Vec::new()));
        }
    }
}
