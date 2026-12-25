//! Velero: backups of namespaces' Kubernetes objects, and of their volumes when snapshots or
//! file-system backup are set up, from its `Schedule` and `Backup` objects [velero-schedule]
//! [velero-backup].
//!
//! Velero's objects live in its own namespace (usually `velero`), so they are read cluster-wide
//! and kept when they cover the project's namespace: `includedNamespaces` empty or `*` means every
//! namespace, and `excludedNamespaces` takes some out [velero-backup].
//!
//! # Volumes
//!
//! A Velero backup covers the namespace's objects. Whether it also copies a claim's data depends
//! on volume snapshots (a snapshot location and a CSI driver or provider plugin) or on file-system
//! backup [velero-fsb]. Zeabur counts the project's claims as covered only when the schedule asks
//! for file-system backup of every volume (`defaultVolumesToFsBackup: true`); otherwise the
//! schedule covers the namespace and says that volume data depends on snapshots.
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
pub mod server;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;

use self::crd::{Backup, BackupPhase, Schedule as VeleroSchedule};
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind};
use crate::{Module, NotReadable, Read, try_parsed};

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

/// The namespaces a backup spec covers: `included` empty or `*` means every namespace, and
/// `excluded` takes some out.
struct Scope<'a> {
    included: &'a [String],
    excluded: &'a [String],
    fs_backup: Option<bool>,
}

impl Scope<'_> {
    /// Whether the spec covers `namespace`.
    fn covers(&self, namespace: &str) -> bool {
        let included = self.included;
        let in_scope = included.is_empty() || included.iter().any(|n| n == "*" || n == namespace);
        in_scope && !self.excluded.iter().any(|n| n == namespace)
    }

    fn targets(&self, namespace: &str, volumes: &[String]) -> Vec<Target> {
        let mut out = vec![Target {
            kind: TargetKind::Namespace,
            name: namespace.to_owned(),
            engine: None,
        }];
        if self.fs_backup == Some(true) {
            out.extend(volumes.iter().map(|v| Target {
                kind: TargetKind::Volume,
                name: v.clone(),
                engine: None,
            }));
        }
        out
    }
}

fn backup_scope(backup: &Backup) -> Scope<'_> {
    let spec = &backup.spec;
    Scope {
        included: spec.included_namespaces.as_deref().unwrap_or_default(),
        excluded: spec.excluded_namespaces.as_deref().unwrap_or_default(),
        fs_backup: spec.default_volumes_to_fs_backup,
    }
}

fn schedule_scope(schedule: &VeleroSchedule) -> Scope<'_> {
    let template = &schedule.spec.template;
    Scope {
        included: template.included_namespaces.as_deref().unwrap_or_default(),
        excluded: template.excluded_namespaces.as_deref().unwrap_or_default(),
        fs_backup: template.default_volumes_to_fs_backup,
    }
}

/// How a backup in `phase` went.
pub(crate) const fn outcome(phase: Option<&BackupPhase>) -> Outcome {
    match phase {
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

fn backup_outcome(backup: &Backup) -> Outcome {
    outcome(backup.status.as_ref().and_then(|s| s.phase.as_ref()))
}

/// Whether one of `backups` covers `namespace` and left a backup in its store. A backup that does
/// not read goes to `unread`: it may be one.
///
/// Velero keeps the `Backup`s in step with its object storage and deletes one with its files when
/// it expires [velero-works], so all of them count, not only the newest runs.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn stored(namespace: &str, backups: &[DynamicObject], unread: &mut Vec<NotReadable>) -> bool {
    let mut stored = false;
    for object in backups {
        match try_parsed::<Backup>(object) {
            Ok(backup) => {
                stored |= backup_scope(&backup).covers(namespace)
                    && matches!(
                        backup_outcome(&backup),
                        Outcome::Succeeded | Outcome::PartiallyFailed
                    );
            }
            Err(error) => unread.push(error),
        }
    }
    stored
}

/// The targets of an object that does not read: it may cover the namespace and its volumes.
fn unknown_scope(namespace: &str, volumes: &[String]) -> Vec<Target> {
    Scope {
        included: &[],
        excluded: &[],
        fs_backup: Some(true),
    }
    .targets(namespace, volumes)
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
        let scope = schedule_scope(&schedule);
        if !scope.covers(namespace) || schedule.spec.schedule.is_empty() {
            continue;
        }
        let targets = scope.targets(namespace, volumes);
        let fs_backup = targets.iter().any(|t| t.kind == TargetKind::Volume);
        row.cron = schedule.spec.schedule;
        row.paused = schedule.spec.paused.unwrap_or(false);
        row.targets = targets;
        row.note = (!fs_backup && !volumes.is_empty()).then(|| VOLUMES_NEED_SNAPSHOTS.to_owned());
        out.schedules.push(row);
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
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
        let scope = backup_scope(&backup);
        if !scope.covers(namespace) {
            continue;
        }
        row.targets = scope.targets(namespace, volumes);
        row.outcome = backup_outcome(&backup);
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
        let mut unread = Vec::new();
        let mut backups: Vec<DynamicObject> = (2..=15)
            .map(|n| backup(n, "Failed", serde_json::json!(["*"])))
            .collect();
        assert!(!stored("shop", &backups, &mut unread));
        backups.push(backup(1, "Completed", serde_json::json!(["other"])));
        assert!(!stored("shop", &backups, &mut unread));
        backups.push(backup(1, "Completed", serde_json::json!(["shop"])));
        let runs = findings("shop", &[], &backups, &[]).runs;
        assert!(runs.iter().any(|r| r.outcome == Outcome::Succeeded));
        assert!(stored("shop", &backups, &mut unread));
        assert_eq!(unread, Vec::new());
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

        let mut unread = Vec::new();
        assert!(!stored("shop", std::slice::from_ref(&broken), &mut unread));
        assert_eq!(
            unread.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
            ["daily-2"]
        );
        assert!(stored("shop", &[done, broken], &mut Vec::new()));
    }
}
