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

use self::crd::backups::{Backup, BackupStatusPhase};
use self::crd::schedules::Schedule as VeleroSchedule;
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::{Module, Read, filled_time};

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
        }];
        if self.fs_backup == Some(true) {
            out.extend(volumes.iter().map(|v| Target {
                kind: TargetKind::Volume,
                name: v.clone(),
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
pub(crate) const fn outcome(phase: Option<&BackupStatusPhase>) -> Outcome {
    match phase {
        Some(BackupStatusPhase::Completed) => Outcome::Succeeded,
        Some(BackupStatusPhase::PartiallyFailed) => Outcome::PartiallyFailed,
        Some(BackupStatusPhase::Failed | BackupStatusPhase::FailedValidation) => Outcome::Failed,
        Some(
            BackupStatusPhase::New
            | BackupStatusPhase::Queued
            | BackupStatusPhase::ReadyToStart
            | BackupStatusPhase::InProgress
            | BackupStatusPhase::WaitingForPluginOperations
            | BackupStatusPhase::WaitingForPluginOperationsPartiallyFailed
            | BackupStatusPhase::Finalizing
            | BackupStatusPhase::FinalizingPartiallyFailed,
        )
        | None => Outcome::Running,
        Some(BackupStatusPhase::Deleting) => Outcome::Unknown,
    }
}

fn backup_outcome(backup: &Backup) -> Outcome {
    outcome(backup.status.as_ref().and_then(|s| s.phase.as_ref()))
}

/// Whether one of `backups` covers `namespace` and left a backup in its store.
///
/// Velero keeps the
/// `Backup`s in step with its object storage and deletes one with its files when it expires
/// [velero-works], so all of them count, not only the newest runs.
#[must_use]
pub fn stored(namespace: &str, backups: &[Backup]) -> bool {
    backups.iter().any(|backup| {
        backup_scope(backup).covers(namespace)
            && matches!(
                backup_outcome(backup),
                Outcome::Succeeded | Outcome::PartiallyFailed
            )
    })
}

/// What Velero's objects say about `namespace` and its claims (`volumes`). Runs are the newest
/// ten.
#[must_use]
pub fn findings(
    namespace: &str,
    schedules: &[VeleroSchedule],
    backups: &[Backup],
    volumes: &[String],
) -> Findings {
    let mut out = Findings::default();
    for schedule in schedules {
        let scope = schedule_scope(schedule);
        if !scope.covers(namespace) || schedule.spec.schedule.is_empty() {
            continue;
        }
        let targets = scope.targets(namespace, volumes);
        let fs_backup = targets.iter().any(|t| t.kind == TargetKind::Volume);
        let object_namespace = schedule.metadata.namespace.as_deref().unwrap_or_default();
        let object_name = schedule.metadata.name.as_deref().unwrap_or_default();
        out.schedules.push(Schedule {
            object: Some(SCHEDULES.object(object_namespace, object_name)),
            name: format!("{object_namespace}/{object_name}"),
            provider: MODULE.id.to_owned(),
            cron: schedule.spec.schedule.clone(),
            paused: schedule.spec.paused.unwrap_or(false),
            targets,
            note: (!fs_backup && !volumes.is_empty()).then(|| VOLUMES_NEED_SNAPSHOTS.to_owned()),
            ..Schedule::default()
        });
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    for backup in backups {
        let scope = backup_scope(backup);
        if !scope.covers(namespace) {
            continue;
        }
        let status = backup.status.clone().unwrap_or_default();
        let errors = status.errors.filter(|n| *n > 0);
        out.runs.push(Run {
            unreadable: None,
            name: backup.metadata.name.clone().unwrap_or_default(),
            provider: MODULE.id.to_owned(),
            targets: scope.targets(namespace, volumes),
            outcome: backup_outcome(backup),
            started_at: filled_time(status.start_timestamp.as_ref()),
            finished_at: filled_time(status.completion_timestamp.as_ref()),
            message: errors.map(|n| format!("{n} errors")),
            restore_from: None,
            object: Some(BACKUPS.object(
                backup.metadata.namespace.as_deref().unwrap_or_default(),
                backup.metadata.name.as_deref().unwrap_or_default(),
            )),
        });
    }
    newest(&mut out.runs, 10);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object<K: serde::de::DeserializeOwned>(value: serde_json::Value) -> K {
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
        use crate::backups::ObjectLink;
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
            Some(ObjectLink {
                namespace: "velero".to_owned(),
                group: "velero.io".to_owned(),
                version: "v1".to_owned(),
                resource: "schedules".to_owned(),
                name: "nightly".to_owned(),
            })
        );
        assert_eq!(
            found.runs[0].object,
            Some(ObjectLink {
                namespace: "velero".to_owned(),
                group: "velero.io".to_owned(),
                version: "v1".to_owned(),
                resource: "backups".to_owned(),
                name: "nightly-1".to_owned(),
            })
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
        let mut backups: Vec<Backup> = (2..=15)
            .map(|n| backup(n, "Failed", serde_json::json!(["*"])))
            .collect();
        assert!(!stored("shop", &backups));
        backups.push(backup(1, "Completed", serde_json::json!(["other"])));
        assert!(!stored("shop", &backups));
        backups.push(backup(1, "Completed", serde_json::json!(["shop"])));
        assert_eq!(findings("shop", &[], &backups, &[]).runs.len(), 10);
        assert!(stored("shop", &backups));
    }
}
