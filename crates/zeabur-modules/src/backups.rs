//! The backups capability: which of a project's volumes, databases and namespace a backup
//! schedule covers, and how the latest backups went, whoever takes them.
//!
//! Each provider ([`crate::k8up`], [`crate::velero`], [`crate::cloudnative_pg`]) turns its own
//! objects into the shared model below; this module combines them per target. The model is
//! read-only: what is shared across providers is the list, the schedule and the outcome. How a
//! backup is restored differs too much between them (file-level restic snapshots, whole-namespace
//! resource backups, PostgreSQL base backups with WAL) to share, and stays with each provider.
//!
//! Outcomes are reported as each provider states them; Zeabur does not test that a backup can be
//! restored.

use std::collections::BTreeMap;

use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_model::{Citation, Fix, FixKind, Gap, Message, Origin, Severity, ViewGap, WorkloadRef};

/// What a backup covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupTargetKind)]
pub enum TargetKind {
    /// A PersistentVolumeClaim's files.
    Volume,
    /// A PostgreSQL (or other database) cluster an operator runs.
    Database,
    /// The namespace's Kubernetes objects.
    Namespace,
}

/// One thing a backup covers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupTarget)]
pub struct Target {
    /// What it is.
    pub kind: TargetKind,
    /// Its name: the claim, the database cluster or the namespace.
    pub name: String,
}

/// How a backup run went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupOutcome)]
pub enum Outcome {
    /// It finished and the provider reports success.
    Succeeded,
    /// It finished with some items failed.
    PartiallyFailed,
    /// It failed.
    Failed,
    /// It is running or waiting to run.
    Running,
    /// The provider's object says nothing Zeabur can read.
    Unknown,
}

/// Where one object is on the Objects page: the project (its namespace) and the object's API
/// resource and name. The server names it, so the interface does not rebuild it from a kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ObjectLink)]
pub struct ObjectLink {
    /// The object's namespace, the project it opens in.
    pub namespace: String,
    /// The API group; empty for the core group.
    pub group: String,
    /// The version.
    pub version: String,
    /// The plural resource name.
    pub resource: String,
    /// The object's name.
    pub name: String,
}

/// One backup run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupRun)]
pub struct Run {
    /// The provider's object name.
    pub name: String,
    /// The provider (module id).
    pub provider: String,
    /// What it covered. For an unreadable run, the cluster it names, when it still says.
    pub targets: Vec<Target>,
    /// How it went.
    pub outcome: Outcome,
    /// When it started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When it finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// The provider's message, for a failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What a restore of this backup names: CloudNativePG's backup ID, Percona's destination, or
    /// the time MOCO and mariadb-operator restore to. Absent when it cannot be restored yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restore_from: Option<String>,
    /// The provider's object, when this run is one: a K8up, Velero or CloudNativePG `Backup`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectLink>,
    /// The fields of the object that do not read, so the run counts for no target and for no
    /// restore. A view that fails as a whole is one gap at the root path, and every other field
    /// is then empty or unknown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<ViewGap>,
}

impl Run {
    /// The time it is sorted by: finished, else started.
    #[must_use]
    pub fn time(&self) -> Option<Timestamp> {
        self.finished_at.or(self.started_at)
    }

    /// It left a backup in its store: it succeeded, or some items failed.
    #[must_use]
    pub const fn stored(&self) -> bool {
        matches!(self.outcome, Outcome::Succeeded | Outcome::PartiallyFailed)
    }
}

/// One backup schedule.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupSchedule)]
pub struct Schedule {
    /// The provider's object, `<namespace>/<name>`.
    pub name: String,
    /// The provider (module id).
    pub provider: String,
    /// The cron expression, as the provider writes it (CloudNativePG's has a seconds field).
    pub cron: String,
    /// The schedule is paused or suspended.
    pub paused: bool,
    /// What it covers in the project.
    pub targets: Vec<Target>,
    /// What else to know about the coverage (an i18n key), such as `velero.volumesNeedSnapshots`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Where it writes, such as `s3:https://s3.example.com/backups/shop`, when the provider says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// The S3 endpoint it writes to, when the provider names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// How many backups it keeps, by period (`last`, `hourly`, `daily`, `weekly`, `monthly`,
    /// `yearly`), when the provider counts them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub retention: BTreeMap<String, i64>,
    /// The object that runs it once, without `metadata`: for K8up, a `Backup` with the schedule's
    /// backup spec and backend.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub run_now: Option<Value>,
    /// The provider's object, when this schedule is one: a K8up, Velero or CloudNativePG
    /// schedule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectLink>,
    /// The fields of the object that do not read and that only a part of the row needs, such as
    /// the destination or the retention. What they decide is not known; the schedule still
    /// covers its targets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<ViewGap>,
    /// The fields of the object that do not read, so the schedule covers no target. A view that
    /// fails as a whole is one gap at the root path, and every other field is then empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<ViewGap>,
}

/// What one provider found for a project.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupProviderFindings)]
pub struct Findings {
    /// Its schedules that cover something of the project.
    pub schedules: Vec<Schedule>,
    /// Its runs that covered something of the project, newest first.
    pub runs: Vec<Run>,
}

/// One target's coverage across providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupCoverage)]
pub struct Coverage {
    /// The target.
    pub target: Target,
    /// The schedules covering it (`<provider>:<namespace>/<name>`), active ones only.
    pub scheduled_by: Vec<String>,
    /// Its latest run, by any provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run: Option<Run>,
    /// The schedules and runs that name it but do not read as their kind (`<provider>:<name>`).
    /// Neither answer above is then certain: the unreadable object may be a schedule or a later
    /// run of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<String>,
}

/// A project's targets in their documented order: its claims, its databases, then its
/// namespace.
#[must_use]
pub fn targets(namespace: &str, volumes: &[String], databases: &[Target]) -> Vec<Target> {
    let mut claims: Vec<Target> = volumes
        .iter()
        .map(|name| Target {
            kind: TargetKind::Volume,
            name: name.clone(),
        })
        .collect();
    claims.sort();
    claims
        .into_iter()
        .chain(databases.iter().cloned())
        .chain([Target {
            kind: TargetKind::Namespace,
            name: namespace.to_owned(),
        }])
        .collect()
}

/// Combines the providers' findings into one coverage row per target, in the order given.
#[must_use]
pub fn coverage(targets: &[Target], findings: &[Findings]) -> Vec<Coverage> {
    targets
        .iter()
        .map(|target| {
            let scheduled_by = findings
                .iter()
                .flat_map(|f| &f.schedules)
                .filter(|s| !s.paused && s.unreadable.is_empty() && s.targets.contains(target))
                .map(|s| format!("{}:{}", s.provider, s.name))
                .collect();
            let last_run = findings
                .iter()
                .flat_map(|f| &f.runs)
                .filter(|r| r.unreadable.is_empty() && r.targets.contains(target))
                .max_by(|a, b| a.time().cmp(&b.time()))
                .cloned();
            let unreadable = findings
                .iter()
                .flat_map(|f| {
                    let schedules = f
                        .schedules
                        .iter()
                        .filter(|s| {
                            !s.unreadable.is_empty()
                                && (s.targets.contains(target)
                                    || s.targets.is_empty() && target.kind == TargetKind::Database)
                        })
                        .map(|s| format!("{}:{}", s.provider, s.name));
                    let runs = f
                        .runs
                        .iter()
                        .filter(|r| {
                            !r.unreadable.is_empty()
                                && (r.targets.contains(target)
                                    || r.targets.is_empty() && target.kind == TargetKind::Database)
                        })
                        .map(|r| format!("{}:{}", r.provider, r.name));
                    schedules.chain(runs)
                })
                .collect();
            Coverage {
                target: target.clone(),
                scheduled_by,
                last_run,
                unreadable,
            }
        })
        .collect()
}

/// The gaps: volumes and databases no active schedule covers.
///
/// Rules `volume-without-backup` and `database-without-backup`. A target with an unreadable
/// schedule or run is not a gap: whether it is covered is not known.
#[must_use]
pub fn unscheduled(coverage: &[Coverage]) -> Vec<&Coverage> {
    coverage
        .iter()
        .filter(|c| {
            c.target.kind != TargetKind::Namespace
                && c.scheduled_by.is_empty()
                && c.unreadable.is_empty()
        })
        .collect()
}

/// Which backup providers could be read in the cluster, for choosing a gap's fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Installed {
    /// K8up's API is served and readable.
    pub k8up: bool,
    /// Velero's API is served and readable.
    pub velero: bool,
}

/// The id of the rule for volumes no schedule covers.
pub const VOLUME_WITHOUT_BACKUP: &str = "volume-without-backup";
/// The id of the rule for databases no schedule covers.
pub const DATABASE_WITHOUT_BACKUP: &str = "database-without-backup";

/// The rules `volume-without-backup` and `database-without-backup`: claims and databases no active
/// schedule covers ([`unscheduled`]).
///
/// A database is a warning, as its data cannot be rebuilt and its operator backs it up natively
/// [cnpg-backup]; a claim is advice, as many hold rebuildable data. Each fix ends in a plan: the
/// database's backups (`backups.scheduledBackup`), or for a claim its K8up backups when K8up is
/// installed (`backups.k8upSchedule`, on the page of the workload `owner` says mounts the claim)
/// [k8up-schedule], else Velero's (`backups.veleroSchedule`)
/// [velero-fs], else installing K8up.
///
/// [cnpg-backup]: https://cloudnative-pg.io/documentation/current/backup/
/// [k8up-schedule]: https://docs.k8up.io/k8up/references/schedule-specification.html
/// [velero-fs]: https://velero.io/docs/main/file-system-backup/
#[must_use]
pub fn gaps(
    coverage: &[Coverage],
    installed: Installed,
    owner: impl Fn(&str) -> Option<WorkloadRef>,
) -> Vec<Gap> {
    unscheduled(coverage)
        .into_iter()
        .map(|c| {
            let name = c.target.name.as_str();
            if c.target.kind == TargetKind::Database {
                Gap {
                    rule: DATABASE_WITHOUT_BACKUP.to_owned(),
                    severity: Severity::Warning,
                    subject: Origin::object("Cluster", name),
                    service: None,
                    message: Message::new("gap.databaseWithoutBackup").with("database", name),
                    fix: form_fix("backups.scheduledBackup", "database", name),
                    citations: vec![cite(
                        "CloudNativePG: Backup",
                        "https://cloudnative-pg.io/documentation/current/backup/",
                    )],
                }
            } else {
                let fix = volume_fix(name, owner(name).as_ref(), installed);
                Gap {
                    rule: VOLUME_WITHOUT_BACKUP.to_owned(),
                    severity: Severity::Advice,
                    subject: Origin::object("PersistentVolumeClaim", name),
                    service: None,
                    message: Message::new("gap.volumeWithoutBackup").with("claim", name),
                    fix,
                    citations: vec![
                        cite(
                            "K8up: Schedule",
                            "https://docs.k8up.io/k8up/references/schedule-specification.html",
                        ),
                        cite(
                            "Velero: File System Backup",
                            "https://velero.io/docs/main/file-system-backup/",
                        ),
                    ],
                }
            }
        })
        .collect()
}

fn cite(title: &str, url: &str) -> Citation {
    Citation {
        title: title.to_owned(),
        url: url.to_owned(),
    }
}

/// A fix that opens the form named `id`, which plans the change.
fn form_fix(id: &str, param: &str, value: &str) -> Fix {
    Fix::new(FixKind::Plan, id).with(param, value)
}

/// A claim's fix: its volume's K8up backups, on the page of the workload that mounts it, the
/// cluster's Velero schedule, or installing K8up.
fn volume_fix(claim: &str, owner: Option<&WorkloadRef>, installed: Installed) -> Fix {
    if installed.k8up {
        Fix {
            workload: owner.cloned(),
            ..form_fix("backups.k8upSchedule", "claim", claim)
        }
    } else if installed.velero {
        form_fix("backups.veleroSchedule", "claim", claim)
    } else {
        Fix::new(FixKind::Install, "k8up")
    }
}

/// Sorts runs newest first and keeps `limit` of them, and every unreadable one besides: what such
/// an object is, and whose, is not known, so no cut may hide it.
pub fn newest(runs: &mut Vec<Run>, limit: usize) {
    runs.sort_by(|a, b| b.time().cmp(&a.time()).then_with(|| a.name.cmp(&b.name)));
    let mut readable = 0;
    runs.retain(|r| {
        if !r.unreadable.is_empty() {
            return true;
        }
        readable += 1;
        readable <= limit
    });
}

#[cfg(test)]
mod tests {
    use zeabur_model::WorkloadKind;

    use super::*;

    #[test]
    fn the_newest_cut_never_hides_an_unreadable_run() {
        let run = |name: &str, unreadable: bool, day: i64| Run {
            name: name.to_owned(),
            provider: "p".to_owned(),
            targets: Vec::new(),
            outcome: Outcome::Succeeded,
            started_at: Some(Timestamp::from_second(day * 86_400).unwrap()),
            finished_at: None,
            message: None,
            restore_from: None,
            object: None,
            unreadable: if unreadable {
                vec![ViewGap::unread("", "p", &"bad")]
            } else {
                Vec::new()
            },
        };
        let mut runs: Vec<Run> = (1..=25)
            .map(|d| run(&format!("ok{d}"), false, d + 10))
            .collect();
        runs.push(run("odd", true, 1));
        newest(&mut runs, 20);
        assert_eq!(runs.iter().filter(|r| r.unreadable.is_empty()).count(), 20);
        assert!(runs.iter().any(|r| r.name == "odd"));
    }

    #[test]
    fn a_claims_k8up_fix_names_the_workload_that_mounts_it() {
        let coverage = [Coverage {
            target: Target {
                kind: TargetKind::Volume,
                name: "data-db-0".to_owned(),
            },
            scheduled_by: Vec::new(),
            last_run: None,
            unreadable: Vec::new(),
        }];
        let db = WorkloadRef {
            kind: WorkloadKind::StatefulSet,
            name: "db".to_owned(),
        };
        let k8up = Installed {
            k8up: true,
            velero: false,
        };
        let found = gaps(&coverage, k8up, |claim| {
            (claim == "data-db-0").then(|| db.clone())
        });
        assert_eq!(found[0].fix.id, "backups.k8upSchedule");
        assert_eq!(found[0].fix.workload, Some(db));
        let unowned = gaps(&coverage, k8up, |_| None);
        assert_eq!(unowned[0].fix.workload, None);
    }
}
