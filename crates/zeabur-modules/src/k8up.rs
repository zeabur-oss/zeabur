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
//! status here, so a restore that failed can still report `Completed` [k8up-folder-restore]; the
//! files must be checked.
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

mod view;

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;
use k8s_openapi::jiff::Timestamp;
use serde_json::{Map, Value, json};
use zeabur_kube::DynamicObject;
use zeabur_model::adapters::selector::matches;
use zeabur_model::{Field, ViewGap};

use self::view::OPERATOR;
use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::view::read_or_gap;
use crate::{Module, Read, filled};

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
}

/// The claims a backup with `selectors` covers.
fn covered(selectors: &[LabelSelector], volumes: &[Volume]) -> Vec<Target> {
    volumes
        .iter()
        .filter(|v| v.annotations.get(BACKUP_ANNOTATION).map(String::as_str) == Some("true"))
        .filter(|v| selectors.is_empty() || selectors.iter().any(|s| matches(s, &v.labels)))
        .map(|v| Target {
            kind: TargetKind::Volume,
            name: v.name.clone(),
        })
        .collect()
}

/// The claims an object whose selectors do not read may cover: every annotated one.
fn may_cover(volumes: &[Volume]) -> Vec<Target> {
    covered(&[], volumes)
}

/// The S3 repository a `Schedule` writes to, as restic names it: `s3:<endpoint>/<bucket>`.
fn destination(spec: &view::ScheduleSpec, gaps: &mut Vec<ViewGap>) -> Option<String> {
    let (endpoint, bucket) = s3(spec, gaps)?;
    Some(repository(endpoint, bucket))
}

fn repository(endpoint: &str, bucket: &str) -> String {
    format!("s3:{}/{bucket}", endpoint.trim_end_matches('/'))
}

/// The endpoint and bucket of the S3 backend a `Schedule`'s backups use: the backup's own backend,
/// else the schedule's. A field that is set and does not read is a gap.
fn s3<'a>(spec: &'a view::ScheduleSpec, gaps: &mut Vec<ViewGap>) -> Option<(&'a str, &'a str)> {
    let own = spec.backup.value().map(|b| &b.backend);
    let (backend, path) = match own {
        Some(own) if !matches!(own, Field::Absent) => (own, "spec.backup.backend"),
        _ => (&spec.backend, "spec.backend"),
    };
    let s3 = backend
        .get(path, OPERATOR, gaps)?
        .s3
        .get(&format!("{path}.s3"), OPERATOR, gaps)?;
    let endpoint = s3
        .endpoint
        .get(&format!("{path}.s3.endpoint"), OPERATOR, gaps);
    let bucket = s3.bucket.get(&format!("{path}.s3.bucket"), OPERATOR, gaps);
    Some((endpoint?.as_str(), bucket?.as_str()))
}

/// The prune's `keepLast`, `keepDaily`, … as `last`, `daily`, …. A count that is set and does not
/// read is a gap, not a missing count.
fn retention(spec: &view::ScheduleSpec, gaps: &mut Vec<ViewGap>) -> BTreeMap<String, i64> {
    let Some(retention) = spec
        .prune
        .get("spec.prune", OPERATOR, gaps)
        .and_then(|p| p.retention.get("spec.prune.retention", OPERATOR, gaps))
    else {
        return BTreeMap::new();
    };
    [
        ("last", "keepLast", &retention.last),
        ("hourly", "keepHourly", &retention.hourly),
        ("daily", "keepDaily", &retention.daily),
        ("weekly", "keepWeekly", &retention.weekly),
        ("monthly", "keepMonthly", &retention.monthly),
        ("yearly", "keepYearly", &retention.yearly),
    ]
    .into_iter()
    .filter_map(|(period, key, count)| {
        let path = format!("spec.prune.retention.{key}");
        Some((period.to_owned(), *count.get(&path, OPERATOR, gaps)?))
    })
    .collect()
}

/// What a `Backup` takes of its own spec: the fields of a `Schedule`'s `spec.backup` that are not
/// timing.
const BACKUP_FIELDS: [&str; 14] = [
    "activeDeadlineSeconds",
    "backend",
    "clusterName",
    "failedJobsHistoryLimit",
    "keepJobs",
    "labelSelectors",
    "podConfigRef",
    "podSecurityContext",
    "promURL",
    "resources",
    "statsURL",
    "successfulJobsHistoryLimit",
    "tags",
    "volumes",
];

/// What a `Backup` or a `Restore` takes of the `Schedule`'s spec when the backup has none of its
/// own: the backend, Pod security context and Pod config.
const INHERITED: [&str; 3] = ["backend", "podSecurityContext", "podConfigRef"];

/// A field of an object's JSON that is set.
fn set<'a>(object: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    object?.get(key).filter(|v| !v.is_null())
}

/// The backend, Pod security context and Pod config that a `Backup` or a `Restore` of the schedule
/// takes: the backup's own, else the schedule's. The values are copied as they are.
fn inherited(spec: Option<&Value>) -> Map<String, Value> {
    let backup = set(spec, "backup");
    INHERITED
        .iter()
        .filter_map(|key| {
            let value = set(backup, key).or_else(|| set(spec, key))?;
            Some(((*key).to_owned(), value.clone()))
        })
        .collect()
}

/// A `Backup` that runs a `Schedule`'s backup once: its backup spec without the timing, with the
/// schedule-wide backend, Pod security context and Pod config when the backup has none.
fn run_now(schedule: &DynamicObject) -> Value {
    let spec = schedule.data.get("spec");
    let backup = set(spec, "backup");
    let mut out: Map<String, Value> = BACKUP_FIELDS
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), set(backup, key)?.clone())))
        .collect();
    out.extend(inherited(spec));
    json!({"apiVersion": "k8up.io/v1", "kind": "Backup", "spec": out})
}

/// A condition of a K8up object that is true.
struct Condition {
    kind: String,
    time: Option<Timestamp>,
    reason: String,
    message: String,
}

/// When a condition last changed. A time that is missing or does not read is a gap: the finish
/// time of a run decides which run is the latest, and the start time must not stand in for it.
fn transition_time(field: &Field<String>, gaps: &mut Vec<ViewGap>) -> Option<Timestamp> {
    let path = "status.conditions[].lastTransitionTime";
    let text = field.need(path, OPERATOR, gaps)?;
    text.parse()
        .map_err(|error| gaps.push(ViewGap::unread(path, OPERATOR, &error)))
        .ok()
}

/// How a `Backup` or a `Restore` went, from its true conditions [k8up-status].
struct Conditions(Vec<Condition>);

impl Conditions {
    /// The true conditions of `status`. A condition whose type does not read or whose status is
    /// missing or does not read, a true `Completed` without a reason, or a list that does not
    /// read, is a gap: what the object says is then not known.
    fn of(status: Option<&view::Status>, gaps: &mut Vec<ViewGap>) -> Self {
        let list = status
            .and_then(|s| s.conditions.get("status.conditions", OPERATOR, gaps))
            .map_or(&[][..], Vec::as_slice);
        let mut true_ones = Vec::new();
        for c in list {
            let kind = c.r#type.need("status.conditions[].type", OPERATOR, gaps);
            let status = c.status.need("status.conditions[].status", OPERATOR, gaps);
            if status.map(String::as_str) != Some("True") {
                continue;
            }
            let path = "status.conditions[].reason";
            let reason = if kind.map(String::as_str) == Some("Completed") {
                c.reason.need(path, OPERATOR, gaps)
            } else {
                c.reason.get(path, OPERATOR, gaps)
            };
            let message = c.message.get("status.conditions[].message", OPERATOR, gaps);
            true_ones.push(Condition {
                kind: kind.cloned().unwrap_or_default(),
                time: transition_time(&c.last_transition_time, gaps),
                reason: reason.cloned().unwrap_or_default(),
                message: message.cloned().unwrap_or_default(),
            });
        }
        Self(true_ones)
    }

    fn get(&self, kind: &str) -> Option<&Condition> {
        self.0.iter().find(|c| c.kind == kind)
    }
}

/// What K8up's objects of one namespace say about its claims. Runs are the newest ten.
///
/// A schedule is unreadable when its cron or its label selectors do not read, a run when its
/// label selectors or its conditions do not: which claims it covers, or how it went, is then not
/// known, and the claims it may cover are named.
#[must_use]
pub fn findings(
    namespace: &str,
    schedules: &[DynamicObject],
    backups: &[DynamicObject],
    volumes: &[Volume],
) -> Findings {
    let mut out = Findings::default();
    for object in schedules {
        if let Some(schedule) = schedule_row(namespace, object, volumes) {
            out.schedules.push(schedule);
        }
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    for object in backups {
        out.runs.push(run_row(namespace, object, volumes));
    }
    newest(&mut out.runs, 10);
    out
}

/// The row of a `Schedule` that schedules a backup; none for one that does not.
fn schedule_row(namespace: &str, object: &DynamicObject, volumes: &[Volume]) -> Option<Schedule> {
    let object_name = object.metadata.name.as_deref().unwrap_or_default();
    let unreadable = |unread: Vec<ViewGap>| Schedule {
        object: Some(SCHEDULES.object(namespace, object_name)),
        name: format!("{namespace}/{object_name}"),
        provider: MODULE.id.to_owned(),
        targets: may_cover(volumes),
        unread,
        coverage_unknown: true,
        ..Schedule::default()
    };
    let view = match read_or_gap::<view::Schedule>(object, OPERATOR) {
        Ok(view) => view,
        Err(gap) => return Some(unreadable(vec![gap])),
    };
    let mut gaps = Vec::new();
    let spec = spec_of(view.spec.as_ref(), &mut gaps);
    let backup = spec.and_then(|s| s.backup.get("spec.backup", OPERATOR, &mut gaps));
    let cron = backup
        .and_then(|b| b.schedule.get("spec.backup.schedule", OPERATOR, &mut gaps))
        .and_then(|c| filled(Some(c)));
    if gaps.is_empty() && cron.is_none() {
        return None;
    }
    let selectors = backup
        .and_then(|b| {
            b.label_selectors
                .get("spec.backup.labelSelectors", OPERATOR, &mut gaps)
        })
        .map_or(&[][..], Vec::as_slice);
    if !gaps.is_empty() {
        let name = object_name;
        return Some(unreadable(
            gaps.into_iter().map(|gap| gap.of(name)).collect(),
        ));
    }
    let spec = spec?;
    let mut unread = Vec::new();
    let backend = s3(spec, &mut unread);
    let destination = backend.map(|(endpoint, bucket)| repository(endpoint, bucket));
    let endpoint = backend.map(|(endpoint, _)| endpoint.to_owned());
    let retention = retention(spec, &mut unread);
    Some(Schedule {
        unread: unread.into_iter().map(|gap| gap.of(object_name)).collect(),
        coverage_unknown: false,
        object: Some(SCHEDULES.object(namespace, object_name)),
        name: format!("{namespace}/{object_name}"),
        provider: MODULE.id.to_owned(),
        cron: cron?,
        paused: false,
        targets: covered(selectors, volumes),
        note: None,
        destination,
        endpoint,
        retention,
        run_now: Some(run_now(object)),
    })
}

/// The `spec` of an object; a spec that is missing or null is a gap of `gaps`.
fn spec_of<'a, T>(spec: Option<&'a T>, gaps: &mut Vec<ViewGap>) -> Option<&'a T> {
    if spec.is_none() {
        gaps.push(ViewGap::unset("spec", OPERATOR));
    }
    spec
}

/// The row of a `Backup`.
fn run_row(namespace: &str, object: &DynamicObject, volumes: &[Volume]) -> Run {
    let object_name = object.metadata.name.clone().unwrap_or_default();
    let link = Some(BACKUPS.object(namespace, &object_name));
    let started_at = object.metadata.creation_timestamp.as_ref().map(|t| t.0);
    let unreadable = |unread: Vec<ViewGap>| Run {
        name: object_name.clone(),
        provider: MODULE.id.to_owned(),
        targets: may_cover(volumes),
        outcome: Outcome::Unknown,
        started_at,
        finished_at: None,
        message: None,
        restore_from: None,
        object: link.clone(),
        unread,
    };
    let view = match read_or_gap::<view::Backup>(object, OPERATOR) {
        Ok(view) => view,
        Err(gap) => return unreadable(vec![gap]),
    };
    let mut gaps = Vec::new();
    let selectors = spec_of(view.spec.as_ref(), &mut gaps)
        .and_then(|s| {
            s.label_selectors
                .get("spec.labelSelectors", OPERATOR, &mut gaps)
        })
        .map_or(&[][..], Vec::as_slice);
    let conditions = Conditions::of(view.status.as_ref(), &mut gaps);
    if !gaps.is_empty() {
        let name = &object_name;
        return unreadable(gaps.into_iter().map(|gap| gap.of(name)).collect());
    }
    let completed = conditions.get("Completed");
    let outcome = match completed.map(|c| c.reason.as_str()) {
        Some("Succeeded") => Outcome::Succeeded,
        Some("Failed") => Outcome::Failed,
        _ if conditions.get("Progressing").is_some() => Outcome::Running,
        _ if completed.is_none() && conditions.get("Ready").is_some() => Outcome::Running,
        _ => Outcome::Unknown,
    };
    Run {
        unread: Vec::new(),
        name: object_name.clone(),
        provider: MODULE.id.to_owned(),
        targets: covered(selectors, volumes),
        outcome,
        started_at,
        finished_at: completed.and_then(|c| c.time),
        message: completed
            .filter(|_| outcome == Outcome::Failed)
            .map(|c| c.message.clone())
            .filter(|m| !m.is_empty()),
        restore_from: None,
        object: link,
    }
}

/// A snapshot of a claim that can be restored.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VolumeSnapshot)]
pub struct SnapshotView {
    /// restic's ID.
    pub id: String,
    /// When it was taken.
    pub taken_at: Timestamp,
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
    /// How it went, as K8up reports it.
    pub outcome: Outcome,
    /// When it was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When it finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The replicas to start the workload again with, which Zeabur notes on a restore into the
    /// claim itself ([`REPLICAS`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i32>,
}

/// The annotation Zeabur puts on a restore into the claim itself: the replicas the workload had.
pub const REPLICAS: &str = "zeabur.com/replicas";

/// The `Schedule` made for `claim` alone, else one whose backups select the claim's label. A
/// schedule whose label selectors do not read might be that one: it is a gap of `gaps`.
#[must_use]
pub fn schedule_of<'a>(
    schedules: &'a [DynamicObject],
    claim: &str,
    gaps: &mut Vec<ViewGap>,
) -> Option<&'a DynamicObject> {
    let own = format!("{claim}-backup");
    if let Some(found) = schedules
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(own.as_str()))
    {
        return Some(found);
    }
    let mut found = None;
    for object in schedules {
        let view = match read_or_gap::<view::Schedule>(object, OPERATOR) {
            Ok(view) => view,
            Err(gap) => {
                gaps.push(gap);
                continue;
            }
        };
        let name = object.metadata.name.as_deref().unwrap_or_default();
        let mut own_gaps = Vec::new();
        let selectors = spec_of(view.spec.as_ref(), &mut own_gaps)
            .and_then(|s| s.backup.get("spec.backup", OPERATOR, &mut own_gaps))
            .and_then(|b| {
                b.label_selectors
                    .get("spec.backup.labelSelectors", OPERATOR, &mut own_gaps)
            })
            .map_or(&[][..], Vec::as_slice);
        gaps.extend(own_gaps.into_iter().map(|gap| gap.of(name)));
        let names_claim = selectors.iter().any(|selector| {
            selector
                .match_labels
                .as_ref()
                .and_then(|l| l.get(VOLUME_LABEL))
                .map(String::as_str)
                == Some(claim)
        });
        if names_claim && found.is_none() {
            found = Some(object);
        }
    }
    found
}

/// The snapshots of `claim` in the repository of `schedule`, newest first. A snapshot whose
/// fields do not read might be one of them: it is a gap of `gaps`.
#[must_use]
pub fn snapshots(
    objects: &[DynamicObject],
    schedule: &DynamicObject,
    claim: &str,
    gaps: &mut Vec<ViewGap>,
) -> Vec<SnapshotView> {
    let repository = match read_or_gap::<view::Schedule>(schedule, OPERATOR) {
        Ok(view) => {
            let mut own = Vec::new();
            let found =
                spec_of(view.spec.as_ref(), &mut own).and_then(|s| destination(s, &mut own));
            let name = schedule.metadata.name.as_deref().unwrap_or_default();
            gaps.extend(own.into_iter().map(|gap| gap.of(name)));
            found
        }
        Err(gap) => {
            gaps.push(gap);
            None
        }
    };
    let Some(repository) = repository else {
        return Vec::new();
    };
    let path = format!("/data/{claim}");
    let mut out = Vec::new();
    for object in objects {
        let Some(spec) = snapshot_spec(object, gaps) else {
            continue;
        };
        let name = object.metadata.name.as_deref().unwrap_or_default();
        let mut own = Vec::new();
        let in_repository = filled(spec.repository.get("spec.repository", OPERATOR, &mut own))
            .as_deref()
            == Some(repository.as_str());
        let paths = spec.paths.get("spec.paths", OPERATOR, &mut own);
        let id = filled(spec.id.get("spec.id", OPERATOR, &mut own));
        let date = spec.date.get("spec.date", OPERATOR, &mut own);
        let date_read = date.map(|d| d.parse::<Timestamp>());
        if let Some(Err(error)) = &date_read {
            own.push(ViewGap::unread("spec.date", OPERATOR, error));
        }
        gaps.extend(own.into_iter().map(|gap| gap.of(name)));
        if !in_repository || !paths.is_some_and(|p| p.contains(&path)) {
            continue;
        }
        if let (Some(id), Some(Ok(taken_at))) = (id, date_read) {
            out.push(SnapshotView { id, taken_at });
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.taken_at));
    out
}

/// The spec of a `Snapshot`; a spec that is missing or a view that fails as a whole is a gap of
/// `gaps`.
fn snapshot_spec(object: &DynamicObject, gaps: &mut Vec<ViewGap>) -> Option<view::SnapshotSpec> {
    match read_or_gap::<view::Snapshot>(object, OPERATOR) {
        Ok(view) => {
            let mut own = Vec::new();
            let spec = spec_of(view.spec.as_ref(), &mut own).is_some();
            let name = object.metadata.name.as_deref().unwrap_or_default();
            gaps.extend(own.into_iter().map(|gap| gap.of(name)));
            if spec { view.spec } else { None }
        }
        Err(gap) => {
            gaps.push(gap);
            None
        }
    }
}

/// A claim's backups in one repository, from its `Snapshot`s (see "Stored backups").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBackup {
    /// The claim.
    pub claim: String,
    /// The repository's S3 endpoint; absent for another backend.
    pub endpoint: Option<String>,
}

/// The claims' backups that `Snapshot` objects list, once per claim and repository.
///
/// A snapshot whose repository or paths do not read might hold a backup of any claim: it is a gap
/// of `gaps`, by the object's name.
#[must_use]
pub fn stored(snapshots: &[DynamicObject], gaps: &mut Vec<ViewGap>) -> Vec<StoredBackup> {
    let mut out: Vec<StoredBackup> = Vec::new();
    for snapshot in snapshots {
        let Some(spec) = snapshot_spec(snapshot, gaps) else {
            continue;
        };
        let name = snapshot.metadata.name.as_deref().unwrap_or_default();
        let mut own = Vec::new();
        let repository = spec.repository.get("spec.repository", OPERATOR, &mut own);
        let paths = spec.paths.get("spec.paths", OPERATOR, &mut own);
        gaps.extend(own.into_iter().map(|gap| gap.of(name)));
        let endpoint = repository
            .and_then(|r| r.strip_prefix("s3:"))
            .and_then(|r| r.rsplit_once('/'))
            .map(|(endpoint, _bucket)| endpoint)
            .filter(|e| !e.is_empty())
            .map(str::to_owned);
        let claims = paths
            .into_iter()
            .flatten()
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
    out
}

/// The `Restore`s of `claim`'s backups, by [`VOLUME_LABEL`], newest first. A restore whose
/// conditions or snapshot do not read is left out, and is a gap of `gaps`.
#[must_use]
pub fn restores(
    objects: &[DynamicObject],
    claim: &str,
    gaps: &mut Vec<ViewGap>,
) -> Vec<RestoreView> {
    let mut out: Vec<RestoreView> = Vec::new();
    for o in objects.iter().filter(|o| {
        o.metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(VOLUME_LABEL))
            .map(String::as_str)
            == Some(claim)
    }) {
        let name = o.metadata.name.clone().unwrap_or_default();
        let view = match read_or_gap::<view::Restore>(o, OPERATOR) {
            Ok(view) => view,
            Err(gap) => {
                gaps.push(gap);
                continue;
            }
        };
        let mut own = Vec::new();
        let conditions = Conditions::of(view.status.as_ref(), &mut own);
        let spec = spec_of(view.spec.as_ref(), &mut own);
        let snapshot = spec.and_then(|s| s.snapshot.get("spec.snapshot", OPERATOR, &mut own));
        let delete = spec.and_then(|s| s.delete.get("spec.delete", OPERATOR, &mut own));
        let into = spec
            .and_then(|s| {
                s.restore_method
                    .get("spec.restoreMethod", OPERATOR, &mut own)
            })
            .and_then(|m| {
                m.folder
                    .get("spec.restoreMethod.folder", OPERATOR, &mut own)
            })
            .and_then(|f| {
                f.claim_name
                    .get("spec.restoreMethod.folder.claimName", OPERATOR, &mut own)
            });
        if !own.is_empty() {
            gaps.extend(own.into_iter().map(|gap| gap.of(&name)));
            continue;
        }
        let completed = conditions.get("Completed");
        let outcome = match completed.map(|c| c.reason.as_str()) {
            Some("Succeeded") => Outcome::Succeeded,
            Some("Failed") => Outcome::Failed,
            _ => Outcome::Running,
        };
        out.push(RestoreView {
            name,
            snapshot: snapshot.cloned().unwrap_or_default(),
            into: filled(into),
            delete: delete == Some(&true),
            outcome,
            started_at: o.metadata.creation_timestamp.as_ref().map(|t| t.0),
            finished_at: completed.and_then(|c| c.time),
            message: completed
                .filter(|_| outcome == Outcome::Failed)
                .map(|c| c.message.clone())
                .filter(|m| !m.is_empty()),
            replicas: o
                .metadata
                .annotations
                .as_ref()
                .and_then(|a| a.get(REPLICAS))
                .and_then(|r| r.parse().ok()),
        });
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.started_at));
    out
}

/// A `Restore` with `schedule`'s backend and Pod security, labelled for `claim`, for the
/// snapshot and the method to be added. The values are copied from the schedule's JSON.
#[must_use]
pub fn restore_template(schedule: &DynamicObject, claim: &str) -> Value {
    json!({
        "apiVersion": "k8up.io/v1",
        "kind": "Restore",
        "metadata": {"labels": {VOLUME_LABEL: claim}},
        "spec": inherited(schedule.data.get("spec")),
    })
}

#[cfg(test)]
mod tests {
    use zeabur_model::ViewGapReason;

    use super::*;
    use crate::backups::ObjectLink;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn claim(name: &str, labels: &[(&str, &str)]) -> Volume {
        Volume {
            name: name.to_owned(),
            labels: labels
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            annotations: BTreeMap::from([(BACKUP_ANNOTATION.to_owned(), "true".to_owned())]),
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
                "labelSelectors": [{"matchLabels": {"zeabur.com/backup-volume": "uploads"}}]
            },
            "prune": {"schedule": "0 4 * * *",
                      "retention": {"keepLast": 5, "keepDaily": 7, "tags": ["x"]}}
        }));
        let found = findings("shop", &[schedule], &[], &[]);
        let schedule = &found.schedules[0];
        assert_eq!(
            schedule.destination.as_deref(),
            Some("s3:https://s3.test/b/shop/uploads")
        );
        assert_eq!(
            schedule.retention,
            BTreeMap::from([("daily".to_owned(), 7), ("last".to_owned(), 5)])
        );
        assert_eq!(
            schedule.run_now,
            Some(json!({
                "apiVersion": "k8up.io/v1", "kind": "Backup",
                "spec": {
                    "labelSelectors": [{"matchLabels": {"zeabur.com/backup-volume": "uploads"}}],
                    "backend": {
                        "repoPasswordSecretRef": {"name": "uploads-backup", "key": "RESTIC_PASSWORD"},
                        "s3": {"endpoint": "https://s3.test/", "bucket": "b/shop/uploads"}
                    },
                    "podSecurityContext": {"runAsUser": 0}
                }
            }))
        );
    }

    #[test]
    fn the_backend_of_a_backup_is_copied_as_it_is_even_when_it_has_fields_unknown_to_the_view() {
        let schedule = schedule(json!({
            "backend": {"s3": {"endpoint": "https://s3.test/", "bucket": "b"}},
            "podConfigRef": {"name": "pod-config"},
            "backup": {"schedule": "0 3 * * *",
                       "backend": {"s3": {"endpoint": "https://own/", "bucket": "own",
                                          "accessKeyIDSecretRef": {"name": "k", "key": "id"}},
                                   "newField": {"a": 1}}}
        }));
        let found = findings("shop", std::slice::from_ref(&schedule), &[], &[]);
        assert_eq!(
            found.schedules[0].run_now.as_ref().unwrap()["spec"],
            json!({
                "backend": {"s3": {"endpoint": "https://own/", "bucket": "own",
                                   "accessKeyIDSecretRef": {"name": "k", "key": "id"}},
                            "newField": {"a": 1}},
                "podConfigRef": {"name": "pod-config"}
            })
        );
        let template = restore_template(&schedule, "uploads");
        assert_eq!(
            template,
            json!({
                "apiVersion": "k8up.io/v1", "kind": "Restore",
                "metadata": {"labels": {VOLUME_LABEL: "uploads"}},
                "spec": {
                    "backend": {"s3": {"endpoint": "https://own/", "bucket": "own",
                                       "accessKeyIDSecretRef": {"name": "k", "key": "id"}},
                                "newField": {"a": 1}},
                    "podConfigRef": {"name": "pod-config"}
                }
            })
        );
    }

    #[test]
    fn a_schedule_whose_cron_does_not_read_is_unreadable_and_may_cover_every_annotated_claim() {
        let volumes = [claim("uploads", &[]), claim("cache", &[])];
        let found = findings(
            "shop",
            &[schedule(json!({"backup": {"schedule": 5}}))],
            &[],
            &volumes,
        );
        let row = &found.schedules[0];
        assert_eq!(row.unread.len(), 1, "{:?}", row.unread);
        let gap = &row.unread[0];
        assert_eq!(gap.path, "spec.backup.schedule");
        assert_eq!(gap.object.as_deref(), Some("uploads-backup"));
        assert!(matches!(gap.reason, ViewGapReason::Unread { .. }));
        assert_eq!(row.targets.len(), 2);
        assert_eq!(row.run_now, None);
    }

    #[test]
    fn a_schedule_whose_label_selectors_do_not_read_is_unreadable_not_a_schedule_of_every_claim() {
        let found = findings(
            "shop",
            &[schedule(
                json!({"backup": {"schedule": "0 3 * * *", "labelSelectors": "uploads"}}),
            )],
            &[],
            &[claim("uploads", &[])],
        );
        let gap = &found.schedules[0].unread[0];
        assert_eq!(gap.path, "spec.backup.labelSelectors");
        assert!(matches!(gap.reason, ViewGapReason::Unread { .. }));
    }

    #[test]
    fn a_spec_that_is_not_a_map_is_one_gap_at_the_root_and_the_other_rows_still_read() {
        let found = findings(
            "shop",
            &[
                schedule(json!("nope")),
                object(json!({
                    "apiVersion": "k8up.io/v1", "kind": "Schedule",
                    "metadata": {"name": "other", "namespace": "shop"},
                    "spec": {"backup": {"schedule": "0 3 * * *"}}
                })),
            ],
            &[],
            &[],
        );
        let odd = found
            .schedules
            .iter()
            .find(|s| s.name == "shop/uploads-backup")
            .unwrap();
        assert_eq!(odd.unread.len(), 1);
        assert_eq!(odd.unread[0].path, "");
        assert!(matches!(odd.unread[0].reason, ViewGapReason::Unread { .. }));
        let fine = found
            .schedules
            .iter()
            .find(|s| s.name == "shop/other")
            .unwrap();
        assert_eq!(fine.unread, Vec::new());
        assert_eq!(fine.cron, "0 3 * * *");
    }

    #[test]
    fn a_destination_or_retention_that_does_not_read_is_a_gap_and_the_schedule_still_covers() {
        let volumes = [claim("uploads", &[])];
        let found = findings(
            "shop",
            &[schedule(json!({
                "backend": {"s3": {"endpoint": 5, "bucket": "b"}},
                "backup": {"schedule": "0 3 * * *"},
                "prune": {"retention": {"keepLast": "five", "keepDaily": 7}}
            }))],
            &[],
            &volumes,
        );
        let row = &found.schedules[0];
        assert!(!row.coverage_unknown);
        assert_eq!(row.targets.len(), 1);
        assert_eq!(row.destination, None);
        assert_eq!(row.retention, BTreeMap::from([("daily".to_owned(), 7)]));
        let paths: Vec<&str> = row.unread.iter().map(|g| g.path.as_str()).collect();
        assert_eq!(
            paths,
            ["spec.backend.s3.endpoint", "spec.prune.retention.keepLast"]
        );
        assert!(
            row.unread
                .iter()
                .all(|g| matches!(g.reason, ViewGapReason::Unread { .. }))
        );
    }

    #[test]
    fn a_backup_or_restore_without_a_spec_is_a_gap_not_an_empty_selection() {
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-y", "namespace": "shop"},
            "status": {"conditions": [
                {"type": "Completed", "status": "True", "reason": "Succeeded",
                 "lastTransitionTime": "2026-10-14T02:01:00Z"}
            ]}
        }));
        let found = findings("shop", &[], &[backup], &[claim("uploads", &[])]);
        let run = &found.runs[0];
        assert_eq!(run.unread.len(), 1);
        assert_eq!(run.unread[0].path, "spec");
        assert_eq!(run.unread[0].reason, ViewGapReason::Unset);
        assert_eq!(run.outcome, Outcome::Unknown);

        let restore = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Restore",
            "metadata": {"name": "r", "namespace": "shop",
                         "labels": {VOLUME_LABEL: "uploads"}}
        }));
        let mut gaps = Vec::new();
        let listed = restores(&[restore], "uploads", &mut gaps);
        assert_eq!(listed.len(), 0);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].path, "spec");
    }

    #[test]
    fn a_condition_without_a_type_makes_the_run_unreadable() {
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-z", "namespace": "shop"},
            "spec": {},
            "status": {"conditions": [{"status": "True", "reason": "Succeeded",
                "message": "done", "lastTransitionTime": "2026-10-14T02:01:00Z"}]}
        }));
        let found = findings("shop", &[], &[backup], &[]);
        let gap = &found.runs[0].unread[0];
        assert_eq!(gap.path, "status.conditions[].type");
        assert_eq!(gap.reason, ViewGapReason::Unset);
    }

    #[test]
    fn a_condition_without_a_status_makes_the_run_unreadable() {
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-z", "namespace": "shop"},
            "spec": {},
            "status": {"conditions": [{"type": "Completed", "reason": "Succeeded"}]}
        }));
        let found = findings("shop", &[], &[backup], &[]);
        let gap = &found.runs[0].unread[0];
        assert_eq!(gap.path, "status.conditions[].status");
        assert_eq!(gap.reason, ViewGapReason::Unset);
    }

    #[test]
    fn a_true_completed_condition_without_a_reason_makes_the_run_unreadable() {
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-z", "namespace": "shop"},
            "spec": {},
            "status": {"conditions": [
                {"type": "Completed", "status": "True",
                 "lastTransitionTime": "2026-01-02T03:04:05Z"}
            ]}
        }));
        let found = findings("shop", &[], &[backup], &[]);
        let gap = &found.runs[0].unread[0];
        assert_eq!(gap.path, "status.conditions[].reason");
        assert_eq!(gap.reason, ViewGapReason::Unset);
    }

    #[test]
    fn a_true_completed_condition_without_a_reason_makes_the_restore_a_gap() {
        let restore = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Restore",
            "metadata": {"name": "r", "namespace": "shop",
                         "labels": {VOLUME_LABEL: "uploads"}},
            "spec": {"snapshot": "abc", "restoreMethod": {"folder": {"claimName": "uploads"}}},
            "status": {"conditions": [
                {"type": "Completed", "status": "True",
                 "lastTransitionTime": "2026-01-02T03:04:05Z"}
            ]}
        }));
        let mut gaps = Vec::new();
        let listed = restores(&[restore], "uploads", &mut gaps);
        assert!(listed.is_empty());
        assert_eq!(gaps[0].path, "status.conditions[].reason");
    }

    #[test]
    fn a_true_condition_without_a_time_makes_the_run_unreadable() {
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-z", "namespace": "shop"},
            "spec": {},
            "status": {"conditions": [
                {"type": "Completed", "status": "True", "reason": "Succeeded"}
            ]}
        }));
        let found = findings("shop", &[], &[backup], &[]);
        let gap = &found.runs[0].unread[0];
        assert_eq!(gap.path, "status.conditions[].lastTransitionTime");
        assert_eq!(gap.reason, ViewGapReason::Unset);
    }

    #[test]
    fn a_condition_time_that_does_not_read_makes_the_run_unreadable() {
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-x", "namespace": "shop"},
            "spec": {},
            "status": {"conditions": [
                {"type": "Completed", "status": "True", "reason": "Succeeded",
                 "lastTransitionTime": "yesterday"}
            ]}
        }));
        let found = findings("shop", &[], &[backup], &[]);
        let gap = &found.runs[0].unread[0];
        assert_eq!(gap.path, "status.conditions[].lastTransitionTime");
        assert!(matches!(gap.reason, ViewGapReason::Unread { .. }));
    }

    #[test]
    fn a_schedule_without_a_cron_schedules_no_backup() {
        let found = findings(
            "shop",
            &[schedule(json!({"prune": {"schedule": "0 4 * * *"}}))],
            &[],
            &[],
        );
        assert_eq!(found.schedules.len(), 0);
    }

    #[test]
    fn a_failed_backup_keeps_its_message() {
        let backup = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": "nightly-x", "namespace": "shop", "creationTimestamp": "2026-10-14T02:00:00Z"},
            "spec": {},
            "status": {"conditions": [
                {"type": "Completed", "status": "True", "reason": "Failed",
                 "message": "repository locked", "lastTransitionTime": "2026-10-14T02:01:00Z"}
            ]}
        }));
        let found = findings("shop", &[], &[backup], &[]);
        assert_eq!(found.runs[0].outcome, Outcome::Failed);
        assert_eq!(found.runs[0].message.as_deref(), Some("repository locked"));
        assert_eq!(
            found.runs[0].finished_at.map(|t| t.to_string()).as_deref(),
            Some("2026-10-14T02:01:00Z")
        );
    }

    #[test]
    fn a_backup_whose_conditions_do_not_read_is_unreadable_not_an_unknown_outcome() {
        let backup = |conditions: Value| {
            object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Backup",
                "metadata": {"name": "nightly-x", "namespace": "shop"},
                "spec": {}, "status": {"conditions": conditions}
            }))
        };
        for (conditions, path) in [
            (json!("Completed"), "status.conditions"),
            (
                json!([{"type": "Completed", "status": true}]),
                "status.conditions[].status",
            ),
        ] {
            let found = findings("shop", &[], &[backup(conditions)], &[claim("uploads", &[])]);
            let run = &found.runs[0];
            assert_eq!(run.unread.len(), 1, "{:?}", run.unread);
            assert_eq!(run.unread[0].path, path);
            assert!(matches!(run.unread[0].reason, ViewGapReason::Unread { .. }));
            assert_eq!(run.targets.len(), 1);
        }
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
        assert_eq!(
            found.schedules[0].object,
            Some(ObjectLink {
                namespace: "shop".to_owned(),
                group: "k8up.io".to_owned(),
                version: "v1".to_owned(),
                resource: "schedules".to_owned(),
                name: "nightly".to_owned(),
            })
        );
        assert_eq!(
            found.runs[0].object,
            Some(ObjectLink {
                namespace: "shop".to_owned(),
                group: "k8up.io".to_owned(),
                version: "v1".to_owned(),
                resource: "backups".to_owned(),
                name: "nightly-1".to_owned(),
            })
        );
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
    fn a_snapshot_without_a_spec_is_a_gap_not_an_absent_backup() {
        let bare = object(json!({
            "apiVersion": "k8up.io/v1", "kind": "Snapshot",
            "metadata": {"name": "eeeeeeee", "namespace": "shop"}
        }));
        let mut gaps = Vec::new();
        let found = stored(std::slice::from_ref(&bare), &mut gaps);
        assert_eq!(found.len(), 0);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].object.as_deref(), Some("eeeeeeee"));
        assert_eq!(gaps[0].path, "spec");
        assert_eq!(gaps[0].reason, ViewGapReason::Unset);
    }

    #[test]
    fn snapshots_list_the_stored_backups_of_each_claim_without_a_schedule() {
        let mut gaps = Vec::new();
        let stored = stored(
            &[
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
            ],
            &mut gaps,
        );
        let backup = |claim: &str, endpoint: Option<&str>| StoredBackup {
            claim: claim.to_owned(),
            endpoint: endpoint.map(str::to_owned),
        };
        assert_eq!(
            stored,
            [
                backup("uploads", Some("http://files-s3.shop.svc:9000")),
                backup("uploads", Some("https://s3.example.com")),
                backup("cache", None),
            ]
        );
        assert_eq!(gaps, Vec::new());
    }

    #[test]
    fn a_snapshot_whose_paths_do_not_read_is_a_gap_not_a_snapshot_of_nothing() {
        let mut gaps = Vec::new();
        let stored = stored(
            &[
                snapshot("aaaaaaaa", "s3:https://s3.test/b", json!("/data/uploads")),
                snapshot("bbbbbbbb", "s3:https://s3.test/b", json!(["/data/cache"])),
            ],
            &mut gaps,
        );
        assert_eq!(stored.len(), 1);
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert_eq!(gaps[0].path, "spec.paths");
        assert_eq!(gaps[0].object.as_deref(), Some("aaaaaaaa"));
        assert!(matches!(gaps[0].reason, ViewGapReason::Unread { .. }));
    }

    #[test]
    fn a_restore_whose_conditions_do_not_read_is_a_gap_and_the_others_list() {
        let restore = |name: &str, conditions: Value| {
            object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Restore",
                "metadata": {"name": name, "namespace": "shop", "labels": {VOLUME_LABEL: "uploads"}},
                "spec": {"snapshot": "aaaaaaaa", "delete": true,
                         "restoreMethod": {"folder": {"claimName": "uploads"}}},
                "status": {"conditions": conditions}
            }))
        };
        let mut gaps = Vec::new();
        let listed = restores(
            &[
                restore(
                    "good",
                    json!([{"type": "Completed", "status": "True", "reason": "Succeeded",
                 "lastTransitionTime": "2026-10-14T02:01:00Z"}]),
                ),
                restore("odd", json!({"Completed": true})),
            ],
            "uploads",
            &mut gaps,
        );
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "good");
        assert_eq!(listed[0].outcome, Outcome::Succeeded);
        assert!(listed[0].delete);
        assert_eq!(listed[0].into.as_deref(), Some("uploads"));
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert_eq!(gaps[0].path, "status.conditions");
        assert_eq!(gaps[0].object.as_deref(), Some("odd"));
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
        let mut gaps = Vec::new();
        let all = [broken, by_selector, schedule(json!({}))];
        let found = schedule_of(&all, "cache", &mut gaps);
        assert_eq!(
            found.and_then(|s| s.metadata.name.as_deref()),
            Some("shared")
        );
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert_eq!(gaps[0].path, "spec.backup.labelSelectors");
        assert_eq!(gaps[0].object.as_deref(), Some("broken"));
        let mut quiet = Vec::new();
        let own = schedule_of(&all, "uploads", &mut quiet);
        assert_eq!(
            own.and_then(|s| s.metadata.name.as_deref()),
            Some("uploads-backup")
        );
        assert_eq!(quiet, Vec::new());
    }

    #[test]
    fn the_snapshots_of_a_claim_are_those_of_the_schedules_repository_newest_first() {
        let schedule = schedule(json!({
            "backend": {"s3": {"endpoint": "https://s3.test/", "bucket": "b"}},
            "backup": {"schedule": "0 3 * * *"}
        }));
        let at = |id: &str, date: &str| {
            object(json!({
                "apiVersion": "k8up.io/v1", "kind": "Snapshot",
                "metadata": {"name": id},
                "spec": {"id": id, "date": date, "repository": "s3:https://s3.test/b",
                         "paths": ["/data/uploads"]}
            }))
        };
        let mut gaps = Vec::new();
        let listed = snapshots(
            &[
                at("old", "2026-10-01T03:00:00Z"),
                at("new", "2026-10-02T03:00:00Z"),
                snapshot("elsewhere", "s3:https://other/b", json!(["/data/uploads"])),
            ],
            &schedule,
            "uploads",
            &mut gaps,
        );
        assert_eq!(
            listed.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["new", "old"]
        );
        assert_eq!(gaps, Vec::new());
    }
}
