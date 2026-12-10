//! Backing a volume up on a schedule with K8up, as the plan opens the changes of the forms:
//!
//! - `backUpVolume`: the changes that back the claim up to an S3 bucket: a Secret with the bucket's
//!   keys and the restic repository's password, a `PodConfig` when the pods may not run as root,
//!   the claim labelled for selection, and a `Schedule` that backs up that claim alone and prunes
//!   by its retention [k8up-api].
//! - `stopVolumeBackups`: the deletes of the claim's own `Schedule` and its `PodConfig`.
//! - `backUpVolumeNow`: a `Backup` that runs the claim's schedule once.
//!
//! [k8up-api]: https://docs.k8up.io/k8up/2.16/references/api-reference.html

use std::collections::BTreeMap;

use serde::Serialize;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{
    Capabilities, Container, EnvFromSource, LocalObjectReference, PersistentVolumeClaim,
    PodSecurityContext, SeccompProfile, Secret, SecretEnvSource, SecretKeySelector,
    SecurityContext,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_modules::k8up::crd::{
    Backend, BackupSpec, PodConfig, PodConfigPodSpec, PodConfigSpec, PodConfigTemplate, Prune,
    Retention, S3, Schedule, ScheduleBackup, ScheduleSpec,
};
use zeabur_modules::k8up::{self, BACKUP_ANNOTATION, VOLUME_LABEL};
use zeabur_plan::{
    BackupKeys, BackupTime, BackupUser, Change, CopyS3KeysChange, LabelVolumeChange, Random,
    RandomEncoding, ResourceRef, VolumeBackupForm,
};

use super::backups::read_all;
use crate::error::{ApiError, get_read, read_problem};

/// The key of the restic repository's password in the Secret.
const PASSWORD: &str = "RESTIC_PASSWORD";
const ACCESS_KEY_ID: &str = "AWS_ACCESS_KEY_ID";
const SECRET_ACCESS_KEY: &str = "AWS_SECRET_ACCESS_KEY";
/// The region, which restic reads from the job's variables.
const REGION: &str = "AWS_DEFAULT_REGION";

/// The longest label value, which the claim's name is.
const LABEL_VALUE_MAX: usize = 63;

const DAY: u32 = 24 * 60;
const WEEK: u32 = 7 * DAY;

/// The time as five cron fields.
fn cron(time: BackupTime) -> String {
    let day = if time.weekly {
        time.day.to_string()
    } else {
        "*".to_owned()
    };
    format!("{} {} * * {day}", time.minute % 60, time.minute / 60)
}

/// The time `minutes` later, onto the next day after midnight.
const fn later(time: BackupTime, minutes: u32) -> BackupTime {
    let at = (time.day * DAY + time.minute + minutes) % WEEK;
    BackupTime {
        weekly: time.weekly,
        day: at / DAY,
        minute: at % DAY,
    }
}

pub(super) fn refused(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

pub(super) fn internal(what: &str, error: &serde_json::Error) -> ApiError {
    ApiError::from(Problem::new(
        Kind::Internal,
        format!("Zeabur could not write the {what}: {error}"),
    ))
}

/// A `create` of `object`, a `what`.
pub(super) fn created(object: &impl Serialize, what: &str) -> Result<Change, ApiError> {
    serde_json::to_value(object)
        .map(|object| Change::Create {
            object,
            yaml: None,
            generate: BTreeMap::new(),
        })
        .map_err(|e| internal(what, &e))
}

/// Refuses a form whose values K8up or restic cannot use.
fn check(claim: &str, form: &VolumeBackupForm) -> Result<(), ApiError> {
    if claim.len() > LABEL_VALUE_MAX {
        return Err(refused(format!(
            "Claim {claim} has a name longer than {LABEL_VALUE_MAX} characters, so no label selects it."
        )));
    }
    let endpoint = form.endpoint.trim();
    if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
        return Err(refused(format!(
            "{endpoint:?} is not an http or https URL."
        )));
    }
    if form.bucket.trim().is_empty() {
        return Err(refused("The backups need a bucket.".to_owned()));
    }
    if let BackupKeys::Typed {
        access_key,
        secret_key,
    } = &form.keys
        && (access_key.trim().is_empty() || secret_key.trim().is_empty())
    {
        return Err(refused(
            "The backups need both keys of the bucket.".to_owned(),
        ));
    }
    if form.time.day > 6 || form.time.minute >= DAY {
        return Err(refused(
            "The time is a day from 0 to 6 and a minute before midnight.".to_owned(),
        ));
    }
    if !(1..=365).contains(&form.keep_days) || form.keep_last > 100 || form.keep_weekly > 520 {
        return Err(refused(
            "Keep 1 to 365 days, at most 100 last and 520 weekly backups.".to_owned(),
        ));
    }
    Ok(())
}

/// The bucket and folder, as K8up's `bucket` field takes them: restic reads a path after it.
fn repository(form: &VolumeBackupForm, project: &str, claim: &str) -> String {
    let folder = form.path.trim().trim_matches('/');
    let folder = if folder.is_empty() {
        format!("{project}/{claim}")
    } else {
        folder.to_owned()
    };
    format!("{}/{folder}", form.bucket.trim())
}

fn key_of(secret: &str, key: &str) -> SecretKeySelector {
    SecretKeySelector {
        name: secret.to_owned(),
        key: key.to_owned(),
        optional: None,
    }
}

/// The Secret `name` with the bucket's keys, the repository's password and the region: a
/// `create` with typed keys, a `copyS3Keys` with a destination's. The apply makes the password.
fn keys_secret(name: &str, form: &VolumeBackupForm) -> Result<Change, ApiError> {
    let generate = BTreeMap::from([(
        PASSWORD.to_owned(),
        Random {
            bytes: 16,
            encoding: RandomEncoding::Base64url,
        },
    )]);
    let mut values = BTreeMap::new();
    let region = form.region.trim();
    if !region.is_empty() {
        values.insert(REGION.to_owned(), region.to_owned());
    }
    let destination = match &form.keys {
        BackupKeys::Typed {
            access_key,
            secret_key,
        } => {
            values.insert(ACCESS_KEY_ID.to_owned(), access_key.trim().to_owned());
            values.insert(SECRET_ACCESS_KEY.to_owned(), secret_key.trim().to_owned());
            None
        }
        BackupKeys::Destination { name } => Some(name.clone()),
    };
    let object = serde_json::to_value(Secret {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            ..ObjectMeta::default()
        },
        type_: Some("Opaque".to_owned()),
        string_data: Some(values),
        ..Secret::default()
    })
    .map_err(|e| internal("Secret", &e))?;
    Ok(match destination {
        None => Change::Create {
            object,
            yaml: None,
            generate,
        },
        Some(destination) => Change::CopyS3Keys(CopyS3KeysChange {
            destination,
            object,
            access_key_id: ACCESS_KEY_ID.to_owned(),
            secret_access_key: SECRET_ACCESS_KEY.to_owned(),
            generate,
        }),
    })
}

/// A `PodConfig` that K8up merges into its pods, so they meet the restricted Pod Security level
/// as `user`, `group` and `fs_group`.
fn restricted_pods(
    name: &str,
    user: Option<i64>,
    group: Option<i64>,
    fs_group: Option<i64>,
) -> PodConfig {
    PodConfig::new(
        name,
        PodConfigSpec {
            template: Some(PodConfigTemplate {
                spec: Some(PodConfigPodSpec {
                    security_context: Some(PodSecurityContext {
                        run_as_non_root: Some(true),
                        run_as_user: user,
                        run_as_group: group,
                        fs_group,
                        fs_group_change_policy: fs_group.map(|_| "OnRootMismatch".to_owned()),
                        seccomp_profile: Some(SeccompProfile {
                            type_: "RuntimeDefault".to_owned(),
                            ..SeccompProfile::default()
                        }),
                        ..PodSecurityContext::default()
                    }),
                    containers: vec![Container {
                        name: "backup".to_owned(),
                        security_context: Some(SecurityContext {
                            allow_privilege_escalation: Some(false),
                            capabilities: Some(Capabilities {
                                drop: Some(vec!["ALL".to_owned()]),
                                ..Capabilities::default()
                            }),
                            ..SecurityContext::default()
                        }),
                        ..Container::default()
                    }],
                }),
            }),
        },
    )
}

/// The `Schedule` `name` that backs up the claim labelled `claim` with the keys of the Secret
/// `name`, and prunes an hour later.
fn schedule(name: &str, project: &str, claim: &str, form: &VolumeBackupForm) -> Schedule {
    let secret = name;
    let root = form.run_as == BackupUser::Root;
    Schedule::new(
        name,
        ScheduleSpec {
            backend: Some(Backend {
                repo_password_secret_ref: Some(key_of(secret, PASSWORD)),
                env_from: (!form.region.trim().is_empty()).then(|| {
                    vec![EnvFromSource {
                        secret_ref: Some(SecretEnvSource {
                            name: secret.to_owned(),
                            optional: None,
                        }),
                        ..EnvFromSource::default()
                    }]
                }),
                s3: Some(S3 {
                    endpoint: Some(form.endpoint.trim().trim_end_matches('/').to_owned()),
                    bucket: Some(repository(form, project, claim)),
                    access_key_id_secret_ref: Some(key_of(secret, ACCESS_KEY_ID)),
                    secret_access_key_secret_ref: Some(key_of(secret, SECRET_ACCESS_KEY)),
                    other: serde_json::Map::new(),
                }),
                other: serde_json::Map::new(),
            }),
            pod_security_context: root.then(|| PodSecurityContext {
                run_as_user: Some(0),
                ..PodSecurityContext::default()
            }),
            pod_config_ref: (!root).then(|| LocalObjectReference {
                name: name.to_owned(),
            }),
            backup: Some(ScheduleBackup {
                schedule: Some(cron(form.time)),
                run: BackupSpec {
                    label_selectors: vec![LabelSelector {
                        match_labels: Some(BTreeMap::from([(
                            VOLUME_LABEL.to_owned(),
                            claim.to_owned(),
                        )])),
                        match_expressions: None,
                    }],
                    ..BackupSpec::default()
                },
            }),
            prune: Some(Prune {
                schedule: Some(cron(later(form.time, 60))),
                retention: Some(Retention {
                    keep_last: Some(i64::from(form.keep_last)),
                    keep_hourly: None,
                    keep_daily: Some(i64::from(form.keep_days)),
                    keep_weekly: Some(i64::from(form.keep_weekly)),
                    keep_monthly: None,
                    keep_yearly: None,
                }),
            }),
        },
    )
}

/// The changes that back the claim of `form` up on a schedule: the Secret `<claim>-backup` with
/// the keys and a restic password the apply makes, a `PodConfig` when the pods do not run as root,
/// the claim labelled and annotated for K8up, and the `Schedule` `<claim>-backup`.
pub(crate) fn open(project: &str, form: &VolumeBackupForm) -> Result<Vec<Change>, ApiError> {
    let claim = &form.claim;
    check(claim, form)?;
    let name = k8up::schedule_name(claim);
    let mut changes = vec![keys_secret(&name, form)?];
    if let BackupUser::User {
        user,
        group,
        fs_group,
    } = form.run_as
    {
        changes.push(created(
            &restricted_pods(&name, user, group, fs_group),
            "K8up PodConfig",
        )?);
    }
    changes.push(Change::LabelVolume(LabelVolumeChange {
        claim: claim.clone(),
        labels: BTreeMap::from([(VOLUME_LABEL.to_owned(), claim.clone())]),
        annotations: BTreeMap::from([(BACKUP_ANNOTATION.to_owned(), "true".to_owned())]),
    }));
    changes.push(created(
        &schedule(&name, project, claim, form),
        "K8up Schedule",
    )?);
    Ok(changes)
}

/// A `404`: `project` has no `what` that the person can see.
pub(super) fn missing(project: &str, what: &str) -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        format!("Project {project} has no {what}, or you cannot see it."),
    ))
}

/// A `delete` of `name`, a `k8up.io/v1` `resource`.
fn deleted(resource: &str, name: String) -> Change {
    Change::Delete {
        resource: ResourceRef {
            group: "k8up.io".to_owned(),
            version: "v1".to_owned(),
            resource: resource.to_owned(),
        },
        name,
        resource_version: None,
        owned: false,
        with: None,
    }
}

/// The changes that stop the backups of `claim`, read as the person: the delete of the claim's own
/// `Schedule`, and of the `PodConfig` it names. The Secret stays: its password restores the
/// backups taken.
pub(crate) async fn open_stop(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
) -> Result<Vec<Change>, ApiError> {
    let name = k8up::schedule_name(claim);
    let object = cluster
        .find_object(&k8up::SCHEDULES.resource(), Some(project), &name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("backup schedule {name}"),
                get_read(
                    k8up::SCHEDULES.group,
                    k8up::SCHEDULES.resource,
                    Some(project),
                    &name,
                ),
            )
        })?
        .ok_or_else(|| missing(project, &format!("backup schedule {name}")))?;
    // A schedule that does not read names no PodConfig that Zeabur knows of; it still goes.
    let pod_config = zeabur_modules::try_parsed(&object)
        .ok()
        .and_then(|schedule| k8up::pod_config(&schedule));
    let mut changes = vec![deleted(k8up::SCHEDULES.resource, name)];
    changes.extend(pod_config.map(|name| deleted("podconfigs", name)));
    Ok(changes)
}

/// `<claim>-<UTC time to the second>`.
pub(super) fn backup_name(claim: &str, now: Timestamp) -> String {
    format!("{claim}-{}", now.strftime("%Y%m%d-%H%M%S"))
}

/// The change that backs `claim` up now, read as the person: a `Backup` that runs once the
/// schedule that covers the claim, as the project's backups show it.
pub(crate) async fn open_now(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
    now: Timestamp,
) -> Result<Change, ApiError> {
    let source = cluster
        .find::<PersistentVolumeClaim>(Some(project), claim)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("claim {claim}"),
                get_read("", "persistentvolumeclaims", Some(project), claim),
            )
        })?
        .ok_or_else(|| missing(project, &format!("claim {claim}")))?;
    let [schedules] = read_all(cluster, [&k8up::SCHEDULES], Some(project), &mut Vec::new())
        .await
        .map_err(|e| ApiError::from(e.into_problem(&format!("backups of {project}"))))?
        .map_err(|status| {
            ApiError::from(Problem::new(
                Kind::from_status(&status.reason, status.code),
                status.message,
            ))
        })?;
    let volume = k8up::Volume {
        name: claim.to_owned(),
        labels: source.metadata.labels.unwrap_or_default(),
        annotations: source.metadata.annotations.unwrap_or_default(),
    };
    let schedule = k8up::covering_schedule(&schedules, &volume)
        .ok_or_else(|| missing(project, &format!("backup schedule of claim {claim}")))?;
    let backup = k8up::backup(&schedule, &backup_name(claim, now));
    created(&backup, "K8up Backup")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prune_runs_an_hour_after_the_backup_across_midnight() {
        let late = BackupTime {
            weekly: true,
            day: 6,
            minute: 23 * 60 + 30,
        };
        assert_eq!(cron(late), "30 23 * * 6");
        assert_eq!(cron(later(late, 60)), "30 0 * * 0");
        let daily = BackupTime {
            weekly: false,
            day: 0,
            minute: 3 * 60,
        };
        assert_eq!(cron(later(daily, 60)), "0 4 * * *");
    }

    #[test]
    fn a_backup_is_named_for_the_claim_and_the_utc_second() {
        let now: Timestamp = "2026-12-08T09:05:03.250Z".parse().unwrap();
        assert_eq!(backup_name("data", now), "data-20261208-090503");
    }

    /// A destination's keys are copied at apply: the Secret holds the region, and the apply
    /// copies the keys and makes the password.
    #[test]
    fn keys_of_a_destination_are_copied_at_apply() {
        let form: VolumeBackupForm = serde_json::from_value(serde_json::json!({
            "claim": "data", "endpoint": "https://s3.test/", "bucket": "backups", "region": "eu",
            "keys": {"type": "destination", "name": "r2"},
            "time": {"weekly": false, "day": 0, "minute": 180},
            "keepDays": 7, "keepLast": 3, "keepWeekly": 4, "as": {"type": "root"}
        }))
        .unwrap();
        let changes = open("shop", &form).unwrap();
        let copy = serde_json::to_value(&changes[0]).unwrap();
        assert_eq!(copy["op"], "copyS3Keys", "{copy}");
        assert_eq!(copy["destination"], "r2");
        assert_eq!(copy["accessKeyId"], "AWS_ACCESS_KEY_ID");
        assert_eq!(copy["object"]["stringData"]["AWS_DEFAULT_REGION"], "eu");
        assert_eq!(copy["object"]["stringData"].get("AWS_ACCESS_KEY_ID"), None);
        assert_eq!(copy["object"]["stringData"].get("RESTIC_PASSWORD"), None);
        assert_eq!(copy["generate"]["RESTIC_PASSWORD"]["encoding"], "base64url");
    }
}
