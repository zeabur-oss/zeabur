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

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_model::{
    Citation, Fix, Gap, GapRule, Message, ObjectReference, Severity, Status, WorkloadRef,
};

use crate::database_standing::{Standing, Timing, timing};
use crate::databases::Store;
use crate::merge_patch::Json;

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
    /// A database's engine. Databases of different engines may share a name, so the engine is
    /// part of which database this is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<crate::databases::Engine>,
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

/// Where a backup is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupLocation)]
pub struct Location {
    /// The bucket and folder, such as `s3://backups/shop`.
    pub destination: String,
    /// The S3 endpoint; absent for the default one of the provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

/// How a restore reaches the place of a backup, beyond its address, as the operator recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// The region in the arguments of a MariaDB backup Job.
    Region(String),
    /// `status.s3` of a MongoDB backup, with every setting of the storage.
    Storage(Json),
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
    /// When it started, else when its object was created.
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
    /// Where it is, for a backup of a database, from the object of the backup itself. A restore
    /// reads it there. When `restoreFrom` is absent, this is not where the database keeps its
    /// backups now, and its operator restores from that place only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    /// It is a finished backup of a database and nothing says where it is, so it cannot be
    /// restored. Said in the database's own list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub location_unknown: bool,
    /// What else its place needs. Not sent.
    #[serde(skip)]
    pub recorded: Option<Recorded>,
    /// The provider's object, when this run is one: a K8up, Velero or CloudNativePG `Backup`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectReference>,
    /// Why the object could not be read: `422 Invalid` when it does not match its definition.
    /// Every other field is then empty or unknown, and the run counts for no target and for no
    /// restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
}

/// When a backup started, else when its object was created.
///
/// The newest backup is the one that started last: it holds the most recent data a restore can
/// bring back. `velero backup get` lists backups in the same order.
#[must_use]
pub fn started_at(start: Option<Timestamp>, metadata: &ObjectMeta) -> Option<Timestamp> {
    start.or_else(|| metadata.creation_timestamp.as_ref().map(|t| t.0))
}

impl Run {
    /// The time it is sorted by: [`started_at`].
    #[must_use]
    pub const fn time(&self) -> Option<Timestamp> {
        self.started_at
    }

    /// Takes the restore away from a finished backup that does not say where it is.
    pub(crate) fn check_place(&mut self) {
        self.location_unknown = self.outcome == Outcome::Succeeded && self.location.is_none();
        if self.location_unknown {
            self.restore_from = None;
        }
    }

    /// [`Self::check_place`] for an operator that restores only from `kept_at`, where the database
    /// keeps its backups now: a backup elsewhere has no restore.
    ///
    /// Without `kept_at` a known place stands: there is nothing to compare it with.
    pub(crate) fn check_kept_at(&mut self, kept_at: Option<&Location>) {
        self.check_place();
        let elsewhere = self
            .location
            .as_ref()
            .zip(kept_at)
            .is_some_and(|(place, kept_at)| place != kept_at);
        if elsewhere {
            self.restore_from = None;
        }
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
    /// Runs before the schedule was created belong to an older schedule of the same name.
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
    /// Last start, including runs older than the ones shown.
    #[serde(skip)]
    pub last_run: Option<Timestamp>,
    /// The operator's time zone before a settings edit.
    #[serde(skip)]
    pub time_zone: Option<String>,
    /// The schedule is paused or suspended.
    pub paused: bool,
    /// What it covers in the project.
    pub targets: Vec<Target>,
    /// The one volume it backs up, when it was made for that volume alone: stopping it stops the
    /// backups of no other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_volume: Option<String>,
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
    /// The provider's object, when this schedule is one: a K8up, Velero or CloudNativePG
    /// schedule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectReference>,
    /// Why the object could not be read: `422 Invalid` when it does not match its definition.
    /// Every other field is then empty, and the schedule covers no target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
}

/// What one provider found for a project.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupProviderFindings)]
pub struct Findings {
    /// Its schedules that cover something of the project.
    pub schedules: Vec<Schedule>,
    /// Its runs that covered something of the project, all of them: [`coverage`] cuts them per
    /// target.
    pub runs: Vec<Run>,
    /// The volumes that a restore finds a backup of, and when the newest one was taken.
    #[serde(skip)]
    pub restorable: Vec<(Target, Timestamp)>,
    /// Its reads that failed: the targets they may hide a schedule or run of are unknown.
    #[serde(skip)]
    pub unread: Vec<Unread>,
    /// Its objects that read but do not say whether they hold a target. Its state is then unknown,
    /// unless an active schedule is known to cover it.
    #[serde(skip)]
    pub unclear: Vec<Unread>,
}

/// What of a provider could not be read or told, and the targets it may be a schedule or run of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    /// The provider (module id).
    pub provider: String,
    /// The targets; empty for every target the provider can back up ([`may_cover`]).
    pub targets: Vec<Target>,
    /// Why.
    pub error: Status,
}

impl Unread {
    /// A failed read of `provider`'s objects, which may cover any target it can back up.
    #[must_use]
    pub fn of(provider: &str, error: Status) -> Self {
        Self {
            provider: provider.to_owned(),
            targets: Vec::new(),
            error,
        }
    }

    fn hides(&self, target: &Target) -> bool {
        if self.targets.is_empty() {
            may_cover(&self.provider, target)
        } else {
            self.targets.contains(target)
        }
    }
}

/// Whether `provider` can back up `target`: K8up a claim, Velero a claim or the namespace, and a
/// database operator a database of its engine.
#[must_use]
pub fn may_cover(provider: &str, target: &Target) -> bool {
    match target.kind {
        TargetKind::Volume => {
            provider == crate::k8up::MODULE.id || provider == crate::velero::MODULE.id
        }
        TargetKind::Namespace => provider == crate::velero::MODULE.id,
        TargetKind::Database => of_engine(provider, target),
    }
}

/// How a target's backups stand, worked out once so every screen shows the same answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupState)]
pub enum CoverageState {
    /// The newest finished backup succeeded, and a schedule covers it.
    Ok,
    /// The newest finished backup failed or partly failed, or a database schedule missed its runs.
    Failing,
    /// A schedule covers it, and no backup of it has finished yet.
    Waiting,
    /// No active schedule covers it.
    Unscheduled,
    /// A schedule or backup that names it does not read as its kind, or the provider's object
    /// says nothing Zeabur can read.
    Unknown,
}

/// One target's coverage across providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupCoverage)]
pub struct Coverage {
    /// The target.
    pub target: Target,
    /// How its backups stand.
    pub state: CoverageState,
    /// How a database's backups stand, as `backups.standing` of
    /// `GET /projects/{project}/databases`. Absent for a claim and the namespace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing: Option<Standing>,
    /// Where a database's backups go, as `backups.store` there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store: Option<Store>,
    /// The schedules covering it (`<provider>:<namespace>/<name>`), active ones only.
    pub scheduled_by: Vec<String>,
    /// The newest time it can be restored to on its own: for a claim, when its newest K8up
    /// snapshot was taken, in the storage its K8up schedule names now, its own one or the one that
    /// selects its label; for the namespace, when its newest succeeded Velero backup ended. Absent
    /// without one, and for a database, whose standing says it. When `state` is `unknown`, there
    /// may be one that could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restorable_to: Option<Timestamp>,
    /// Its own backups by any provider, newest first: [`POINTS`] readable ones at most, and
    /// every unreadable one that names it.
    pub points: Vec<Run>,
    /// A provider reported a successful backup, possibly older than `points`. A partial run alone
    /// cannot confirm this target.
    pub backed_up: bool,
    /// Whether the latest complete project backup requested files from this volume.
    /// Absent without a project restore point, or for a different kind of target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_copy: Option<bool>,
    /// Why the schedules and runs that name it could not be read, or do not say whether they hold
    /// it. `state` is then `unknown`: such an object may be a schedule or a later run of it.
    pub errors: Vec<Status>,
}

/// How many readable backups a target lists.
pub const POINTS: usize = 10;

impl Coverage {
    /// Its newest finished or running backup that reads.
    #[must_use]
    pub fn last(&self) -> Option<&Run> {
        self.points.iter().find(|r| r.error.is_none())
    }
}

/// How a target stands: an unreadable object first, as it may hide a later failure; then a
/// failed newest finished backup, which matters whether or not a schedule still covers it; then
/// no schedule; then the newest finished backup.
fn state(
    scheduled: bool,
    points: &[Run],
    unreadable: bool,
    timing: Option<Timing<'_>>,
) -> CoverageState {
    if unreadable {
        return CoverageState::Unknown;
    }
    if matches!(timing, Some(Timing::Missed(..))) {
        return CoverageState::Failing;
    }
    let finished = points
        .iter()
        .filter(|r| r.error.is_none() && r.outcome != Outcome::Running)
        .max_by(|a, b| a.time().cmp(&b.time()).then_with(|| b.name.cmp(&a.name)));
    match finished.map(|r| r.outcome) {
        Some(Outcome::Failed | Outcome::PartiallyFailed) => CoverageState::Failing,
        _ if !scheduled => CoverageState::Unscheduled,
        Some(Outcome::Succeeded) if timing == Some(Timing::Unknown) => CoverageState::Unknown,
        Some(Outcome::Succeeded) => CoverageState::Ok,
        Some(Outcome::Unknown) => CoverageState::Unknown,
        Some(Outcome::Running) | None => CoverageState::Waiting,
    }
}

/// Pick the project restore point before truncating the history.
fn project_point(findings: &[Findings]) -> Option<(Timestamp, &Run)> {
    findings
        .iter()
        .flat_map(|f| &f.runs)
        .filter(|r| {
            r.provider == crate::velero::MODULE.id
                && r.error.is_none()
                && r.outcome == Outcome::Succeeded
                && r.targets.iter().any(|t| t.kind == TargetKind::Namespace)
        })
        .filter_map(|r| Some((r.finished_at.or(r.started_at)?, r)))
        .max_by_key(|(at, _)| *at)
}

fn restorable_to(
    target: &Target,
    findings: &[Findings],
    project: Option<(Timestamp, &Run)>,
) -> Option<Timestamp> {
    match target.kind {
        TargetKind::Volume => findings
            .iter()
            .flat_map(|f| &f.restorable)
            .filter(|(volume, _)| volume == target)
            .map(|(_, at)| *at)
            .max(),
        TargetKind::Namespace => project
            .filter(|(_, run)| run.targets.contains(target))
            .map(|(at, _)| at),
        TargetKind::Database => None,
    }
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
            engine: None,
        })
        .collect();
    claims.sort();
    claims
        .into_iter()
        .chain(databases.iter().cloned())
        .chain([Target {
            kind: TargetKind::Namespace,
            name: namespace.to_owned(),
            engine: None,
        }])
        .collect()
}

/// Whether `target` is a database of the engine `provider` runs, for an object of that provider
/// that does not say which database it is of.
fn of_engine(provider: &str, target: &Target) -> bool {
    target.kind == TargetKind::Database
        && crate::databases::PROVIDERS
            .iter()
            .any(|p| p.module.id == provider && Some(p.engine) == target.engine)
}

/// Combines the providers' findings into one coverage row per target, in the order given.
#[must_use]
pub fn coverage(now: Timestamp, targets: &[Target], findings: &[Findings]) -> Vec<Coverage> {
    let project = project_point(findings);
    targets
        .iter()
        .map(|target| {
            let active = findings
                .iter()
                .flat_map(|f| &f.schedules)
                .filter(|s| !s.paused && s.error.is_none() && s.targets.contains(target));
            let timing = if target.kind == TargetKind::Database {
                active.clone().map(|s| timing(s, now)).min()
            } else {
                None
            };
            let scheduled_by = active
                .map(|s| format!("{}:{}", s.provider, s.name))
                .collect::<Vec<_>>();
            let mut points: Vec<Run> = findings
                .iter()
                .flat_map(|f| &f.runs)
                .filter(|r| r.targets.contains(target))
                .cloned()
                .collect();
            let errors = findings
                .iter()
                .flat_map(|f| {
                    let schedules = f
                        .schedules
                        .iter()
                        .filter(|s| {
                            s.error.is_some()
                                && (s.targets.contains(target)
                                    || s.targets.is_empty() && of_engine(&s.provider, target))
                        })
                        .filter_map(|s| s.error.clone());
                    let runs = f
                        .runs
                        .iter()
                        .filter(|r| {
                            r.error.is_some()
                                && (r.targets.contains(target)
                                    || r.targets.is_empty() && of_engine(&r.provider, target))
                        })
                        .filter_map(|r| r.error.clone());
                    let unread = f
                        .unread
                        .iter()
                        .filter(|u| u.hides(target))
                        .map(|u| u.error.clone());
                    let unclear = f
                        .unclear
                        .iter()
                        .filter(|u| scheduled_by.is_empty() && u.hides(target))
                        .map(|u| u.error.clone());
                    schedules.chain(runs).chain(unread).chain(unclear)
                })
                // An object that names no database is read once for each.
                .fold(Vec::new(), |mut errors, error| {
                    if !errors.contains(&error) {
                        errors.push(error);
                    }
                    errors
                });
            let state = state(
                !scheduled_by.is_empty(),
                &points,
                !errors.is_empty(),
                timing,
            );
            let restorable_to = restorable_to(target, findings, project);
            let backed_up = points
                .iter()
                .any(|run| run.error.is_none() && run.outcome == Outcome::Succeeded);
            newest(&mut points, POINTS);
            Coverage {
                target: target.clone(),
                state,
                standing: None,
                store: None,
                scheduled_by,
                restorable_to,
                points,
                backed_up,
                project_copy: project
                    .filter(|_| target.kind == TargetKind::Volume)
                    .map(|(_, run)| run.targets.contains(target)),
                errors,
            }
        })
        .collect()
}

/// The gaps: volumes and databases no active schedule covers.
///
/// Rules `volume-without-backup` and `database-without-backup`. A target with an unreadable
/// schedule or run is not a gap: whether it is covered is not known. The database rule is
/// CloudNativePG's: a database of another engine has a state but no gap.
#[must_use]
pub fn unscheduled(coverage: &[Coverage]) -> Vec<&Coverage> {
    coverage
        .iter()
        .filter(|c| {
            c.target.kind != TargetKind::Namespace
                && c.target
                    .engine
                    .is_none_or(|e| e == crate::databases::Engine::Postgresql)
                && c.scheduled_by.is_empty()
                && c.errors.is_empty()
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

/// The rules `volume-without-backup` and `database-without-backup`: claims and databases no active
/// schedule covers ([`unscheduled`]).
///
/// A database is a warning, as its data cannot be rebuilt and its operator backs it up natively
/// [cnpg-backup]; a claim is advice, as many hold rebuildable data. Each fix ends in a plan: the
/// database's backups, or for a claim its K8up backups when K8up is installed (on the page of the
/// workload `owner` says mounts the claim) [k8up-schedule], else Velero's [velero-fs], else
/// installing K8up.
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
                    rule: GapRule::DatabaseWithoutBackup,
                    severity: Severity::Warning,
                    subject: ObjectReference::object("Cluster", name),
                    service: None,
                    message: Message::new("gap.databaseWithoutBackup").with("database", name),
                    fix: Fix::BackUpDatabase {
                        database: name.to_owned(),
                    },
                    citations: vec![cite(
                        "CloudNativePG: Backup",
                        "https://cloudnative-pg.io/documentation/current/backup/",
                    )],
                }
            } else {
                let fix = volume_fix(name, owner(name), installed);
                Gap {
                    rule: GapRule::VolumeWithoutBackup,
                    severity: Severity::Advice,
                    subject: ObjectReference::object("PersistentVolumeClaim", name),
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

/// A claim's fix: its volume's K8up backups, on the page of the workload that mounts it, the
/// cluster's Velero schedule, or installing K8up.
fn volume_fix(claim: &str, owner: Option<WorkloadRef>, installed: Installed) -> Fix {
    if installed.k8up {
        Fix::BackUpVolume {
            claim: claim.to_owned(),
            workload: owner,
        }
    } else if installed.velero {
        Fix::BackUpCluster
    } else {
        Fix::InstallComponent {
            component: "k8up".to_owned(),
        }
    }
}

/// Sorts runs newest first and keeps `limit` of them, and every unreadable one besides: what such
/// an object is, and whose, is not known, so no cut may hide it.
pub fn newest(runs: &mut Vec<Run>, limit: usize) {
    runs.sort_by(|a, b| b.time().cmp(&a.time()).then_with(|| a.name.cmp(&b.name)));
    let mut readable = 0;
    runs.retain(|r| {
        if r.error.is_some() {
            return true;
        }
        readable += 1;
        readable <= limit
    });
}

/// Sorts a database's runs newest first and keeps each stored backup, so a person can restore
/// it, and the newest `limit` of the others.
pub fn stored_and_newest(runs: &mut Vec<Run>, limit: usize) {
    let (mut stored, mut others): (Vec<_>, Vec<_>) = runs.drain(..).partition(Run::stored);
    newest(&mut others, limit);
    stored.append(&mut others);
    let all = stored.len();
    newest(&mut stored, all);
    *runs = stored;
}

/// Whether an object of `group` and `kind` is a backup tool's schedule or run.
///
/// These are K8up's `Schedule` and the `Backup`, `Prune`, `Check`, `Archive` and `Restore` runs
/// it makes [k8up-api], and mariadb-operator's `Backup` and `Restore`. Each runs its work in Jobs
/// it controls; they belong with what they back up, not in the list of services.
///
/// [k8up-api]: https://docs.k8up.io/k8up/2.13/references/api-reference.html
#[must_use]
pub fn is_backup_kind(group: &str, kind: &str) -> bool {
    let k8up = [
        crate::k8up::SCHEDULES.kind,
        crate::k8up::BACKUPS.kind,
        "Prune",
        "Check",
        "Archive",
        crate::k8up::RESTORES.kind,
    ];
    let mariadb = [
        crate::mariadb_operator::BACKUPS.kind,
        crate::mariadb_operator::RESTORES.kind,
    ];
    (group == crate::k8up::SCHEDULES.group && k8up.contains(&kind))
        || (group == crate::mariadb_operator::BACKUPS.group && mariadb.contains(&kind))
}

#[cfg(test)]
mod tests {
    use zeabur_model::WorkloadKind;

    use super::*;

    #[test]
    fn k8up_and_mariadb_backups_are_backup_kinds_and_their_databases_are_not() {
        assert!(is_backup_kind("k8up.io", "Schedule"));
        assert!(is_backup_kind("k8up.io", "Prune"));
        assert!(is_backup_kind("k8s.mariadb.com", "Backup"));
        assert!(!is_backup_kind("k8s.mariadb.com", "MariaDB"));
        assert!(!is_backup_kind("velero.io", "Pod"));
        assert!(!is_backup_kind("batch", "Job"));
    }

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
            location: None,
            location_unknown: false,
            recorded: None,
            object: None,
            error: unreadable.then(|| bad(name)),
        };
        let mut runs: Vec<Run> = (1..=25)
            .map(|d| run(&format!("ok{d}"), false, d + 10))
            .collect();
        runs.push(run("odd", true, 1));
        newest(&mut runs, 20);
        assert_eq!(runs.iter().filter(|r| r.error.is_none()).count(), 20);
        assert!(runs.iter().any(|r| r.name == "odd"));
    }

    #[test]
    fn a_stored_backup_stays_however_many_runs_follow() {
        let run = |day: i64, outcome: Outcome| Run {
            error: None,
            name: format!("run{day}"),
            provider: "mariadb-operator".to_owned(),
            targets: vec![],
            outcome,
            started_at: Timestamp::from_second(day * 86_400).ok(),
            finished_at: None,
            message: None,
            restore_from: None,
            location: None,
            location_unknown: false,
            recorded: None,
            object: None,
        };
        let mut runs: Vec<Run> = (1..=30)
            .map(|day| run(day, Outcome::Succeeded))
            .chain((31..=60).map(|day| run(day, Outcome::Failed)))
            .collect();
        stored_and_newest(&mut runs, 20);
        assert_eq!(runs.first().unwrap().name, "run60");
        assert_eq!(runs.last().unwrap().name, "run1");
        assert_eq!(
            runs.iter().filter(|r| r.outcome == Outcome::Failed).count(),
            20
        );
        assert_eq!(
            runs.iter()
                .filter(|r| r.outcome == Outcome::Succeeded)
                .count(),
            30
        );
    }

    fn bad(name: &str) -> Status {
        Status::invalid_field("k8up.io/v1", "Backup", name, "", &"invalid type")
    }

    fn volume(name: &str) -> Target {
        Target {
            kind: TargetKind::Volume,
            name: name.to_owned(),
            engine: None,
        }
    }

    fn run_of(target: &Target, name: &str, outcome: Outcome, day: i64) -> Run {
        Run {
            name: name.to_owned(),
            provider: "k8up".to_owned(),
            targets: vec![target.clone()],
            outcome,
            started_at: Some(Timestamp::from_second(day * 86_400).unwrap()),
            finished_at: None,
            message: None,
            restore_from: None,
            location: None,
            location_unknown: false,
            recorded: None,
            object: None,
            error: None,
        }
    }

    fn scheduled(target: &Target) -> Schedule {
        Schedule {
            name: "shop/daily".to_owned(),
            provider: "k8up".to_owned(),
            cron: "0 3 * * *".to_owned(),
            targets: vec![target.clone()],
            ..Schedule::default()
        }
    }

    fn state_of(target: &Target, schedules: Vec<Schedule>, runs: Vec<Run>) -> CoverageState {
        coverage(
            Timestamp::UNIX_EPOCH,
            std::slice::from_ref(target),
            &[Findings {
                schedules,
                runs,
                ..Findings::default()
            }],
        )[0]
        .state
    }

    #[test]
    fn a_volume_is_restorable_to_what_its_provider_finds_and_a_run_alone_is_not_enough() {
        let data = volume("data");
        let ok = run_of(&data, "ok", Outcome::Succeeded, 3);
        let restorable = |restorable: Vec<(Target, Timestamp)>| {
            let found = Findings {
                schedules: vec![scheduled(&data)],
                restorable,
                runs: vec![ok.clone()],
                ..Findings::default()
            };
            coverage(Timestamp::UNIX_EPOCH, std::slice::from_ref(&data), &[found])[0].restorable_to
        };
        assert_eq!(restorable(Vec::new()), None);
        let at = Timestamp::UNIX_EPOCH;
        assert_eq!(restorable(vec![(data.clone(), at)]), Some(at));
    }

    #[test]
    fn a_failed_newest_backup_fails_the_target_despite_an_older_success() {
        let data = volume("data");
        let runs = vec![
            run_of(&data, "old", Outcome::Succeeded, 1),
            run_of(&data, "new", Outcome::Failed, 2),
        ];
        assert_eq!(
            state_of(&data, vec![scheduled(&data)], runs),
            CoverageState::Failing
        );
    }

    #[test]
    fn a_running_backup_leaves_the_state_to_the_newest_finished_one() {
        let data = volume("data");
        let ok = vec![
            run_of(&data, "done", Outcome::Succeeded, 1),
            run_of(&data, "now", Outcome::Running, 2),
        ];
        assert_eq!(
            state_of(&data, vec![scheduled(&data)], ok),
            CoverageState::Ok
        );
        let first = vec![run_of(&data, "now", Outcome::Running, 2)];
        assert_eq!(
            state_of(&data, vec![scheduled(&data)], first),
            CoverageState::Waiting
        );
    }

    #[test]
    fn an_old_success_without_a_schedule_is_unscheduled() {
        let data = volume("data");
        let runs = vec![run_of(&data, "old", Outcome::Succeeded, 1)];
        assert_eq!(
            state_of(&data, Vec::new(), runs),
            CoverageState::Unscheduled
        );
    }

    #[test]
    fn an_unreadable_schedule_makes_the_state_unknown() {
        let data = volume("data");
        let broken = Schedule {
            error: Some(bad("shop/daily")),
            ..scheduled(&data)
        };
        let runs = vec![run_of(&data, "new", Outcome::Failed, 2)];
        assert_eq!(state_of(&data, vec![broken], runs), CoverageState::Unknown);
    }

    #[test]
    fn an_unreadable_backup_stays_in_its_targets_points() {
        let data = volume("data");
        let mut odd = run_of(&data, "odd", Outcome::Unknown, 1);
        odd.error = Some(bad("odd"));
        let covered = coverage(
            Timestamp::UNIX_EPOCH,
            std::slice::from_ref(&data),
            &[Findings {
                schedules: Vec::new(),
                runs: vec![odd.clone()],
                ..Findings::default()
            }],
        );
        assert_eq!(covered[0].points, vec![odd]);
        assert_eq!(covered[0].state, CoverageState::Unknown);
    }

    #[test]
    fn many_running_backups_leave_the_state_to_the_newest_finished_one() {
        let data = volume("data");
        let mut runs: Vec<Run> = (2..=12)
            .map(|day| run_of(&data, &format!("run-{day}"), Outcome::Running, day))
            .collect();
        runs.push(run_of(&data, "failed", Outcome::Failed, 1));
        assert_eq!(state_of(&data, Vec::new(), runs), CoverageState::Failing);
    }

    #[test]
    fn a_target_lists_only_its_own_backups() {
        let data = volume("data");
        let logs = volume("logs");
        let namespace = Target {
            kind: TargetKind::Namespace,
            name: "shop".to_owned(),
            engine: None,
        };
        let runs = vec![
            run_of(&data, "data-1", Outcome::Succeeded, 1),
            run_of(&logs, "logs-1", Outcome::Failed, 2),
            run_of(&namespace, "velero-1", Outcome::Succeeded, 3),
        ];
        let found = coverage(
            Timestamp::UNIX_EPOCH,
            &[data.clone(), logs, namespace],
            &[Findings {
                schedules: vec![scheduled(&data)],
                runs,
                ..Findings::default()
            }],
        );
        let names: Vec<&str> = found[0].points.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["data-1"]);
        assert_eq!(found[0].state, CoverageState::Ok);
    }

    #[test]
    fn a_refused_provider_makes_only_the_targets_it_can_back_up_unknown() {
        let data = volume("data");
        let namespace = Target {
            kind: TargetKind::Namespace,
            name: "shop".to_owned(),
            engine: None,
        };
        let database = Target {
            kind: TargetKind::Database,
            name: "orders".to_owned(),
            engine: Some(crate::databases::Engine::Postgresql),
        };
        let refusal = Status::forbidden("k8up.io", "schedules", "schedules is forbidden");
        let velero = Findings {
            schedules: vec![Schedule {
                provider: crate::velero::MODULE.id.to_owned(),
                ..scheduled(&namespace)
            }],
            runs: vec![run_of(&namespace, "nightly", Outcome::Succeeded, 1)],
            ..Findings::default()
        };
        let k8up = Findings {
            unread: vec![Unread::of(crate::k8up::MODULE.id, refusal.clone())],
            ..Findings::default()
        };
        let rows = coverage(
            Timestamp::UNIX_EPOCH,
            &[data, namespace, database],
            &[velero, k8up],
        );
        let states: Vec<_> = rows.iter().map(|c| (c.state, c.errors.clone())).collect();
        assert_eq!(
            states,
            [
                (CoverageState::Unknown, vec![refusal]),
                (CoverageState::Ok, Vec::new()),
                (CoverageState::Unscheduled, Vec::new()),
            ]
        );
        assert_eq!(unscheduled(&rows).len(), 1);
    }

    #[test]
    fn an_unreadable_object_with_no_database_is_unknown_only_for_its_own_engine() {
        use crate::databases::Engine;
        let database = |engine| Target {
            kind: TargetKind::Database,
            name: "orders".to_owned(),
            engine: Some(engine),
        };
        let findings = Findings {
            schedules: vec![Schedule {
                name: "lost".to_owned(),
                provider: crate::cloudnative_pg::MODULE.id.to_owned(),
                error: Some(bad("lost")),
                ..Schedule::default()
            }],
            runs: Vec::new(),
            ..Findings::default()
        };
        let rows = coverage(
            Timestamp::UNIX_EPOCH,
            &[database(Engine::Postgresql), database(Engine::Mysql)],
            &[findings],
        );
        assert_eq!(rows[0].state, CoverageState::Unknown);
        assert_eq!(rows[1].state, CoverageState::Unscheduled);
    }

    #[test]
    fn an_earlier_project_backup_keeps_its_file_scope_after_the_history_is_shortened() {
        let targets = targets("shop", &["data".to_owned()], &[]);
        let mut saved = run_of(&targets[1], "saved", Outcome::Succeeded, 1);
        saved.provider = crate::velero::MODULE.id.to_owned();
        saved.targets.push(targets[0].clone());
        let mut runs = vec![saved];
        runs.extend((2..40).map(|day| Run {
            provider: crate::velero::MODULE.id.to_owned(),
            ..run_of(&targets[1], "later", Outcome::PartiallyFailed, day)
        }));
        let rows = coverage(
            Timestamp::UNIX_EPOCH,
            &targets,
            &[Findings {
                runs,
                ..Findings::default()
            }],
        );
        assert_eq!(rows[0].project_copy, Some(true));
        assert_eq!(rows[1].restorable_to, Timestamp::from_second(86_400).ok());
    }

    #[test]
    fn a_good_backup_older_than_the_runs_listed_still_counts() {
        let data = volume("data");
        let mut runs: Vec<Run> = (2..40)
            .map(|day| run_of(&data, "no", Outcome::Failed, day))
            .collect();
        let of = |runs: Vec<Run>| {
            let findings = Findings {
                runs,
                ..Findings::default()
            };
            coverage(
                Timestamp::UNIX_EPOCH,
                std::slice::from_ref(&data),
                &[findings],
            )[0]
            .backed_up
        };
        assert!(!of(runs.clone()));
        runs.push(run_of(&data, "ok", Outcome::Succeeded, 1));
        assert!(of(runs));
    }

    #[test]
    fn a_claims_k8up_fix_names_the_workload_that_mounts_it() {
        let coverage = [Coverage {
            target: Target {
                kind: TargetKind::Volume,
                name: "data-db-0".to_owned(),
                engine: None,
            },
            state: CoverageState::Unscheduled,
            standing: None,
            store: None,
            scheduled_by: Vec::new(),
            restorable_to: None,
            points: Vec::new(),
            backed_up: false,
            project_copy: None,
            errors: Vec::new(),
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
        let back_up = |claim: &str, workload| Fix::BackUpVolume {
            claim: claim.to_owned(),
            workload,
        };
        assert_eq!(found[0].fix, back_up("data-db-0", Some(db)));
        let unowned = gaps(&coverage, k8up, |_| None);
        assert_eq!(unowned[0].fix, back_up("data-db-0", None));
    }
}
