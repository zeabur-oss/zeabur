//! K8up: file-level backups of a namespace's PersistentVolumeClaims with restic, from its
//! `Schedule` and `Backup` objects [k8up-api].
//!
//! # Which claims a backup covers
//!
//! K8up backs up the claims of the namespace the `Schedule` or `Backup` lives in [k8up-rwo]:
//!
//! - only a claim annotated `k8up.io/backup: "true"`, as the catalogue installs K8up with
//!   `skipWithoutAnnotation: true` [k8up-annotations]. The operator's setting is in its own
//!   namespace, which a project's members cannot read;
//! - with `labelSelectors`, only claims matching one of them [k8up-api].
//!
//! # How a run went
//!
//! From the `Backup`'s conditions [k8up-status]: `Completed` with reason `Succeeded` or `Failed`;
//! `Progressing` while it runs. The finish time is the `Completed` condition's transition time.
//!
//! # Restoring a volume
//!
//! K8up lists the restic snapshots of each repository it backs up to as `Snapshot` objects in
//! the namespace: the restic ID, the time, the paths and the repository [k8up-api]. A claim's
//! files are at `/data/<claim>` [k8up-rwo], and only snapshots taken with the namespace as the
//! restic host are listed [k8up-snapshots].
//!
//! A `Restore` runs one snapshot with the backup's backend [k8up-restore], into a claim
//! (`restoreMethod.folder.claimName`). The snapshot's path is trimmed, so the files land at the
//! claim's root. restic keeps files the snapshot does not have unless the `Restore` sets
//! `delete: true`, which passes `--delete` [restic-restore]. K8up 2.16 does not check restic's exit
//! status here, so a restore that failed can still report `Completed` [k8up-folder-restore]; read
//! restic's summary and errors from the Job's log.
//!
//! # Stored backups
//!
//! A backup run syncs the `Snapshot` objects of its repository with the repository's snapshots:
//! it adds new ones and deletes those no longer there. The objects have no owner, so they stay
//! when the `Schedule` or the `Backup` goes [k8up-snapshots]. The repository is
//! `s3:<endpoint>/<bucket>` for an S3 backend [k8up-backend]. They are the claims' backups that a
//! store holds, whether or not a schedule still runs.
//!
//! [k8up-api]: https://docs.k8up.io/k8up/2.13/references/api-reference.html
//! [k8up-backend]: https://github.com/k8up-io/k8up/blob/v2.16.1/api/v1/backend.go
//! [k8up-snapshots]: https://github.com/k8up-io/k8up/blob/v2.16.1/restic/kubernetes/snapshots.go
//! [k8up-restore]: https://docs.k8up.io/k8up/2.16/how-tos/restore.html
//! [restic-restore]: https://restic.readthedocs.io/en/stable/050_restore.html
//! [k8up-folder-restore]: https://github.com/k8up-io/k8up/blob/v2.16.1/restic/cli/restore.go#L196
//! [k8up-rwo]: https://docs.k8up.io/k8up/2.13/explanations/rwo.html
//! [k8up-annotations]: https://docs.k8up.io/k8up/2.13/references/annotations.html
//! [k8up-status]: https://docs.k8up.io/k8up/2.13/references/status.html

pub mod crd;

use std::collections::BTreeMap;

use k8s_openapi::Resource as _;
use k8s_openapi::api::core::v1::{LocalObjectReference, PersistentVolumeClaim, PodSecurityContext};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta, OwnerReference};
use k8s_openapi::jiff::Timestamp;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use serde_json::Value;
use zeabur_kube::{DynamicObject, Listed};
use zeabur_model::Status;
use zeabur_model::adapters::selector::matches;
use zeabur_model::kernel::names::REPLICAS;

use self::crd::{
    Backend, Backup, BackupSpec, Condition, ConditionStatus, ConditionType, FolderRestore, Reason,
    Restore, RestoreMethod, RestoreSpec, RunStatus, Schedule as K8upSchedule, Snapshot,
};
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, Unread};
use crate::{Module, NotReadable, Read, filled, try_parsed};

/// The module.
pub static MODULE: Module = Module {
    id: "k8up",
    component: Some("k8up"),
    capability: "volume-backup",
    reads: &[SCHEDULES, BACKUPS],
    http: &[],
};

/// `k8up.io/v1` `Schedule`, in the project's namespace.
pub const SCHEDULES: Read = Read {
    group: "k8up.io",
    version: "v1",
    resource: "schedules",
    kind: "Schedule",
};

/// `k8up.io/v1` `Backup`, in the project's namespace.
pub const BACKUPS: Read = Read {
    group: "k8up.io",
    version: "v1",
    resource: "backups",
    kind: "Backup",
};

/// `k8up.io/v1` `PodConfig`, in the project's namespace.
pub const POD_CONFIGS: Read = Read {
    group: "k8up.io",
    version: "v1",
    resource: "podconfigs",
    kind: "PodConfig",
};

/// `k8up.io/v1` `Snapshot`, in the project's namespace.
pub const SNAPSHOTS: Read = Read {
    group: "k8up.io",
    version: "v1",
    resource: "snapshots",
    kind: "Snapshot",
};

/// `k8up.io/v1` `Restore`, in the project's namespace.
pub const RESTORES: Read = Read {
    group: "k8up.io",
    version: "v1",
    resource: "restores",
    kind: "Restore",
};

/// The label a volume's `Schedule` selects its claim by, and that Zeabur puts on each `Restore`
/// of the claim's backups.
pub const VOLUME_LABEL: &str = "zeabur.com/backup-volume";

/// The annotation that names, on a claim, the repository that its backups were last set up to go
/// to, as restic names it. Its keys are still there when the `Schedule` is not.
pub const REPOSITORY_ANNOTATION: &str = "zeabur.com/backup-repository";

/// The annotation that selects a claim (`"true"`).
pub const BACKUP_ANNOTATION: &str = "k8up.io/backup";

/// A claim of the project, as K8up's selection reads it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Volume {
    /// Its name.
    pub name: String,
    /// Its labels.
    pub labels: BTreeMap<String, String>,
    /// Its annotations.
    pub annotations: BTreeMap<String, String>,
    /// When it was made. What K8up took before is of an earlier claim with its name: restic finds
    /// a claim's files by the path `/data/<claim>`.
    pub created_at: Option<Timestamp>,
}

impl Volume {
    /// Whether the claim was there at `time`; one whose times are not known counts as there.
    fn was_there(&self, time: Option<Timestamp>) -> bool {
        existed(self.created_at, time)
    }
}

/// Whether a claim made at `created_at` was there at `time`, when both are known.
fn existed(created_at: Option<Timestamp>, time: Option<Timestamp>) -> bool {
    created_at.zip(time).is_none_or(|(made, time)| made <= time)
}

/// The claims a backup with `selectors` covers, of those that were there `at` its start.
fn covered(selectors: &[LabelSelector], volumes: &[Volume], at: Option<Timestamp>) -> Vec<Target> {
    volumes
        .iter()
        .filter(|v| v.was_there(at))
        .filter(|v| v.annotations.get(BACKUP_ANNOTATION).map(String::as_str) == Some("true"))
        .filter(|v| selectors.is_empty() || selectors.iter().any(|s| matches(s, &v.labels)))
        .map(|v| Target {
            kind: TargetKind::Volume,
            name: v.name.clone(),
            engine: None,
        })
        .collect()
}

/// The label selectors of a `Schedule`'s backups.
fn schedule_selectors(schedule: &K8upSchedule) -> &[LabelSelector] {
    schedule
        .spec
        .backup
        .as_ref()
        .map_or(&[], |b| b.run.label_selectors.as_slice())
}

/// The claim that [`VOLUME_LABEL`] of `labels` names.
fn labelled_volume(labels: Option<&BTreeMap<String, String>>) -> Option<&str> {
    labels?.get(VOLUME_LABEL).map(String::as_str)
}

/// The one claim `schedule`'s backups select: their only selector is [`VOLUME_LABEL`] with the
/// claim's name.
fn only_volume(schedule: &K8upSchedule) -> Option<&str> {
    let [selector] = schedule_selectors(schedule) else {
        return None;
    };
    let labels = selector.match_labels.as_ref();
    let alone = labels.is_some_and(|l| l.len() == 1)
        && selector.match_expressions.iter().flatten().next().is_none();
    labelled_volume(labels).filter(|_| alone)
}

/// Whether `schedule` has a time for its backups; without one it runs none.
fn has_time(schedule: &K8upSchedule) -> bool {
    let backup = schedule.spec.backup.as_ref();
    backup.is_some_and(|b| filled(b.schedule.as_ref()).is_some())
}

/// The backend a `Schedule`'s backups use: the backup's own, else the schedule's.
fn backend(schedule: &K8upSchedule) -> Option<&Backend> {
    let spec = &schedule.spec;
    spec.backup
        .as_ref()
        .and_then(|b| b.run.backend.as_ref())
        .or(spec.backend.as_ref())
}

/// The S3 repository a `Schedule` writes to, as restic names it: `s3:<endpoint>/<bucket>`.
fn destination(schedule: &K8upSchedule) -> Option<String> {
    repository(backend(schedule)?)
}

/// The S3 repository of `backend`, as restic names it.
fn repository(backend: &Backend) -> Option<String> {
    let (endpoint, bucket) = s3(backend)?;
    Some(s3_repository(endpoint, bucket))
}

/// The repository in `bucket`, a bucket and folder, of `endpoint`, as restic names it.
#[must_use]
pub fn s3_repository(endpoint: &str, bucket: &str) -> String {
    format!("s3:{}/{bucket}", endpoint.trim_end_matches('/'))
}

/// The endpoint and the bucket with its folder of `repository`, when it is S3: `repository()` the
/// other way round.
#[must_use]
pub fn s3_location(repository: &str) -> Option<(&str, &str)> {
    let url = repository.strip_prefix("s3:")?;
    let host = url.find("://").map_or(0, |at| at + "://".len());
    let end = host + url.get(host..)?.find('/')?;
    let (endpoint, bucket) = (url.get(..end)?, url.get(end + 1..)?);
    (end > host && !bucket.is_empty()).then_some((endpoint, bucket))
}

/// The endpoint and bucket of `backend`, when it is S3.
fn s3(backend: &Backend) -> Option<(&str, &str)> {
    let s3 = backend.s3.as_ref()?;
    Some((s3.endpoint.as_deref()?, s3.bucket.as_deref()?))
}

/// The prune's `keepLast`, `keepDaily`, … as `last`, `daily`, ….
fn retention(schedule: &K8upSchedule) -> BTreeMap<String, i64> {
    let Some(retention) = schedule
        .spec
        .prune
        .as_ref()
        .and_then(|p| p.retention.as_ref())
    else {
        return BTreeMap::new();
    };
    [
        ("last", retention.keep_last),
        ("hourly", retention.keep_hourly),
        ("daily", retention.keep_daily),
        ("weekly", retention.keep_weekly),
        ("monthly", retention.keep_monthly),
        ("yearly", retention.keep_yearly),
    ]
    .into_iter()
    .filter_map(|(period, count)| Some((period.to_owned(), count?)))
    .collect()
}

/// Where a `Backup` or a `Restore` finds the repository, and what its pods run as.
#[derive(Debug, Clone, PartialEq)]
pub struct JobSettings {
    /// The repository and its keys.
    pub backend: Option<Backend>,
    /// The pods' security context.
    pub pod_security_context: Option<PodSecurityContext>,
    /// The `PodConfig` of the pods.
    pub pod_config_ref: Option<LocalObjectReference>,
}

impl JobSettings {
    /// Those of `schedule`'s backups, else the schedule's own.
    #[must_use]
    pub fn of(schedule: &K8upSchedule) -> Self {
        let spec = &schedule.spec;
        let own = spec.backup.as_ref().map(|b| &b.run);
        Self {
            backend: backend(schedule).cloned(),
            pod_security_context: own
                .and_then(|b| b.pod_security_context.as_ref())
                .or(spec.pod_security_context.as_ref())
                .cloned(),
            pod_config_ref: own
                .and_then(|b| b.pod_config_ref.as_ref())
                .or(spec.pod_config_ref.as_ref())
                .cloned(),
        }
    }
}

/// A `Backup` named `name` that runs `schedule`'s backup once: its backup spec without the
/// timing, with the schedule-wide backend, Pod security context and Pod config when the backup has
/// none.
#[must_use]
pub fn backup(schedule: &K8upSchedule, name: &str) -> Backup {
    let settings = JobSettings::of(schedule);
    let spec = BackupSpec {
        backend: settings.backend,
        pod_security_context: settings.pod_security_context,
        pod_config_ref: settings.pod_config_ref,
        ..schedule
            .spec
            .backup
            .as_ref()
            .map_or_else(BackupSpec::default, |b| b.run.clone())
    };
    Backup {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            ..ObjectMeta::default()
        },
        spec,
        status: None,
    }
}

/// The name of the `Schedule` that stopping the backups of `claim` deletes. `None` when every
/// schedule reads and none backs it up alone.
///
/// The selector decides, not the name. A schedule that does not read is the claim's when it has
/// [`VOLUME_LABEL`] with the claim's name. Of several, it is the one that the page shows: the first
/// by name with a backup time.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone.
///
/// # Errors
///
/// When it finds none, a schedule that does not read: it may be the claim's.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn stop(schedules: &[DynamicObject], claim: &str) -> Result<Option<String>, NotReadable> {
    let read: Vec<(&DynamicObject, Result<K8upSchedule, NotReadable>)> = schedules
        .iter()
        .map(|object| (object, try_parsed(object)))
        .collect();
    let Some((object, _)) = read
        .iter()
        .filter(|(object, schedule)| {
            schedule.as_ref().map_or_else(
                |_| labelled_volume(object.metadata.labels.as_ref()),
                only_volume,
            ) == Some(claim)
        })
        .min_by_key(|(object, schedule)| {
            let runs = schedule.as_ref().is_ok_and(has_time);
            (!runs, object.metadata.name.as_ref())
        })
    else {
        let unread = read.into_iter().find_map(|(_, schedule)| schedule.err());
        return unread.map_or(Ok(None), Err);
    };
    Ok(object.metadata.name.clone())
}

/// The condition of `kind` in `status` that is true.
fn holds(status: Option<&RunStatus>, kind: ConditionType) -> Option<&Condition> {
    status?
        .conditions
        .iter()
        .find(|c| c.kind == kind && c.status == ConditionStatus::True)
}

fn run_result(status: Option<&RunStatus>) -> (Outcome, Option<Timestamp>, Option<String>) {
    let completed = holds(status, ConditionType::Completed);
    let progress = status.and_then(|s| {
        s.conditions
            .iter()
            .find(|c| c.kind == ConditionType::Progressing)
    });
    let outcome = match completed.map(|c| c.reason) {
        Some(Reason::Succeeded) => Outcome::Succeeded,
        Some(Reason::Failed) => Outcome::Failed,
        Some(Reason::Unknown) => Outcome::Unknown,
        None => match progress.map(|c| c.status) {
            Some(ConditionStatus::True) => Outcome::Running,
            None if holds(status, ConditionType::Ready).is_some()
                || status.is_none_or(|s| s.conditions.is_empty()) =>
            {
                Outcome::Running
            }
            _ => Outcome::Unknown,
        },
    };
    let message = completed
        .or(progress)
        .filter(|c| {
            c.reason != Reason::Succeeded && matches!(outcome, Outcome::Failed | Outcome::Unknown)
        })
        .map(|c| c.message.clone())
        .filter(|m| !m.is_empty());
    (
        outcome,
        completed.map(|c| c.last_transition_time.0),
        message,
    )
}

/// The rows of a `Schedule` that does not read: it may cover any annotated claim.
///
/// Edge: the object does not read as a `Schedule`, so only its generic fields are known.
#[expect(
    clippy::disallowed_types,
    reason = "the object does not read as a `Schedule`, so only its generic fields are known"
)]
fn unreadable_schedule(
    namespace: &str,
    object: &DynamicObject,
    volumes: &[Volume],
    error: Status,
) -> Schedule {
    let name = object.metadata.name.as_deref().unwrap_or_default();
    Schedule {
        object: Some(SCHEDULES.object(namespace, name)),
        name: format!("{namespace}/{name}"),
        provider: MODULE.id.to_owned(),
        targets: covered(&[], volumes, None),
        only_volume: labelled_volume(object.metadata.labels.as_ref()).map(str::to_owned),
        error: Some(error),
        ..Schedule::default()
    }
}

/// What K8up's objects of one namespace say about its claims, with every run. An object that does
/// not read is a row of its own that may cover any annotated claim.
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
    volumes: &[Volume],
) -> Findings {
    let mut out = Findings::default();
    for object in schedules {
        let schedule = match try_parsed::<K8upSchedule>(object) {
            Ok(schedule) => schedule,
            Err(error) => {
                out.schedules.push(unreadable_schedule(
                    namespace,
                    object,
                    volumes,
                    error.status(),
                ));
                continue;
            }
        };
        let Some(cron) = schedule
            .spec
            .backup
            .as_ref()
            .and_then(|b| filled(b.schedule.as_ref()))
        else {
            continue;
        };
        let object_name = object.metadata.name.as_deref().unwrap_or_default();
        out.schedules.push(Schedule {
            error: None,
            object: Some(SCHEDULES.object(namespace, object_name)),
            name: format!("{namespace}/{object_name}"),
            provider: MODULE.id.to_owned(),
            cron,
            paused: false,
            targets: covered(schedule_selectors(&schedule), volumes, None),
            only_volume: only_volume(&schedule).map(str::to_owned),
            note: None,
            destination: destination(&schedule),
            endpoint: backend(&schedule)
                .and_then(s3)
                .map(|(endpoint, _)| endpoint.to_owned()),
            retention: retention(&schedule),
            ..Schedule::default()
        });
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    out.runs = backups.iter().map(|o| run(namespace, o, volumes)).collect();
    out
}

/// When the newest snapshot of each claim was taken, in the storage a restore of the claim reads:
/// the one its `Schedule` names now ([`schedule_of`]). A schedule without a cron counts too.
///
/// `snapshots` are the namespace's `Snapshot`s, or why they could not be read. A claim that has
/// none is unknown when a snapshot could not be read.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn restorable(
    schedules: &[DynamicObject],
    snapshots: Result<&[DynamicObject], &Status>,
    volumes: &[Volume],
) -> Findings {
    // `findings` names a schedule that does not read.
    let (schedules, _) = self::schedules(schedules).partial();
    let (read, unread) = each::<Snapshot>(snapshots.unwrap_or_default()).partial();
    let mut out = Findings::default();
    let mut without = Vec::new();
    for volume in volumes {
        let Some(from) = position_of(&schedules, &volume.name)
            .and_then(|at| schedules.get(at))
            .and_then(destination)
        else {
            continue;
        };
        let target = Target {
            kind: TargetKind::Volume,
            name: volume.name.clone(),
            engine: None,
        };
        match taken_of(&read, &volume.name)
            .filter(|s| s.spec.repository == from && volume.was_there(Some(s.spec.date.0)))
            .map(|s| s.spec.date.0)
            .max()
        {
            Some(at) => out.restorable.push((target, at)),
            None => without.push(target),
        }
    }
    let error = snapshots
        .err()
        .cloned()
        .or_else(|| unread.first().map(NotReadable::status));
    if let Some(error) = error
        && !without.is_empty()
    {
        out.unread.push(Unread {
            provider: MODULE.id.to_owned(),
            targets: without,
            error,
        });
    }
    out
}

/// The snapshots of `claim`.
fn taken_of<'a>(snapshots: &'a [Snapshot], claim: &str) -> impl Iterator<Item = &'a Snapshot> {
    let path = format!("/data/{claim}");
    snapshots
        .iter()
        .filter(move |o| o.spec.paths.contains(&path))
        .filter(|o| !o.spec.id.is_empty())
}

/// One `Backup` as a run.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
fn run(namespace: &str, object: &DynamicObject, volumes: &[Volume]) -> Run {
    let name = object.metadata.name.clone().unwrap_or_default();
    let started_at = object.metadata.creation_timestamp.as_ref().map(|t| t.0);
    let mut row = Run {
        object: Some(BACKUPS.object(namespace, &name)),
        name,
        provider: MODULE.id.to_owned(),
        targets: covered(&[], volumes, started_at),
        outcome: Outcome::Unknown,
        started_at,
        finished_at: None,
        message: None,
        restore_from: None,
        location: None,
        location_unknown: false,
        recorded: None,
        error: None,
    };
    let backup = match try_parsed::<Backup>(object) {
        Ok(backup) => backup,
        Err(error) => {
            row.error = Some(error.status());
            return row;
        }
    };
    (row.outcome, row.finished_at, row.message) = run_result(backup.status.as_ref());
    row.targets = covered(&backup.spec.label_selectors, volumes, started_at);
    row
}

/// A snapshot of a claim.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VolumeSnapshot)]
pub struct SnapshotView {
    /// `repository` is not where the claim's backups go now or, without a schedule, where they
    /// were last set up to go. It cannot be restored yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub elsewhere: bool,
    /// It was taken before the claim was made, so its files are those of an earlier claim with
    /// the same name.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub before_claim: bool,
    /// restic's ID.
    pub id: String,
    /// When it was taken.
    pub taken_at: Timestamp,
    /// The restic repository it is in, such as `s3:https://s3.example.com/backups`.
    pub repository: String,
}

/// A `Restore` of a claim's backups.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VolumeRestore)]
pub struct RestoreView {
    /// Its name.
    pub name: String,
    /// The snapshot.
    pub snapshot: String,
    /// The claim it restores into; absent for a restore to anywhere else.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    /// It deletes what the snapshot does not have.
    pub delete: bool,
    /// The UID of a completed folder restore whose Job log we need.
    #[serde(skip)]
    pub log_uid: Option<String>,
    /// Why the Job log could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_error: Option<Status>,
    /// A folder restore succeeds only with a restic summary and no fatal error.
    pub outcome: Outcome,
    /// When it was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When the Job ended. This does not confirm that the files were copied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// Why the run failed or stopped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The replicas to start the workload again with, which Zeabur notes on a restore into the
    /// claim itself ([`REPLICAS`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i32>,
}

/// Each of `objects` as a `K`.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
fn each<'a, K>(objects: impl IntoIterator<Item = &'a DynamicObject>) -> Listed<K, NotReadable>
where
    K: kube::Resource + serde::de::DeserializeOwned,
{
    objects.into_iter().map(try_parsed).collect()
}

/// The `Schedule`s among `objects`.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn schedules(objects: &[DynamicObject]) -> Listed<K8upSchedule, NotReadable> {
    each(objects)
}

/// The name of the `Schedule`, Secret and `PodConfig` that Zeabur makes to back `claim` up alone.
#[must_use]
pub fn schedule_name(claim: &str) -> String {
    format!("{claim}-backup")
}

/// The `Schedule` whose backups cover `volume`, as the backups of a project show them: the one
/// made for it alone, else the first by name. A schedule that has no backup time is not one.
#[must_use]
pub fn covering_schedule(schedules: Vec<K8upSchedule>, volume: &Volume) -> Option<K8upSchedule> {
    let mut covering: Vec<K8upSchedule> = schedules
        .into_iter()
        .filter(|s| {
            let volume = std::slice::from_ref(volume);
            has_time(s) && !covered(schedule_selectors(s), volume, None).is_empty()
        })
        .collect();
    covering.sort_by(|a, b| a.metadata.name.cmp(&b.metadata.name));
    let at = covering
        .iter()
        .position(|s| only_volume(s) == Some(volume.name.as_str()));
    covering.into_iter().nth(at.unwrap_or(0))
}

/// The `Schedule` made for `claim` alone, else one whose backups select the claim's label.
#[must_use]
pub fn schedule_of(schedules: Vec<K8upSchedule>, claim: &str) -> Option<K8upSchedule> {
    let at = position_of(&schedules, claim)?;
    schedules.into_iter().nth(at)
}

/// Where in `schedules` the one of `claim` is; see [`schedule_of`].
fn position_of(schedules: &[K8upSchedule], claim: &str) -> Option<usize> {
    let own = schedule_name(claim);
    let by_name = schedules
        .iter()
        .position(|s| s.metadata.name.as_deref() == Some(own.as_str()));
    let by_label = || {
        schedules.iter().position(|s| {
            schedule_selectors(s).iter().any(|selector| {
                selector
                    .match_labels
                    .as_ref()
                    .and_then(|l| l.get(VOLUME_LABEL))
                    .map(String::as_str)
                    == Some(claim)
            })
        })
    };
    by_name.or_else(by_label)
}

/// The snapshots of `claim` in every repository, newest first, each with whether it is in the one
/// of `schedule`.
///
/// Without a schedule it is the one `noted` on the claim ([`REPOSITORY_ANNOTATION`]), or the newest
/// snapshot's. The newest one is not there when the backups moved and stopped before the first one
/// in the new repository.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn snapshots(
    objects: &[DynamicObject],
    schedule: Option<&K8upSchedule>,
    noted: Option<&str>,
    claim: &str,
    created_at: Option<Timestamp>,
) -> Listed<SnapshotView, NotReadable> {
    let (read, unread) = each::<Snapshot>(objects).partial();
    let kept_at = schedule.map_or_else(
        || {
            noted.map(str::to_owned).or_else(|| {
                let newest = taken_of(&read, claim).max_by_key(|o| o.spec.date.0);
                newest.map(|o| o.spec.repository.clone())
            })
        },
        destination,
    );
    let mut out: Vec<SnapshotView> = taken_of(&read, claim)
        .map(|o| SnapshotView {
            elsewhere: kept_at.as_ref() != Some(&o.spec.repository),
            before_claim: !existed(created_at, Some(o.spec.date.0)),
            id: o.spec.id.clone(),
            taken_at: o.spec.date.0,
            repository: o.spec.repository.clone(),
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.taken_at));
    Listed::new(out, unread)
}

/// A claim's backups in one repository, from its `Snapshot`s (see "Stored backups").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBackup {
    /// The claim.
    pub claim: String,
    /// The repository's S3 endpoint; absent for another backend.
    pub endpoint: Option<String>,
}

/// The claims' backups that `Snapshot` objects list, once per claim and repository. What a snapshot
/// that does not read holds is not known.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn stored(snapshots: &[DynamicObject]) -> Listed<StoredBackup, NotReadable> {
    let mut out: Vec<StoredBackup> = Vec::new();
    let (snapshots, unread) = each::<Snapshot>(snapshots).partial();
    for snapshot in snapshots {
        let endpoint = snapshot
            .spec
            .repository
            .strip_prefix("s3:")
            .and_then(|r| r.rsplit_once('/'))
            .map(|(endpoint, _bucket)| endpoint)
            .filter(|e| !e.is_empty())
            .map(str::to_owned);
        let claims = snapshot
            .spec
            .paths
            .iter()
            .filter_map(|p| p.strip_prefix("/data/"))
            .filter(|claim| !claim.is_empty() && !claim.contains('/'));
        for claim in claims {
            let backup = StoredBackup {
                claim: claim.to_owned(),
                endpoint: endpoint.clone(),
            };
            if !out.contains(&backup) {
                out.push(backup);
            }
        }
    }
    Listed::new(out, unread)
}

/// The `Restore`s of `claim`'s backups, by [`VOLUME_LABEL`], newest first.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn restores(objects: &[DynamicObject], claim: &str) -> Listed<RestoreView, NotReadable> {
    let labelled = objects
        .iter()
        .filter(|o| labelled_volume(o.metadata.labels.as_ref()) == Some(claim));
    let (read, unread) = each::<Restore>(labelled).partial();
    let mut out: Vec<RestoreView> = read
        .into_iter()
        .map(|o| {
            let (mut outcome, finished_at, message) = run_result(o.status.as_ref());
            let into = o
                .spec
                .restore_method
                .as_ref()
                .and_then(|m| m.folder.as_ref())
                .and_then(|f| filled(Some(&f.claim_name)));
            let mut log_uid = None;
            if outcome == Outcome::Succeeded {
                outcome = Outcome::Unknown;
                if into.is_some() {
                    log_uid = o.metadata.uid;
                }
            }
            RestoreView {
                name: o.metadata.name.clone().unwrap_or_default(),
                snapshot: filled(o.spec.snapshot.as_ref()).unwrap_or_default(),
                into,
                delete: o.spec.delete == Some(true),
                log_uid,
                log_error: None,
                outcome,
                started_at: o.metadata.creation_timestamp.as_ref().map(|t| t.0),
                finished_at,
                message,
                replicas: o
                    .metadata
                    .annotations
                    .as_ref()
                    .and_then(|a| a.get(REPLICAS))
                    .and_then(|r| r.parse().ok()),
            }
        })
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.started_at));
    Listed::new(out, unread)
}

/// A line of a K8up log: its message, and whether restic wrote it to stderr.
struct LogLine<'a> {
    stderr: bool,
    message: std::borrow::Cow<'a, str>,
}

fn log_line(line: &str) -> LogLine<'_> {
    #[derive(serde::Deserialize)]
    struct Entry {
        #[serde(default)]
        logger: String,
        msg: String,
    }
    if line.starts_with('{')
        && let Ok(entry) = serde_json::from_str::<Entry>(line)
    {
        return LogLine {
            stderr: entry.logger.ends_with(".restic.stderr"),
            message: entry.msg.into(),
        };
    }
    let mut fields = line.split('\t');
    if let (Some(time), Some("INFO" | "ERROR" | "WARN"), Some(logger), Some(message)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
        && time.parse::<Timestamp>().is_ok()
        && logger.starts_with("k8up")
    {
        return LogLine {
            stderr: logger.ends_with(".restic.stderr"),
            message: message.into(),
        };
    }
    LogLine {
        stderr: false,
        message: line.into(),
    }
}

fn summary(line: &str) -> bool {
    let Some((count, rest)) = line
        .strip_prefix("Summary: Restored ")
        .and_then(|s| s.split_once(" files/dirs ("))
    else {
        return false;
    };
    let Some((size, elapsed)) = rest.split_once(") in ") else {
        return false;
    };
    count.parse::<u64>().is_ok()
        && !size.is_empty()
        && elapsed.starts_with(|c: char| c.is_ascii_digit())
}

/// What the log of a finished folder restore says.
///
/// K8up through 2.16.1 ignores restic's exit code. restic can print the summary before a fatal
/// error, and it does not mark each error as fatal: a restore that started and has no summary
/// failed.
#[must_use]
pub fn restore_result(log: &str) -> (Outcome, Option<String>) {
    let mut started = false;
    let mut restored = false;
    let mut files: Vec<String> = Vec::new();
    let mut last_error = None;
    for line in log.lines().map(log_line) {
        let message = line.message;
        if let Some(reason) = message.strip_prefix("Fatal:") {
            let reason = reason.trim().to_owned();
            let message = if files.is_empty() {
                reason
            } else {
                format!("{reason}: {}", files.join("; "))
            };
            return (Outcome::Failed, Some(message));
        }
        if let Some(error) = message.strip_prefix("ignoring error for ") {
            if files.len() < 2 {
                files.push(error.to_owned());
            }
        } else if started && line.stderr && last_error.is_none() {
            last_error = Some(message.to_string());
        }
        started |= message == "folder restore";
        restored |= summary(&message);
    }
    match (restored, started) {
        (true, _) if files.is_empty() => (Outcome::Succeeded, None),
        (false, true) => (Outcome::Failed, last_error),
        _ => (Outcome::Unknown, None),
    }
}

/// Where a `Restore` writes a snapshot of a claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreInto<'a> {
    /// A new claim of this name. The files of the claim itself stay.
    NewClaim(&'a str),
    /// The claim itself: restic deletes the files the snapshot does not have.
    Claim {
        /// What the `Restore` notes: the versions reviewed before replacing the files, and the
        /// replicas to start the workload again with ([`REPLICAS`]).
        annotations: BTreeMap<String, String>,
    },
}

/// A `Restore` named `name` of `snapshot` of `claim`, with the backend and Pod security of
/// `settings`, labelled for `claim` and owned by it, so that it goes with the claim in the project
/// and is deleted with it.
///
/// Edge: the `Restore` as JSON, the object of a `create` change.
///
/// # Errors
///
/// When the `Restore` cannot be written as JSON.
#[expect(
    clippy::disallowed_types,
    reason = "the `Restore` as JSON, the object of a create change"
)]
pub fn restore(
    settings: JobSettings,
    claim: &PersistentVolumeClaim,
    name: &str,
    snapshot: &str,
    into: RestoreInto<'_>,
) -> Result<Value, serde_json::Error> {
    let owner = OwnerReference {
        api_version: PersistentVolumeClaim::API_VERSION.to_owned(),
        kind: PersistentVolumeClaim::KIND.to_owned(),
        name: claim.metadata.name.clone().unwrap_or_default(),
        uid: claim.metadata.uid.clone().unwrap_or_default(),
        controller: Some(true),
        block_owner_deletion: None,
    };
    let claim = owner.name.as_str();
    let (target, delete, annotations) = match into {
        RestoreInto::NewClaim(target) => (target, None, None),
        RestoreInto::Claim { annotations } => (claim, Some(true), Some(annotations)),
    };
    serde_json::to_value(Restore {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            labels: Some(BTreeMap::from([(
                VOLUME_LABEL.to_owned(),
                claim.to_owned(),
            )])),
            annotations,
            owner_references: Some(vec![owner.clone()]),
            ..ObjectMeta::default()
        },
        spec: RestoreSpec {
            snapshot: Some(snapshot.to_owned()),
            restore_method: Some(RestoreMethod {
                folder: Some(FolderRestore {
                    claim_name: target.to_owned(),
                }),
            }),
            delete,
            backend: settings.backend,
            pod_security_context: settings.pod_security_context,
            pod_config_ref: settings.pod_config_ref,
        },
        status: None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_model::ObjectReference;

    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn claim(name: &str) -> Volume {
        Volume {
            name: name.to_owned(),
            labels: BTreeMap::from([(VOLUME_LABEL.to_owned(), name.to_owned())]),
            annotations: BTreeMap::from([(BACKUP_ANNOTATION.to_owned(), "true".to_owned())]),
            created_at: None,
        }
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "the cases pass a `json!` literal"
    )]
    fn schedule(spec: Value) -> DynamicObject {
        object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "uploads-backup", "namespace": "shop"},
            "spec": spec
        }))
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "the cases pass a `json!` literal"
    )]
    fn backup(name: &str, conditions: Value) -> DynamicObject {
        object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": name, "namespace": "shop",
                         "creationTimestamp": "2026-10-14T02:00:00Z"},
            "spec": {"labelSelectors": [{"matchLabels": {VOLUME_LABEL: "uploads"}}]},
            "status": {"conditions": conditions}
        }))
    }

    fn completed(reason: &str) -> Value {
        json!([{"type": "Completed", "status": "True", "reason": reason,
                "message": "", "lastTransitionTime": "2026-10-14T02:01:00Z"}])
    }

    #[test]
    fn a_schedule_names_its_repository_retention_and_a_backup_that_runs_it_once() {
        let schedule = schedule(json!({
            "backend": {
                "repoPasswordSecretRef": {"name": "uploads-backup", "key": "RESTIC_PASSWORD"},
                "s3": {"endpoint": "https://s3.test/", "bucket": "b/shop/uploads"}
            },
            "podSecurityContext": {"runAsUser": 0},
            "backup": {
                "schedule": "0 3 * * *",
                "concurrentRunsAllowed": false,
                "labelSelectors": [{"matchLabels": {VOLUME_LABEL: "uploads"}}]
            },
            "prune": {"schedule": "0 4 * * *",
                      "retention": {"keepLast": 5, "keepDaily": 7, "tags": ["x"]}}
        }));
        let parsed: K8upSchedule = try_parsed(&schedule).unwrap();
        let found = findings(
            "shop",
            &[schedule],
            &[],
            &[claim("uploads"), claim("cache")],
        );
        let schedule = &found.schedules[0];
        assert_eq!(schedule.error, None);
        assert_eq!(schedule.targets.len(), 1);
        assert_eq!(
            schedule.destination.as_deref(),
            Some("s3:https://s3.test/b/shop/uploads")
        );
        assert_eq!(
            schedule.retention,
            BTreeMap::from([("daily".to_owned(), 7), ("last".to_owned(), 5)])
        );
        assert_eq!(
            serde_json::to_value(super::backup(&parsed, "uploads-20261208-090503")).unwrap(),
            json!({
                "apiVersion": "k8up.io/v1", "kind": "Backup",
                "metadata": {"name": "uploads-20261208-090503"},
                "spec": {
                    "labelSelectors": [{"matchLabels": {VOLUME_LABEL: "uploads"}}],
                    "backend": {
                        "repoPasswordSecretRef": {"name": "uploads-backup", "key": "RESTIC_PASSWORD"},
                        "s3": {"endpoint": "https://s3.test/", "bucket": "b/shop/uploads"}
                    },
                    "podSecurityContext": {"runAsUser": 0}
                }
            })
        );
        assert_eq!(JobSettings::of(&parsed).pod_config_ref, None);
    }

    #[test]
    fn the_backup_now_and_the_restore_copy_what_zeabur_does_not_read_as_it_is() {
        let schedule = schedule(json!({
            "backend": {"s3": {"endpoint": "https://s3.test/", "bucket": "b"}},
            "podConfigRef": {"name": "pod-config"},
            "backup": {"schedule": "0 3 * * *", "tags": ["nightly"],
                       "resources": {"limits": {"memory": "1Gi"}},
                       "backend": {"s3": {"endpoint": "https://own/", "bucket": "own",
                                          "accessKeyIDSecretRef": {"name": "k", "key": "id"}},
                                   "newField": {"a": 1}}}
        }));
        let parsed: K8upSchedule = try_parsed(&schedule).unwrap();
        let backend = json!({"s3": {"endpoint": "https://own/", "bucket": "own",
                                    "accessKeyIDSecretRef": {"name": "k", "key": "id"}},
                             "newField": {"a": 1}});
        assert_eq!(
            serde_json::to_value(super::backup(&parsed, "b")).unwrap()["spec"],
            json!({
                "backend": backend,
                "podConfigRef": {"name": "pod-config"},
                "tags": ["nightly"],
                "resources": {"limits": {"memory": "1Gi"}}
            })
        );
        assert_eq!(
            JobSettings::of(&parsed)
                .pod_config_ref
                .map(|r| r.name)
                .as_deref(),
            Some("pod-config")
        );
        let uploads: PersistentVolumeClaim =
            serde_json::from_value(json!({"metadata": {"name": "uploads", "uid": "uid-uploads"}}))
                .unwrap();
        let owned = json!([{"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                            "name": "uploads", "uid": "uid-uploads", "controller": true}]);
        assert_eq!(
            restore(
                JobSettings::of(&parsed),
                &uploads,
                "r",
                "abc",
                RestoreInto::NewClaim("copy")
            )
            .unwrap(),
            json!({
                "apiVersion": "k8up.io/v1", "kind": "Restore",
                "metadata": {"name": "r", "labels": {VOLUME_LABEL: "uploads"},
                             "ownerReferences": owned},
                "spec": {"snapshot": "abc", "restoreMethod": {"folder": {"claimName": "copy"}},
                         "backend": backend, "podConfigRef": {"name": "pod-config"}}
            })
        );
        assert_eq!(
            restore(
                JobSettings::of(&parsed),
                &uploads,
                "r",
                "abc",
                RestoreInto::Claim {
                    annotations: BTreeMap::from([(REPLICAS.to_owned(), "2".to_owned())])
                }
            )
            .unwrap(),
            json!({
                "apiVersion": "k8up.io/v1", "kind": "Restore",
                "metadata": {"name": "r", "labels": {VOLUME_LABEL: "uploads"},
                             "annotations": {REPLICAS: "2"}, "ownerReferences": owned},
                "spec": {"snapshot": "abc", "restoreMethod": {"folder": {"claimName": "uploads"}},
                         "delete": true, "backend": backend, "podConfigRef": {"name": "pod-config"}}
            })
        );
    }

    #[test]
    fn a_schedule_that_does_not_read_is_one_row_that_may_cover_every_annotated_claim() {
        let volumes = [claim("uploads"), claim("cache")];
        for spec in [
            json!("nope"),
            json!({"backup": {"schedule": 5}}),
            json!({"backup": {"schedule": "0 3 * * *", "labelSelectors": "uploads"}}),
            json!({"backup": {"schedule": "0 3 * * *"},
                   "backend": {"s3": {"endpoint": 5, "bucket": "b"}}}),
            json!({"backup": {"schedule": "0 3 * * *"},
                   "prune": {"retention": {"keepLast": "five"}}}),
        ] {
            let other = object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Schedule",
                "metadata": {"name": "other", "namespace": "shop"},
                "spec": {"backup": {"schedule": "0 4 * * *"}}
            }));
            let found = findings("shop", &[schedule(spec.clone()), other], &[], &volumes);
            let odd = &found.schedules[1];
            assert_eq!(odd.name, "shop/uploads-backup", "{spec}");
            assert!(odd.error.is_some(), "{spec}");
            assert_eq!(odd.targets.len(), 2, "{spec}");
            let fine = &found.schedules[0];
            assert_eq!(fine.error, None, "{spec}");
            assert_eq!(fine.cron, "0 4 * * *", "{spec}");
        }
    }

    #[test]
    fn a_schedule_without_a_cron_schedules_no_backup() {
        let found = findings(
            "shop",
            &[schedule(json!({"prune": {"schedule": "0 4 * * *"}}))],
            &[],
            &[],
        );
        assert_eq!(found.schedules, Vec::new());
    }

    #[test]
    fn newer_backups_of_one_claim_leave_the_failure_of_another_in_its_coverage() {
        let of = |name: String, claim: &str, day: u32, reason: &str| {
            object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Backup",
                "metadata": {"name": name, "namespace": "shop",
                             "creationTimestamp": format!("2026-10-{day:02}T02:00:00Z")},
                "spec": {"labelSelectors": [{"matchLabels": {VOLUME_LABEL: claim}}]},
                "status": {"conditions": [{"type": "Completed", "status": "True",
                    "reason": reason, "message": "",
                    "lastTransitionTime": format!("2026-10-{day:02}T02:01:00Z")}]}
            }))
        };
        let mut backups: Vec<_> = (11..=21)
            .map(|day| of(format!("uploads-{day}"), "uploads", day, "Succeeded"))
            .collect();
        backups.push(of("cache-1".to_owned(), "cache", 1, "Failed"));
        let found = findings("shop", &[], &backups, &[claim("uploads"), claim("cache")]);
        let cache = Target {
            kind: TargetKind::Volume,
            name: "cache".to_owned(),
            engine: None,
        };
        let covered = crate::backups::coverage(&[cache], &[found]);
        assert_eq!(
            covered[0].state,
            crate::database_standing::BackupState::Failing
        );
    }

    #[test]
    fn a_failed_backup_keeps_its_message() {
        let failed = json!([{"type": "Completed", "status": "True", "reason": "Failed",
            "message": "repository locked", "lastTransitionTime": "2026-10-14T02:01:00Z"}]);
        let found = findings("shop", &[], &[backup("nightly-x", failed)], &[]);
        assert_eq!(found.runs[0].outcome, Outcome::Failed);
        assert_eq!(found.runs[0].message.as_deref(), Some("repository locked"));
        assert_eq!(
            found.runs[0].finished_at.map(|t| t.to_string()).as_deref(),
            Some("2026-10-14T02:01:00Z")
        );
    }

    #[test]
    fn a_completed_condition_without_a_transition_time_is_unreadable_not_a_run() {
        let conditions = json!([{"type": "Completed", "status": "True", "reason": "Succeeded",
                                 "message": ""}]);
        let found = findings(
            "shop",
            &[],
            &[
                backup("nightly-x", conditions),
                backup("nightly-y", completed("Succeeded")),
            ],
            &[claim("uploads")],
        );
        let odd = found.runs.iter().find(|r| r.name == "nightly-x").unwrap();
        assert!(
            odd.error
                .as_ref()
                .is_some_and(|e| e.message.contains("lastTransitionTime")),
            "{odd:?}"
        );
        assert_eq!(odd.outcome, Outcome::Unknown);
        assert_eq!(odd.finished_at, None);
        let fine = found.runs.iter().find(|r| r.name == "nightly-y").unwrap();
        assert_eq!(fine.error, None);
        assert_eq!(fine.outcome, Outcome::Succeeded);
    }

    #[test]
    fn a_condition_status_outside_true_false_unknown_is_unreadable_not_a_run() {
        let conditions = json!([{"type": "Completed", "status": "Done", "reason": "Succeeded",
            "message": "", "lastTransitionTime": "2026-10-14T02:01:00Z"}]);
        let found = findings(
            "shop",
            &[],
            &[backup("nightly-x", conditions)],
            &[claim("uploads")],
        );
        let run = &found.runs[0];
        assert!(run.error.is_some(), "{run:?}");
        assert_eq!(run.outcome, Outcome::Unknown);
        assert_eq!(run.targets.len(), 1);
    }

    #[test]
    fn a_backup_k8up_has_not_picked_up_yet_is_running() {
        let mut no_status = backup("fresh", json!([]));
        no_status.data.as_object_mut().unwrap().remove("status");
        let found = findings(
            "shop",
            &[],
            &[no_status, backup("empty", json!([]))],
            &[claim("uploads")],
        );
        for run in &found.runs {
            assert_eq!(run.error, None, "{}", run.name);
            assert_eq!(run.outcome, Outcome::Running, "{}", run.name);
        }
    }

    #[test]
    fn a_backup_whose_conditions_or_spec_do_not_read_is_unreadable_not_a_run() {
        let condition = |field: &str, value: Value| {
            let mut c = completed("Succeeded");
            let fields = c[0].as_object_mut().unwrap();
            if value.is_null() {
                fields.remove(field);
            } else {
                fields.insert(field.to_owned(), value);
            }
            c
        };
        let mut odd = vec![
            backup("no-type", condition("type", Value::Null)),
            backup("no-status", condition("status", Value::Null)),
            backup("no-reason", condition("reason", Value::Null)),
            backup("no-message", condition("message", Value::Null)),
            backup("bool-status", condition("status", json!(true))),
            backup(
                "bad-time",
                condition("lastTransitionTime", json!("yesterday")),
            ),
            backup("not-a-list", json!("Completed")),
        ];
        odd.push(object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "no-spec", "namespace": "shop"},
            "status": {"conditions": completed("Succeeded")}
        })));
        let found = findings("shop", &[], &odd, &[claim("uploads"), claim("cache")]);
        assert_eq!(found.runs.len(), odd.len());
        for run in &found.runs {
            assert!(run.error.is_some(), "{}", run.name);
            assert_eq!(run.outcome, Outcome::Unknown, "{}", run.name);
            assert_eq!(run.finished_at, None, "{}", run.name);
            assert_eq!(run.targets.len(), 2, "{}", run.name);
        }
    }

    #[test]
    fn extra_fields_and_values_zeabur_does_not_know_still_read() {
        let conditions = json!([
            {"type": "Scrubbed", "status": "True", "reason": "Scrubbed", "message": "",
             "lastTransitionTime": "2026-10-14T02:00:30Z", "observedGeneration": 1},
            {"type": "Completed", "status": "True", "reason": "SomethingNew", "message": "",
             "lastTransitionTime": "2026-10-14T02:01:00Z"}
        ]);
        let mut odd = backup("nightly-x", conditions);
        odd.data["spec"]["newField"] = json!({"a": 1});
        odd.data["status"]["started"] = json!(true);
        let found = findings("shop", &[], &[odd], &[claim("uploads")]);
        let run = &found.runs[0];
        assert_eq!(run.error, None);
        assert_eq!(run.outcome, Outcome::Unknown);
        assert_eq!(
            run.finished_at.map(|t| t.to_string()).as_deref(),
            Some("2026-10-14T02:01:00Z")
        );
    }

    #[test]
    fn each_schedule_and_run_names_its_own_object() {
        let schedule = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "nightly", "namespace": "shop"},
            "spec": {"backup": {"schedule": "0 3 * * *"}}
        }));
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-1", "namespace": "shop"},
            "spec": {}
        }));
        let found = findings("shop", &[schedule], &[backup], &[]);
        let link = |kind: &str, name: &str| {
            ObjectReference::complete("k8up.io/v1", kind, Some("shop"), name)
        };
        assert_eq!(found.schedules[0].object, Some(link("Schedule", "nightly")));
        assert_eq!(found.runs[0].object, Some(link("Backup", "nightly-1")));
        assert_eq!(found.runs[0].error, None);
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "the cases pass a `json!` literal"
    )]
    fn snapshot(id: &str, repository: &str, paths: Value) -> DynamicObject {
        object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Snapshot",
            "metadata": {"name": id, "namespace": "shop"},
            "spec": {"id": id, "date": "2026-10-01T03:00:00Z",
                     "repository": repository, "paths": paths}
        }))
    }

    #[test]
    fn snapshots_list_the_stored_backups_of_each_claim_without_a_schedule() {
        let stored = stored(&[
            snapshot(
                "aaaaaaaa",
                "s3:http://files-s3.shop.svc:9000/backups",
                json!(["/data/uploads"]),
            ),
            snapshot(
                "bbbbbbbb",
                "s3:http://files-s3.shop.svc:9000/backups",
                json!(["/data/uploads"]),
            ),
            snapshot(
                "cccccccc",
                "s3:https://s3.example.com/shop",
                json!(["/data/uploads"]),
            ),
            snapshot("dddddddd", "b2:shop:/", json!(["/data/cache"])),
            snapshot(
                "eeeeeeee",
                "s3:http://files-s3:9000/backups",
                json!(["/shop-db-0-mysql"]),
            ),
        ])
        .complete();
        let backup = |claim: &str, endpoint: Option<&str>| StoredBackup {
            claim: claim.to_owned(),
            endpoint: endpoint.map(str::to_owned),
        };
        assert_eq!(
            stored,
            Ok(vec![
                backup("uploads", Some("http://files-s3.shop.svc:9000")),
                backup("uploads", Some("https://s3.example.com")),
                backup("cache", None),
            ])
        );
    }

    #[test]
    fn a_snapshot_that_does_not_read_is_unread_not_an_absent_backup() {
        let bare = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Snapshot",
            "metadata": {"name": "ffffffff", "namespace": "shop"}
        }));
        let (found, unread) = stored(&[
            bare,
            snapshot("aaaaaaaa", "s3:https://s3.test/b", json!("/data/uploads")),
            snapshot("bbbbbbbb", "s3:https://s3.test/b", json!(["/data/cache"])),
        ])
        .partial();
        assert_eq!(found.len(), 1);
        let names: Vec<&str> = unread.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["ffffffff", "aaaaaaaa"]);
        assert!(unread.iter().all(|u| u.kind == "Snapshot"));
    }

    #[test]
    fn restic_reports_the_copy_even_when_k8up_keeps_logging() {
        let summary = "2026-10-25T04:00:01Z\tINFO\tk8up.restic\tSummary: Restored 2 files/dirs (3.100 KiB) in 0:01";
        let json = json!({"level":"info","msg":"Summary: Restored 2 files/dirs (3.100 KiB) in 0:01","path":"Fatal: x"});
        assert_eq!(
            restore_result(&json.to_string()),
            (Outcome::Succeeded, None)
        );
        let log = format!("restoring /data/Fatal: x\n{summary}\nfinished restore");
        assert_eq!(restore_result(&log), (Outcome::Succeeded, None));
        let errors = format!(
            "ignoring error for /a: permission denied\nignoring error for /b: read only\n{summary}\nFatal: There were 2 errors\nfinished restore"
        );
        assert_eq!(
            restore_result(&errors),
            (
                Outcome::Failed,
                Some("There were 2 errors: /a: permission denied; /b: read only".into())
            )
        );
        for reason in [
            "wrong password or no key found",
            "write /data/x: no space left on device",
        ] {
            assert_eq!(
                restore_result(&format!("Fatal: {reason}\n")),
                (Outcome::Failed, Some(reason.into()))
            );
        }
        let started = "2026-10-25T04:00:00Z\tINFO\tk8up.restic.restic.restore\tfolder restore\t{\"restoreDir\": \"/restore\"}";
        let locked = format!(
            "{started}\n2026-10-25T04:00:01Z\tINFO\tk8up.restic.restic.restore.restic.stderr\trepository is already locked\nfinished restore"
        );
        assert_eq!(
            restore_result(&locked),
            (Outcome::Failed, Some("repository is already locked".into()))
        );
        assert_eq!(restore_result(started), (Outcome::Failed, None));
        assert_eq!(
            restore_result(&format!("{started}\n{summary}")),
            (Outcome::Succeeded, None)
        );
        for line in [
            "",
            "Summary: Restored 2 files/dirs (3.100 KiB) in ",
            "restoring /Summary: Restored 1 files/dirs (2 B) in 0:00",
            "restoring /data/Fatal: x",
        ] {
            assert_eq!(restore_result(line), (Outcome::Unknown, None));
        }
    }

    #[test]
    fn a_restore_that_does_not_read_is_unread_and_the_others_list() {
        let restore = |name: &str, conditions: Value| {
            object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Restore",
                "metadata": {"name": name, "namespace": "shop",
                             "labels": {VOLUME_LABEL: "uploads"}},
                "spec": {"snapshot": "aaaaaaaa", "delete": true,
                         "restoreMethod": {"folder": {"claimName": "uploads"}}},
                "status": {"conditions": conditions}
            }))
        };
        let no_reason = json!([{"type": "Completed", "status": "True", "message": "",
                                "lastTransitionTime": "2026-10-14T02:01:00Z"}]);
        let no_spec = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Restore",
            "metadata": {"name": "no-spec", "namespace": "shop",
                         "labels": {VOLUME_LABEL: "uploads"}}
        }));
        let elsewhere = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Restore",
            "metadata": {"name": "elsewhere", "namespace": "shop",
                         "labels": {VOLUME_LABEL: "cache"}}
        }));
        let (listed, unread) = restores(
            &[
                restore("good", completed("Succeeded")),
                restore("odd", json!({"Completed": true})),
                restore("no-reason", no_reason),
                no_spec,
                elsewhere,
            ],
            "uploads",
        )
        .partial();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "good");
        assert_eq!(listed[0].outcome, Outcome::Unknown);
        assert!(listed[0].finished_at.is_some());
        assert!(listed[0].delete);
        assert_eq!(listed[0].into.as_deref(), Some("uploads"));
        let names: Vec<&str> = unread.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["odd", "no-reason", "no-spec"]);
    }

    #[test]
    fn a_restore_that_stops_progressing_has_no_confirmed_result() {
        let stopped = object(json!({
            "apiVersion":"k8up.io/v1","kind":"Restore",
            "metadata":{"name":"copy","labels":{VOLUME_LABEL:"uploads"}},
            "spec":{"snapshot":"aaaaaaaa","restoreMethod":{"folder":{"claimName":"copy"}}},
            "status":{"conditions":[{"type":"Progressing","status":"False","reason":"Stopped",
                "message":"Waiting for the disk","lastTransitionTime":"2026-10-14T02:01:00Z"}]}
        }));
        let listed = restores(&[stopped], "uploads").complete().unwrap();
        assert_eq!(listed[0].outcome, Outcome::Unknown);
        assert_eq!(listed[0].message.as_deref(), Some("Waiting for the disk"));
        assert_eq!(listed[0].finished_at, None);
    }

    #[test]
    fn a_restore_k8up_has_not_picked_up_yet_is_running() {
        let fresh = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Restore",
            "metadata": {"name": "fresh", "namespace": "shop",
                         "labels": {VOLUME_LABEL: "uploads"}},
            "spec": {"snapshot": "aaaaaaaa"}
        }));
        let listed = restores(&[fresh], "uploads").complete().unwrap();
        assert_eq!(listed[0].outcome, Outcome::Running);
    }

    #[test]
    fn the_schedule_of_a_claim_is_its_own_or_the_one_whose_selector_names_it() {
        let by_selector = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "shared", "namespace": "shop"},
            "spec": {"backup": {"schedule": "0 3 * * *",
                                "labelSelectors": [{"matchLabels": {VOLUME_LABEL: "cache"}}]}}
        }));
        let broken = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "broken", "namespace": "shop"},
            "spec": {"backup": {"labelSelectors": 3}}
        }));
        let all = [broken, by_selector, schedule(json!({}))];
        let (read, unread) = schedules(&all).partial();
        let found = schedule_of(read.clone(), "cache");
        assert_eq!(
            found.and_then(|s| s.metadata.name).as_deref(),
            Some("shared")
        );
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].name, "broken");
        let own = schedule_of(read, "uploads");
        assert_eq!(
            own.and_then(|s| s.metadata.name).as_deref(),
            Some("uploads-backup")
        );
    }

    #[test]
    fn a_claim_is_restorable_to_its_newest_snapshot_in_the_storage_its_schedule_names() {
        let storage = json!({"s3": {"endpoint": "https://s3.test", "bucket": "now"}});
        let schedules = [schedule(json!({"backend": storage, "backup": {}}))];
        let snapshot = |id: &str, bucket: &str, claim: &str, at: &str| {
            object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Snapshot",
                "metadata": {"name": id, "namespace": "shop"},
                "spec": {"id": id, "date": at, "repository": format!("s3:https://s3.test/{bucket}"),
                         "paths": [format!("/data/{claim}")]}
            }))
        };
        let snapshots = [
            snapshot("a", "now", "uploads", "2026-10-13T02:00:00Z"),
            snapshot("b", "now", "uploads", "2026-10-14T02:00:00Z"),
            snapshot("c", "before", "uploads", "2026-10-16T02:00:00Z"),
            // A restore finds no schedule for it.
            snapshot("d", "now", "other", "2026-10-15T02:00:00Z"),
        ];
        let found = restorable(&schedules, Ok(&snapshots), &["uploads", "other"].map(claim));
        let said: Vec<_> = found
            .restorable
            .iter()
            .map(|(t, at)| (t.name.as_str(), at.to_string()))
            .collect();
        assert_eq!(said, [("uploads", "2026-10-14T02:00:00Z".to_owned())]);
        assert_eq!(found.unread, []);
    }

    #[test]
    fn a_schedule_is_for_one_volume_only_when_its_selector_says_so() {
        let alone = json!({"matchLabels": {VOLUME_LABEL: "uploads"}});
        for (case, selectors, only) in [
            ("its label alone", json!([alone]), Some("uploads")),
            ("no selector", json!([]), None),
            ("two selectors", json!([alone, alone]), None),
            (
                "another label too",
                json!([{"matchLabels": {VOLUME_LABEL: "uploads", "tier": "db"}}]),
                None,
            ),
            (
                "an expression",
                json!([{"matchLabels": {VOLUME_LABEL: "uploads"},
                    "matchExpressions": [{"key": "tier", "operator": "Exists"}]}]),
                None,
            ),
        ] {
            let schedules = [schedule(json!({"backup": {"schedule": "0 3 * * *",
                "labelSelectors": selectors}}))];
            let found = findings("shop", &schedules, &[], &[claim("uploads")]);
            assert_eq!(found.schedules[0].only_volume.as_deref(), only, "{case}");
            assert_eq!(
                stop(&schedules, "uploads").unwrap().is_some(),
                only.is_some(),
                "{case}"
            );
        }
    }

    #[test]
    fn stopping_ends_the_schedule_that_runs() {
        let of = |name: &str, time: Option<&str>| {
            let mut made = schedule(json!({"backup": {"schedule": time,
                "labelSelectors": [{"matchLabels": {VOLUME_LABEL: "uploads"}}]}}));
            made.metadata.name = Some(name.to_owned());
            made
        };
        let all = [of("archived", None), of("nightly", Some("0 3 * * *"))];
        assert_eq!(stop(&all, "uploads").unwrap().as_deref(), Some("nightly"));
        assert_eq!(
            stop(&all[..1], "uploads").unwrap().as_deref(),
            Some("archived")
        );
    }

    #[test]
    fn a_schedule_that_does_not_read_is_for_the_volume_its_label_names() {
        let mut broken = schedule(json!({"backup": {"labelSelectors": 3}}));
        let unread = stop(std::slice::from_ref(&broken), "uploads").unwrap_err();
        assert_eq!(unread.name, "uploads-backup");
        broken.metadata.labels = Some(BTreeMap::from([(
            VOLUME_LABEL.to_owned(),
            "uploads".to_owned(),
        )]));
        assert_eq!(
            stop(&[broken], "uploads"),
            Ok(Some("uploads-backup".to_owned()))
        );
    }

    #[test]
    fn a_repository_splits_into_what_a_backend_names_it_with() {
        for (repository, expected) in [
            (
                "s3:https://s3.test/backups/shop/data",
                Some(("https://s3.test", "backups/shop/data")),
            ),
            (
                "s3:http://seaweedfs:8333/backups",
                Some(("http://seaweedfs:8333", "backups")),
            ),
            ("s3:s3.test/backups", Some(("s3.test", "backups"))),
            ("s3:https://s3.test", None),
            ("s3:https://s3.test/", None),
            ("rest:https://backups.test/shop", None),
        ] {
            assert_eq!(s3_location(repository), expected, "{repository}");
        }
    }

    #[test]
    fn the_covering_schedule_is_the_claims_own_else_the_first_that_backs_it_up() {
        let named = |name: &str, spec: Value| {
            object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Schedule",
                "metadata": {"name": name, "namespace": "shop"},
                "spec": spec
            }))
        };
        let every = named("every", json!({"backup": {"schedule": "0 2 * * *"}}));
        let other = named(
            "a-other",
            json!({"backup": {"schedule": "0 1 * * *",
                              "labelSelectors": [{"matchLabels": {VOLUME_LABEL: "cache"}}]}}),
        );
        let no_time = named("a-prune-only", json!({"prune": {"schedule": "0 4 * * *"}}));
        let broken = named("a-broken", json!({"backup": {"labelSelectors": 3}}));
        let own = schedule(json!({"backup": {"schedule": "0 3 * * *",
            "labelSelectors": [{"matchLabels": {VOLUME_LABEL: "uploads"}}]}}));
        let covering = |all: &[DynamicObject], volume: &Volume| {
            covering_schedule(schedules(all).partial().0, volume).and_then(|s| s.metadata.name)
        };
        let uploads = claim("uploads");
        let all = [
            every.clone(),
            other.clone(),
            no_time.clone(),
            broken.clone(),
            own,
        ];
        assert_eq!(covering(&all, &uploads).as_deref(), Some("uploads-backup"));
        let without_own = [every, other, no_time, broken];
        assert_eq!(covering(&without_own, &uploads).as_deref(), Some("every"));
        let unannotated = Volume {
            annotations: BTreeMap::new(),
            ..uploads
        };
        assert_eq!(covering(&without_own, &unannotated), None);
    }

    #[test]
    fn the_snapshots_of_a_claim_say_where_they_are_newest_first() {
        let schedule: K8upSchedule = try_parsed(&schedule(json!({
            "backend": {"s3": {"endpoint": "https://s3.test/", "bucket": "b"}},
            "backup": {"schedule": "0 3 * * *"}
        })))
        .unwrap();
        let at = |id: &str, date: &str| {
            object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Snapshot",
                "metadata": {"name": id},
                "spec": {"id": id, "date": date, "repository": "s3:https://s3.test/b",
                         "paths": ["/data/uploads"]}
            }))
        };
        let (listed, unread) = snapshots(
            &[
                at("old", "2026-10-01T03:00:00Z"),
                at("new", "2026-10-02T03:00:00Z"),
                at("bad", "yesterday"),
                snapshot("earlier", "s3:https://other/b", json!(["/data/uploads"])),
            ],
            Some(&schedule),
            None,
            "uploads",
            None,
        )
        .partial();
        let listed: Vec<_> = listed
            .iter()
            .map(|s| (s.id.as_str(), s.repository.as_str(), s.elsewhere))
            .collect();
        assert_eq!(
            listed,
            [
                ("new", "s3:https://s3.test/b", false),
                ("old", "s3:https://s3.test/b", false),
                ("earlier", "s3:https://other/b", true),
            ]
        );
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].name, "bad");
    }
}
