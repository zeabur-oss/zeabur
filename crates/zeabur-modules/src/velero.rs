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

use serde::Deserialize;
use zeabur_kube::DynamicObject;

pub mod cluster;

use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::{Module, Read, filled_time, read_as};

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

/// What Zeabur reads of a backup's spec, which a `Schedule` holds as its `template`.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupSpec {
    #[serde(default)]
    included_namespaces: Vec<String>,
    #[serde(default)]
    excluded_namespaces: Vec<String>,
    default_volumes_to_fs_backup: Option<bool>,
}

impl BackupSpec {
    /// Whether the spec covers `namespace`.
    fn covers(&self, namespace: &str) -> bool {
        let included = &self.included_namespaces;
        let in_scope = included.is_empty() || included.iter().any(|n| n == "*" || n == namespace);
        in_scope && !self.excluded_namespaces.iter().any(|n| n == namespace)
    }

    fn targets(&self, namespace: &str, volumes: &[String]) -> Vec<Target> {
        let mut out = vec![Target {
            kind: TargetKind::Namespace,
            name: namespace.to_owned(),
        }];
        if self.default_volumes_to_fs_backup == Some(true) {
            out.extend(volumes.iter().map(|v| Target {
                kind: TargetKind::Volume,
                name: v.clone(),
            }));
        }
        out
    }
}

/// What Zeabur reads of a `Backup`.
#[derive(Default, Deserialize)]
struct BackupRead {
    #[serde(default)]
    spec: BackupSpec,
    #[serde(default)]
    status: BackupStatus,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupStatus {
    phase: Option<String>,
    errors: Option<u64>,
    start_timestamp: Option<String>,
    completion_timestamp: Option<String>,
}

impl BackupStatus {
    fn outcome(&self) -> Outcome {
        match self.phase.as_deref() {
            Some("Completed") => Outcome::Succeeded,
            Some("PartiallyFailed") => Outcome::PartiallyFailed,
            Some("Failed" | "FailedValidation") => Outcome::Failed,
            Some(
                "New"
                | "InProgress"
                | "WaitingForPluginOperations"
                | "WaitingForPluginOperationsPartiallyFailed"
                | "Finalizing"
                | "FinalizingPartiallyFailed",
            ) => Outcome::Running,
            _ => Outcome::Unknown,
        }
    }
}

/// What Zeabur reads of a `Schedule`.
#[derive(Default, Deserialize)]
struct ScheduleRead {
    #[serde(default)]
    spec: ScheduleSpec,
}

#[derive(Default, Deserialize)]
struct ScheduleSpec {
    schedule: Option<String>,
    paused: Option<bool>,
    #[serde(default)]
    template: BackupSpec,
}

/// Whether one of `backups` covers `namespace` and left a backup in its store.
///
/// Velero keeps the
/// `Backup`s in step with its object storage and deletes one with its files when it expires
/// [velero-works], so all of them count, not only the newest runs.
#[must_use]
pub fn stored(namespace: &str, backups: &[DynamicObject]) -> bool {
    backups.iter().any(|b| {
        let read: BackupRead = read_as(b);
        read.spec.covers(namespace)
            && matches!(
                read.status.outcome(),
                Outcome::Succeeded | Outcome::PartiallyFailed
            )
    })
}

/// What Velero's objects say about `namespace` and its claims (`volumes`). Runs are the newest
/// ten.
#[must_use]
pub fn findings(
    namespace: &str,
    schedules: &[DynamicObject],
    backups: &[DynamicObject],
    volumes: &[String],
) -> Findings {
    let mut out = Findings::default();
    for object in schedules {
        let read: ScheduleRead = read_as(object);
        let spec = read.spec;
        if !spec.template.covers(namespace) {
            continue;
        }
        let Some(cron) = spec.schedule.filter(|s| !s.is_empty()) else {
            continue;
        };
        let targets = spec.template.targets(namespace, volumes);
        let fs_backup = targets.iter().any(|t| t.kind == TargetKind::Volume);
        out.schedules.push(Schedule {
            name: format!(
                "{}/{}",
                object.metadata.namespace.as_deref().unwrap_or_default(),
                object.metadata.name.as_deref().unwrap_or_default()
            ),
            provider: MODULE.id.to_owned(),
            cron,
            paused: spec.paused.unwrap_or(false),
            targets,
            note: (!fs_backup && !volumes.is_empty()).then(|| VOLUMES_NEED_SNAPSHOTS.to_owned()),
            ..Schedule::default()
        });
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    for object in backups {
        let read: BackupRead = read_as(object);
        if !read.spec.covers(namespace) {
            continue;
        }
        let errors = read.status.errors.filter(|n| *n > 0);
        out.runs.push(Run {
            name: object.metadata.name.clone().unwrap_or_default(),
            provider: MODULE.id.to_owned(),
            targets: read.spec.targets(namespace, volumes),
            outcome: read.status.outcome(),
            started_at: filled_time(read.status.start_timestamp.as_ref()),
            finished_at: filled_time(read.status.completion_timestamp.as_ref()),
            message: errors.map(|n| format!("{n} errors")),
            restore_from: None,
        });
    }
    newest(&mut out.runs, 10);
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
        assert!(!stored("shop", &backups));
        backups.push(backup(1, "Completed", serde_json::json!(["other"])));
        assert!(!stored("shop", &backups));
        backups.push(backup(1, "Completed", serde_json::json!(["shop"])));
        assert_eq!(findings("shop", &[], &backups, &[]).runs.len(), 10);
        assert!(stored("shop", &backups));
    }
}
