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

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{LocalObjectReference, PodSecurityContext};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zeabur_kube::DynamicObject;
use zeabur_model::adapters::selector::matches;

use crate::backups::{Findings, Outcome, Run, Schedule, Target, TargetKind, condition, newest};
use crate::{Module, Read, text, time};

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

/// The claims a backup spec at `pointer` covers.
fn covered(object: &DynamicObject, pointer: &str, volumes: &[Volume]) -> Vec<Target> {
    let selectors: Vec<LabelSelector> = object
        .data
        .pointer(&format!("{pointer}/labelSelectors"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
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

/// The S3 repository a `Schedule` writes to, as restic names it: `s3:<endpoint>/<bucket>`.
fn destination(schedule: &DynamicObject) -> Option<String> {
    let backend = backend(schedule)?;
    let endpoint = backend.pointer("/s3/endpoint")?.as_str()?;
    let bucket = backend.pointer("/s3/bucket")?.as_str()?;
    Some(format!("s3:{}/{bucket}", endpoint.trim_end_matches('/')))
}

/// The backend a `Schedule`'s backups use: the backup's own, else the schedule's.
fn backend(schedule: &DynamicObject) -> Option<&Value> {
    schedule
        .data
        .pointer("/spec/backup/backend")
        .or_else(|| schedule.data.pointer("/spec/backend"))
}

/// The prune's `keepLast`, `keepDaily`, … as `last`, `daily`, ….
fn retention(schedule: &DynamicObject) -> BTreeMap<String, i64> {
    let Some(Value::Object(retention)) = schedule.data.pointer("/spec/prune/retention") else {
        return BTreeMap::new();
    };
    retention
        .iter()
        .filter_map(|(key, value)| {
            let period = key.strip_prefix("keep")?;
            let count = value.as_i64()?;
            let mut chars = period.chars();
            let first = chars.next()?.to_ascii_lowercase();
            Some((format!("{first}{}", chars.as_str()), count))
        })
        .collect()
}

/// A `k8up.io/v1` object as Zeabur offers it to create.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct K8upObject<S> {
    api_version: &'static str,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<ObjectMeta>,
    spec: S,
}

/// The fields of a `Schedule` spec that its runs and restores copy [k8up-api].
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScheduleSpec {
    backend: Option<Value>,
    pod_security_context: Option<PodSecurityContext>,
    pod_config_ref: Option<LocalObjectReference>,
    #[serde(default)]
    backup: BackupSpec,
}

/// A `Schedule`'s backup spec, as a `Backup` spec without the timing.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backend: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pod_security_context: Option<PodSecurityContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pod_config_ref: Option<LocalObjectReference>,
    #[expect(dead_code, reason = "read to leave the timing out of a Backup")]
    #[serde(default, skip_serializing)]
    schedule: Option<String>,
    #[expect(dead_code, reason = "read to leave the timing out of a Backup")]
    #[serde(default, skip_serializing)]
    concurrent_runs_allowed: Option<bool>,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

/// A `Restore` spec with what Zeabur copies from the `Schedule`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestoreSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    backend: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pod_security_context: Option<PodSecurityContext>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pod_config_ref: Option<LocalObjectReference>,
}

fn schedule_spec(schedule: &DynamicObject) -> Result<ScheduleSpec, serde_json::Error> {
    schedule
        .data
        .get("spec")
        .map_or_else(|| Ok(ScheduleSpec::default()), ScheduleSpec::deserialize)
}

/// A `Backup` that runs a `Schedule`'s backup once: its backup spec without the timing, with the
/// schedule-wide backend, Pod security context and Pod config when the backup has none.
fn run_now(schedule: &DynamicObject) -> Result<Value, serde_json::Error> {
    let schedule = schedule_spec(schedule)?;
    let mut spec = schedule.backup;
    spec.backend = spec.backend.or(schedule.backend);
    spec.pod_security_context = spec.pod_security_context.or(schedule.pod_security_context);
    spec.pod_config_ref = spec.pod_config_ref.or(schedule.pod_config_ref);
    serde_json::to_value(K8upObject {
        api_version: "k8up.io/v1",
        kind: "Backup",
        metadata: None,
        spec,
    })
}

/// What K8up's objects of one namespace say about its claims. Runs are the newest ten.
#[must_use]
pub fn findings(
    namespace: &str,
    schedules: &[DynamicObject],
    backups: &[DynamicObject],
    volumes: &[Volume],
) -> Findings {
    let mut out = Findings::default();
    for schedule in schedules {
        let Some(cron) = text(schedule, "/spec/backup/schedule") else {
            continue;
        };
        let object_name = schedule.metadata.name.as_deref().unwrap_or_default();
        out.schedules.push(Schedule {
            object: Some(SCHEDULES.object(namespace, object_name)),
            name: format!("{namespace}/{object_name}"),
            provider: MODULE.id.to_owned(),
            cron,
            paused: false,
            targets: covered(schedule, "/spec/backup", volumes),
            note: None,
            destination: destination(schedule),
            endpoint: backend(schedule)
                .and_then(|b| b.pointer("/s3/endpoint"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            retention: retention(schedule),
            run_now: run_now(schedule).ok(),
        });
    }
    out.schedules.sort_by(|a, b| a.name.cmp(&b.name));
    for backup in backups {
        let completed = condition(backup, "Completed");
        let outcome = match completed.as_ref().and_then(|c| c.1.as_deref()) {
            Some("Succeeded") => Outcome::Succeeded,
            Some("Failed") => Outcome::Failed,
            _ if condition(backup, "Progressing").is_some() => Outcome::Running,
            _ if completed.is_none() && condition(backup, "Ready").is_some() => Outcome::Running,
            _ => Outcome::Unknown,
        };
        out.runs.push(Run {
            name: backup.metadata.name.clone().unwrap_or_default(),
            provider: MODULE.id.to_owned(),
            targets: covered(backup, "/spec", volumes),
            outcome,
            started_at: backup.metadata.creation_timestamp.as_ref().map(|t| t.0),
            finished_at: completed.as_ref().and_then(|c| c.0),
            message: completed
                .filter(|_| outcome == Outcome::Failed)
                .and_then(|c| c.2),
            restore_from: None,
            object: Some(BACKUPS.object(
                namespace,
                backup.metadata.name.as_deref().unwrap_or_default(),
            )),
        });
    }
    newest(&mut out.runs, 10);
    out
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

/// The `Schedule` made for `claim` alone, else one whose backups select the claim's label.
#[must_use]
pub fn schedule_of<'a>(schedules: &'a [DynamicObject], claim: &str) -> Option<&'a DynamicObject> {
    let own = format!("{claim}-backup");
    schedules
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(own.as_str()))
        .or_else(|| {
            schedules.iter().find(|s| {
                s.data
                    .pointer("/spec/backup/labelSelectors")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .any(|selector| {
                        selector
                            .get("matchLabels")
                            .and_then(|l| l.get(VOLUME_LABEL))
                            .and_then(Value::as_str)
                            == Some(claim)
                    })
            })
        })
}

/// The snapshots of `claim` in the repository of `schedule`, newest first.
#[must_use]
pub fn snapshots(
    objects: &[DynamicObject],
    schedule: &DynamicObject,
    claim: &str,
) -> Vec<SnapshotView> {
    let Some(repository) = destination(schedule) else {
        return Vec::new();
    };
    let path = format!("/data/{claim}");
    let mut out: Vec<SnapshotView> = objects
        .iter()
        .filter(|o| text(o, "/spec/repository").as_deref() == Some(repository.as_str()))
        .filter(|o| {
            o.data
                .pointer("/spec/paths")
                .and_then(Value::as_array)
                .is_some_and(|p| p.iter().any(|p| p == path.as_str()))
        })
        .filter_map(|o| {
            Some(SnapshotView {
                id: text(o, "/spec/id")?,
                taken_at: time(o, "/spec/date")?,
            })
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.taken_at));
    out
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
#[must_use]
pub fn stored(snapshots: &[DynamicObject]) -> Vec<StoredBackup> {
    let mut out: Vec<StoredBackup> = Vec::new();
    for snapshot in snapshots {
        let repository = text(snapshot, "/spec/repository");
        let endpoint = repository
            .as_deref()
            .and_then(|r| r.strip_prefix("s3:"))
            .and_then(|r| r.rsplit_once('/'))
            .map(|(endpoint, _bucket)| endpoint)
            .filter(|e| !e.is_empty())
            .map(str::to_owned);
        let claims = snapshot
            .data
            .pointer("/spec/paths")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str()?.strip_prefix("/data/"))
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

/// The `Restore`s of `claim`'s backups, by [`VOLUME_LABEL`], newest first.
#[must_use]
pub fn restores(objects: &[DynamicObject], claim: &str) -> Vec<RestoreView> {
    let mut out: Vec<RestoreView> = objects
        .iter()
        .filter(|o| {
            o.metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(VOLUME_LABEL))
                .map(String::as_str)
                == Some(claim)
        })
        .map(|o| {
            let completed = condition(o, "Completed");
            let outcome = match completed.as_ref().and_then(|c| c.1.as_deref()) {
                Some("Succeeded") => Outcome::Succeeded,
                Some("Failed") => Outcome::Failed,
                _ => Outcome::Running,
            };
            RestoreView {
                name: o.metadata.name.clone().unwrap_or_default(),
                snapshot: text(o, "/spec/snapshot").unwrap_or_default(),
                into: text(o, "/spec/restoreMethod/folder/claimName"),
                delete: o.data.pointer("/spec/delete").and_then(Value::as_bool) == Some(true),
                outcome,
                started_at: o.metadata.creation_timestamp.as_ref().map(|t| t.0),
                finished_at: completed.as_ref().and_then(|c| c.0),
                message: completed
                    .filter(|_| outcome == Outcome::Failed)
                    .and_then(|c| c.2),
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
    out
}

/// A `Restore` with `schedule`'s backend and Pod security, labelled for `claim`, for the
/// snapshot and the method to be added.
///
/// # Errors
///
/// When `schedule`'s spec is not a K8up `Schedule` spec.
pub fn restore_template(schedule: &DynamicObject, claim: &str) -> Result<Value, serde_json::Error> {
    let schedule = schedule_spec(schedule)?;
    serde_json::to_value(K8upObject {
        api_version: "k8up.io/v1",
        kind: "Restore",
        metadata: Some(ObjectMeta {
            labels: Some(BTreeMap::from([(
                VOLUME_LABEL.to_owned(),
                claim.to_owned(),
            )])),
            ..ObjectMeta::default()
        }),
        spec: RestoreSpec {
            backend: schedule.backup.backend.or(schedule.backend),
            pod_security_context: schedule
                .backup
                .pod_security_context
                .or(schedule.pod_security_context),
            pod_config_ref: schedule.backup.pod_config_ref.or(schedule.pod_config_ref),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_schedule_names_its_repository_retention_and_a_backup_that_runs_it_once() {
        let schedule = object(serde_json::json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "uploads-backup", "namespace": "shop"},
            "spec": {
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
            }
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
            Some(serde_json::json!({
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
    fn a_failed_backup_keeps_its_message() {
        let backup = object(serde_json::json!({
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
    fn each_schedule_and_run_names_its_own_object() {
        use crate::backups::ObjectLink;
        let schedule = object(serde_json::json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "nightly", "namespace": "shop"},
            "spec": {"backup": {"schedule": "0 3 * * *"}}
        }));
        let backup = object(serde_json::json!({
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

    #[test]
    fn snapshots_list_the_stored_backups_of_each_claim_without_a_schedule() {
        let snapshot = |id: &str, repository: &str, paths: Value| -> DynamicObject {
            serde_json::from_value(serde_json::json!({
                "apiVersion": "k8up.io/v1", "kind": "Snapshot",
                "metadata": {"name": id, "namespace": "shop"},
                "spec": {"id": id, "date": "2026-10-01T03:00:00Z",
                         "repository": repository, "paths": paths}
            }))
            .unwrap()
        };
        let stored = stored(&[
            snapshot(
                "aaaaaaaa",
                "s3:http://files-s3.shop.svc:9000/backups",
                serde_json::json!(["/data/uploads"]),
            ),
            snapshot(
                "bbbbbbbb",
                "s3:http://files-s3.shop.svc:9000/backups",
                serde_json::json!(["/data/uploads"]),
            ),
            snapshot(
                "cccccccc",
                "s3:https://s3.example.com/shop",
                serde_json::json!(["/data/uploads"]),
            ),
            snapshot("dddddddd", "b2:shop:/", serde_json::json!(["/data/cache"])),
            snapshot(
                "eeeeeeee",
                "s3:http://files-s3:9000/backups",
                serde_json::json!(["/shop-db-0-mysql"]),
            ),
        ]);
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
    }
}
