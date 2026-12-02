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
mod view;

use zeabur_kube::DynamicObject;
use zeabur_model::{Field, ViewGap};

use self::view::VELERO;
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::view::read_or_gap;
use crate::{Module, Read};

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
struct Scope {
    included: Vec<String>,
    excluded: Vec<String>,
    fs_backup: Option<bool>,
}

impl Scope {
    /// The scope of `spec`, the `Backup`'s `spec` or the `Schedule`'s `spec.template` (`at`).
    /// A field that does not read is a gap of `gaps`: whether the spec covers a namespace is then
    /// not known.
    fn of(spec: &view::BackupSpec, at: &str, gaps: &mut Vec<ViewGap>) -> Self {
        Self {
            included: view::list(
                &spec.included_namespaces,
                &format!("{at}.includedNamespaces"),
                gaps,
            ),
            excluded: view::list(
                &spec.excluded_namespaces,
                &format!("{at}.excludedNamespaces"),
                gaps,
            ),
            fs_backup: spec
                .default_volumes_to_fs_backup
                .get(&format!("{at}.defaultVolumesToFsBackup"), VELERO, gaps)
                .copied(),
        }
    }

    /// Whether the spec covers `namespace`.
    fn covers(&self, namespace: &str) -> bool {
        let included = &self.included;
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

/// Every target an object whose scope does not read may cover.
fn may_cover(namespace: &str, volumes: &[String]) -> Vec<Target> {
    Scope {
        included: Vec::new(),
        excluded: Vec::new(),
        fs_backup: Some(true),
    }
    .targets(namespace, volumes)
}

/// How a backup in `phase` went.
pub(crate) fn outcome(phase: Option<&str>) -> Outcome {
    match phase {
        Some("Completed") => Outcome::Succeeded,
        Some("PartiallyFailed") => Outcome::PartiallyFailed,
        Some("Failed" | "FailedValidation") => Outcome::Failed,
        Some(
            "New"
            | "Queued"
            | "ReadyToStart"
            | "InProgress"
            | "WaitingForPluginOperations"
            | "WaitingForPluginOperationsPartiallyFailed"
            | "Finalizing"
            | "FinalizingPartiallyFailed",
        ) => Outcome::Running,
        _ => Outcome::Unknown,
    }
}

/// The scope and the phase of a `Backup`, and the gaps of the fields that decide them.
struct BackupFacts {
    scope: Scope,
    phase: Option<String>,
    /// The gaps of the scope: whether the backup covers a namespace is not known.
    scope_gaps: Vec<ViewGap>,
    /// The gaps of the phase.
    phase_gaps: Vec<ViewGap>,
}

/// What `object`, a `Backup`, says of its scope and its phase.
fn backup_facts(object: &DynamicObject) -> Result<(view::Backup, BackupFacts), ViewGap> {
    let view = read_or_gap::<view::Backup>(object, VELERO)?;
    let mut scope_gaps = Vec::new();
    let mut phase_gaps = Vec::new();
    let scope = view.spec.need("spec", VELERO, &mut scope_gaps).map_or(
        Scope {
            included: Vec::new(),
            excluded: Vec::new(),
            fs_backup: None,
        },
        |spec| Scope::of(spec, "spec", &mut scope_gaps),
    );
    let phase = view
        .status
        .get("status", VELERO, &mut phase_gaps)
        .and_then(|s| view::text(&s.phase, "status.phase", &mut phase_gaps));
    Ok((
        view,
        BackupFacts {
            scope,
            phase,
            scope_gaps,
            phase_gaps,
        },
    ))
}

/// Whether one of `backups` covers `namespace` and left a backup in its store.
///
/// Velero keeps the
/// `Backup`s in step with its object storage and deletes one with its files when it expires
/// [velero-works], so all of them count, not only the newest runs.
///
/// A backup whose scope or phase does not read might hold the namespace: it is a gap of `gaps`,
/// by the object's name, and does not count.
#[must_use]
pub fn stored(namespace: &str, backups: &[DynamicObject], gaps: &mut Vec<ViewGap>) -> bool {
    let mut found = false;
    for object in backups {
        let name = object.metadata.name.as_deref().unwrap_or_default();
        let facts = match backup_facts(object) {
            Ok((_, facts)) => facts,
            Err(gap) => {
                gaps.push(gap);
                continue;
            }
        };
        if facts.scope_gaps.is_empty() && !facts.scope.covers(namespace) {
            continue;
        }
        if !facts.scope_gaps.is_empty() || !facts.phase_gaps.is_empty() {
            gaps.extend(
                facts
                    .scope_gaps
                    .into_iter()
                    .chain(facts.phase_gaps)
                    .map(|gap| gap.of(name)),
            );
            continue;
        }
        found |= matches!(
            outcome(facts.phase.as_deref()),
            Outcome::Succeeded | Outcome::PartiallyFailed
        );
    }
    found
}

/// What Velero's objects say about `namespace` and its claims (`volumes`). Runs are the newest
/// ten.
///
/// An object whose scope does not read may cover the namespace and any claim: it is unread, and
/// the claims it may cover are named. A run whose phase or times do not read is unread too.
#[must_use]
pub fn findings(
    namespace: &str,
    schedules: &[DynamicObject],
    backups: &[DynamicObject],
    volumes: &[String],
) -> Findings {
    let mut out = Findings::default();
    for object in schedules {
        out.schedules
            .extend(schedule_row(namespace, object, volumes));
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    for object in backups {
        out.runs.extend(run_row(namespace, object, volumes));
    }
    newest(&mut out.runs, 10);
    out
}

fn schedule_row(namespace: &str, object: &DynamicObject, volumes: &[String]) -> Option<Schedule> {
    let object_namespace = object.metadata.namespace.as_deref().unwrap_or_default();
    let object_name = object.metadata.name.as_deref().unwrap_or_default();
    let unread = |unread: Vec<ViewGap>| Schedule {
        object: Some(SCHEDULES.object(object_namespace, object_name)),
        name: format!("{object_namespace}/{object_name}"),
        provider: MODULE.id.to_owned(),
        targets: may_cover(namespace, volumes),
        unread: unread.into_iter().map(|gap| gap.of(object_name)).collect(),
        coverage_unknown: true,
        ..Schedule::default()
    };
    let view = match read_or_gap::<view::Schedule>(object, VELERO) {
        Ok(view) => view,
        Err(gap) => return Some(unread(vec![gap])),
    };
    let mut gaps = Vec::new();
    let spec = view.spec.need("spec", VELERO, &mut gaps);
    let template = spec.and_then(|s| s.template.need("spec.template", VELERO, &mut gaps));
    let scope = template.map(|t| Scope::of(t, "spec.template", &mut gaps));
    let Some(scope) = scope.filter(|_| gaps.is_empty()) else {
        return Some(unread(gaps));
    };
    if !scope.covers(namespace) {
        return None;
    }
    let cron = spec.and_then(|s| view::text(&s.schedule, "spec.schedule", &mut gaps));
    let paused = spec
        .and_then(|s| s.paused.get("spec.paused", VELERO, &mut gaps))
        .copied();
    if !gaps.is_empty() {
        return Some(unread(gaps));
    }
    let cron = cron?;
    let targets = scope.targets(namespace, volumes);
    let fs_backup = targets.iter().any(|t| t.kind == TargetKind::Volume);
    Some(Schedule {
        object: Some(SCHEDULES.object(object_namespace, object_name)),
        name: format!("{object_namespace}/{object_name}"),
        provider: MODULE.id.to_owned(),
        cron,
        paused: paused.unwrap_or(false),
        targets,
        note: (!fs_backup && !volumes.is_empty()).then(|| VOLUMES_NEED_SNAPSHOTS.to_owned()),
        ..Schedule::default()
    })
}

fn run_row(namespace: &str, object: &DynamicObject, volumes: &[String]) -> Option<Run> {
    let name = object.metadata.name.clone().unwrap_or_default();
    let link = BACKUPS.object(
        object.metadata.namespace.as_deref().unwrap_or_default(),
        &name,
    );
    let unread = |unread: Vec<ViewGap>| Run {
        unread: unread.into_iter().map(|gap| gap.of(&name)).collect(),
        name: name.clone(),
        provider: MODULE.id.to_owned(),
        targets: may_cover(namespace, volumes),
        outcome: Outcome::Unknown,
        started_at: None,
        finished_at: None,
        message: None,
        restore_from: None,
        object: Some(link.clone()),
    };
    let (view, facts) = match backup_facts(object) {
        Ok(read) => read,
        Err(gap) => return Some(unread(vec![gap])),
    };
    if facts.scope_gaps.is_empty() && !facts.scope.covers(namespace) {
        return None;
    }
    let mut gaps = facts.scope_gaps;
    gaps.extend(facts.phase_gaps);
    let status = match &view.status {
        Field::Read(status) => Some(status),
        Field::Absent | Field::Unread(_) => None,
    };
    let errors = status
        .and_then(|s| view::count(&s.errors, "status.errors", &mut gaps))
        .filter(|n| *n > 0);
    let started_at =
        status.and_then(|s| view::time(&s.start_timestamp, "status.startTimestamp", &mut gaps));
    let finished_at = status.and_then(|s| {
        view::time(
            &s.completion_timestamp,
            "status.completionTimestamp",
            &mut gaps,
        )
    });
    if !gaps.is_empty() {
        return Some(unread(gaps));
    }
    Some(Run {
        unread: Vec::new(),
        name: name.clone(),
        provider: MODULE.id.to_owned(),
        targets: facts.scope.targets(namespace, volumes),
        outcome: outcome(facts.phase.as_deref()),
        started_at,
        finished_at,
        message: errors.map(|n| format!("{n} errors")),
        restore_from: None,
        object: Some(link),
    })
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
        assert!(!stored("shop", &backups, &mut Vec::new()));
        backups.push(backup(1, "Completed", serde_json::json!(["other"])));
        assert!(!stored("shop", &backups, &mut Vec::new()));
        backups.push(backup(1, "Completed", serde_json::json!(["shop"])));
        assert_eq!(findings("shop", &[], &backups, &[]).runs.len(), 10);
        assert!(stored("shop", &backups, &mut Vec::new()));
    }
}
