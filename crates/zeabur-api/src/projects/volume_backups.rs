//! Backing a volume up on a schedule with K8up:
//!
//! - `POST /projects/{p}/volumes/{claim}/backups/plan`: the changes that back the claim up to an S3
//!   bucket: a Secret with the bucket's keys and the restic repository's password, a `PodConfig`
//!   when the pods may not run as root, the claim labelled for selection, and a `Schedule` that
//!   backs up that claim alone and prunes by its retention [k8up-api].
//! - `POST /projects/{p}/volumes/{claim}/backups/stop/plan`: the delete of the `Schedule` that
//!   backs up the claim alone. The Secret and the `PodConfig` stay: a restore needs them.
//! - `POST /projects/{p}/volumes/{claim}/backups/now/plan`: a `Backup` that runs the claim's
//!   schedule once.
//!
//! Nothing is written.
//!
//! [k8up-api]: https://docs.k8up.io/k8up/2.16/references/api-reference.html

use std::collections::BTreeMap;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{
    Capabilities, Container, EnvFromSource, LocalObjectReference, PersistentVolumeClaim,
    PodSecurityContext, SeccompProfile, Secret, SecretEnvSource, SecretKeySelector,
    SecurityContext,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, DynamicObject};
use zeabur_modules::database_backups::Time;
use zeabur_modules::k8up::crd::{
    Backend, BackupSpec, PodConfig, PodConfigPodSpec, PodConfigSpec, PodConfigTemplate, Prune,
    Retention, S3, Schedule, ScheduleBackup, ScheduleSpec,
};
use zeabur_modules::k8up::{self, BACKUP_ANNOTATION, REPOSITORY_ANNOTATION, VOLUME_LABEL};
use zeabur_modules::try_parsed;
use zeabur_plan::{
    Change, CopyS3KeysChange, DataEdit, DataKind, Draft, LabelVolumeChange, Random, RandomEncoding,
    ResourceRef,
};

use super::backups::read_all;
use super::database_changes::{unread, write_object};
use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// The key of the restic repository's password in the Secret.
const PASSWORD: &str = "RESTIC_PASSWORD";
const ACCESS_KEY_ID: &str = "AWS_ACCESS_KEY_ID";
const SECRET_ACCESS_KEY: &str = "AWS_SECRET_ACCESS_KEY";
/// The region, which restic reads from the job's variables.
pub(super) const REGION: &str = "AWS_DEFAULT_REGION";

/// The longest label value, which the claim's name is.
const LABEL_VALUE_MAX: usize = 63;

/// A schedule of backups of one claim, to an S3 bucket.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VolumeBackupForm {
    /// The bucket's endpoint: an `http` or `https` URL.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The folder in the bucket; `<project>/<claim>` when empty.
    #[serde(default)]
    pub path: String,
    /// The bucket's region; the store's default when empty.
    #[serde(default)]
    pub region: String,
    /// The bucket's keys.
    pub keys: BackupKeys,
    /// When the backups run.
    pub time: Time,
    /// One backup a day, for this many days.
    #[schema(minimum = 1, maximum = 365)]
    pub keep_days: u32,
    /// The newest backups to keep, whatever their age.
    #[schema(maximum = 100)]
    pub keep_last: u32,
    /// One backup a week, for this many weeks.
    #[schema(maximum = 520)]
    pub keep_weekly: u32,
    /// Who the backup and prune pods run as.
    #[serde(rename = "as")]
    pub run_as: BackupUser,
}

/// The keys of the bucket.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BackupKeys {
    /// Keys the person typed.
    #[serde(rename_all = "camelCase")]
    Typed {
        /// The access key ID.
        access_key: String,
        /// The secret access key.
        secret_key: String,
    },
    /// The keys of a saved S3 destination, which the apply copies.
    Destination {
        /// The destination's name.
        name: String,
    },
}

/// Who K8up's backup and prune pods run as: the service's own user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BackupUser {
    /// Root, which reads every file.
    Root,
    /// Not root: the service's user, group and `fsGroup`, the image's when absent.
    #[serde(rename_all = "camelCase")]
    User {
        /// The user ID.
        #[serde(default)]
        user: Option<i64>,
        /// The group ID.
        #[serde(default)]
        group: Option<i64>,
        /// The `fsGroup`.
        #[serde(default)]
        fs_group: Option<i64>,
    },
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
            copy_from: None,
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
    if form.time.day > 6 || form.time.minute >= 24 * 60 {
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

/// The label of what is made to back `claim` up, and of the claim itself.
fn made_for(claim: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(VOLUME_LABEL.to_owned(), claim.to_owned())])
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

/// Whether the Secret `name` of earlier backups has the repository's password, read as the person.
/// One the person may not read counts as none: its creation is then refused.
async fn has_password(cluster: &dyn Cluster, project: &str, name: &str) -> Result<bool, ApiError> {
    match cluster.find::<Secret>(Some(project), name).await {
        Ok(secret) => Ok(secret
            .and_then(|s| s.data)
            .is_some_and(|data| data.contains_key(PASSWORD))),
        Err(e) if e.is_refused() => Ok(false),
        Err(e) => Err(read_problem(
            e,
            &format!("Secret {name}"),
            get_read("", "secrets", Some(project), name),
        )),
    }
}

/// The Secret `name` with the bucket's keys, the repository's password and the region: a
/// `create` with typed keys, or an edit of them when earlier backups left the Secret; a
/// `copyS3Keys` with a destination's. The apply makes the password, and keeps the one of earlier
/// backups, which opens them.
fn keys_secret(name: &str, form: &VolumeBackupForm, kept: bool) -> Result<Change, ApiError> {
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
    if kept && destination.is_none() {
        return Ok(Change::Data {
            resource_version: None,
            kind: DataKind::Secret,
            name: name.to_owned(),
            changes: values
                .into_iter()
                .map(|(key, value)| DataEdit {
                    op: "set".to_owned(),
                    key,
                    value: Some(value),
                })
                .collect(),
        });
    }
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
            copy_from: None,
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

/// The backend of the backups in `bucket`, a bucket and folder, of `endpoint`, with the keys of the
/// Secret `secret`, which has the region too when `region`.
pub(super) fn backend(endpoint: &str, bucket: &str, secret: &str, region: bool) -> Backend {
    Backend {
        repo_password_secret_ref: Some(key_of(secret, PASSWORD)),
        env_from: region.then(|| {
            vec![EnvFromSource {
                secret_ref: Some(SecretEnvSource {
                    name: secret.to_owned(),
                    optional: None,
                }),
                ..EnvFromSource::default()
            }]
        }),
        s3: Some(S3 {
            endpoint: Some(endpoint.to_owned()),
            bucket: Some(bucket.to_owned()),
            access_key_id_secret_ref: Some(key_of(secret, ACCESS_KEY_ID)),
            secret_access_key_secret_ref: Some(key_of(secret, SECRET_ACCESS_KEY)),
            other: serde_json::Map::new(),
        }),
        other: serde_json::Map::new(),
    }
}

/// The security context of pods that read and write every file.
pub(super) fn root() -> PodSecurityContext {
    PodSecurityContext {
        run_as_user: Some(0),
        ..PodSecurityContext::default()
    }
}

/// A `PodConfig` whose pods run as root.
fn root_pods(name: &str) -> PodConfig {
    PodConfig::new(
        name,
        PodConfigSpec {
            template: Some(PodConfigTemplate {
                spec: Some(PodConfigPodSpec {
                    security_context: Some(root()),
                    containers: vec![Container {
                        name: "backup".to_owned(),
                        ..Container::default()
                    }],
                }),
            }),
        },
    )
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
    let as_root = form.run_as == BackupUser::Root;
    Schedule::new(
        name,
        ScheduleSpec {
            backend: Some(backend(
                form.endpoint.trim().trim_end_matches('/'),
                &repository(form, project, claim),
                name,
                !form.region.trim().is_empty(),
            )),
            pod_security_context: as_root.then(root),
            pod_config_ref: (!as_root).then(|| LocalObjectReference {
                name: name.to_owned(),
            }),
            backup: Some(ScheduleBackup {
                schedule: Some(form.time.cron(false)),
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
                schedule: Some(form.time.later(60).cron(false)),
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

/// The annotations of a claim whose backups go to `repository`.
fn annotated(repository: String) -> BTreeMap<String, String> {
    BTreeMap::from([
        (BACKUP_ANNOTATION.to_owned(), "true".to_owned()),
        (REPOSITORY_ANNOTATION.to_owned(), repository),
    ])
}

/// Whether earlier backups left `claim` with these `labels` and `annotations`.
async fn selected(
    cluster: &dyn Cluster,
    project: &str,
    claim: &str,
    labels: &BTreeMap<String, String>,
    annotations: &BTreeMap<String, String>,
) -> Result<bool, ApiError> {
    let found = cluster
        .find::<PersistentVolumeClaim>(Some(project), claim)
        .await
        .map_err(|e| {
            let read = get_read("", "persistentvolumeclaims", Some(project), claim);
            read_problem(e, &format!("claim {claim}"), read)
        })?;
    let has = |map: Option<&BTreeMap<String, String>>, all: &BTreeMap<String, String>| {
        map.is_some_and(|m| all.iter().all(|(key, value)| m.get(key) == Some(value)))
    };
    Ok(found.is_some_and(|c| {
        has(c.metadata.labels.as_ref(), labels) && has(c.metadata.annotations.as_ref(), annotations)
    }))
}

/// The changes that back `claim` up on a schedule: the Secret `<claim>-backup` with the keys and
/// a restic password the apply makes or keeps, a `PodConfig` when the pods do not run as root, the
/// claim labelled and annotated for K8up and with its repository, and the `Schedule`
/// `<claim>-backup`. A `PodConfig` that earlier backups left is edited, for root too: a restore
/// without a schedule runs as it says.
/// Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/volumes/{claim}/backups/plan", tag = "projects",
    operation_id = "planVolumeBackups",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("claim" = String, Path, description = "The claim")),
    request_body = VolumeBackupForm,
    responses((status = 200, body = Draft), Problems<422>))]
pub(crate) async fn draft(
    Person(cluster): Person,
    Path((project, claim)): Path<(String, String)>,
    Json(form): Json<VolumeBackupForm>,
) -> Result<Json<Draft>, ApiError> {
    check(&claim, &form)?;
    let name = k8up::schedule_name(&claim);
    let kept = has_password(cluster.as_ref(), &project, &name).await?;
    let mut changes = vec![keys_secret(&name, &form, kept)?];
    let left = pod_config(cluster.as_ref(), &project, &name).await?;
    let mut pods = match form.run_as {
        BackupUser::User {
            user,
            group,
            fs_group,
        } => Some(restricted_pods(&name, user, group, fs_group)),
        BackupUser::Root => left.is_some().then(|| root_pods(&name)),
    };
    if let Some(pods) = &mut pods {
        pods.metadata.labels = Some(made_for(&claim));
        changes.extend(write_object(pods, left.as_ref())?);
    }
    let labels = made_for(&claim);
    let place = k8up::s3_repository(form.endpoint.trim(), &repository(&form, &project, &claim));
    let annotations = annotated(place);
    if !selected(cluster.as_ref(), &project, &claim, &labels, &annotations).await? {
        changes.push(Change::LabelVolume(LabelVolumeChange {
            claim: claim.clone(),
            labels,
            annotations,
        }));
    }
    let mut schedule = schedule(&name, &project, &claim, &form);
    schedule.metadata.labels = Some(made_for(&claim));
    changes.push(created(&schedule, "K8up Schedule")?);
    Ok(Json(Draft::of(changes)))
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
        uid: None,
        owned: false,
        with: None,
    }
}

/// Every `Schedule` of `project`.
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
async fn schedules(cluster: &dyn Cluster, project: &str) -> Result<Vec<DynamicObject>, ApiError> {
    let [schedules] = read_all(cluster, [&k8up::SCHEDULES], Some(project), &mut Vec::new())
        .await
        .map_err(|e| ApiError::from(e.into_problem(&format!("backups of {project}"))))?
        .map_err(unread)?;
    Ok(schedules)
}

/// The `PodConfig` `name`, read as the person.
pub(super) async fn pod_config(
    cluster: &dyn Cluster,
    project: &str,
    name: &str,
) -> Result<Option<PodConfig>, ApiError> {
    let found = cluster
        .find_object(&k8up::POD_CONFIGS.resource(), Some(project), name)
        .await
        .map_err(|e| {
            let read = get_read(
                k8up::POD_CONFIGS.group,
                k8up::POD_CONFIGS.resource,
                Some(project),
                name,
            );
            read_problem(e, &format!("PodConfig {name}"), read)
        })?;
    found
        .map(|object| try_parsed(&object).map_err(|e| unread(e.status())))
        .transpose()
}

/// The change that stops the backups of `claim`, read as the person: the delete of the `Schedule`
/// that backs up the claim alone. The Secret and the `PodConfig` stay: a restore of the backups
/// taken needs their keys and runs as their user. Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/volumes/{claim}/backups/stop/plan", tag = "projects",
    operation_id = "planStopVolumeBackups",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("claim" = String, Path, description = "The claim")),
    responses((status = 200, body = Draft), Problems<403>, Problems<404>))]
pub(crate) async fn stop(
    Person(cluster): Person,
    Path((project, claim)): Path<(String, String)>,
) -> Result<Json<Draft>, ApiError> {
    let schedules = schedules(cluster.as_ref(), &project).await?;
    let schedule = k8up::stop(&schedules, &claim)
        .map_err(|e| unread(e.status()))?
        .ok_or_else(|| {
            missing(
                &project,
                &format!("backup schedule for claim {claim} alone"),
            )
        })?;
    Ok(Json(Draft::of(vec![deleted(
        k8up::SCHEDULES.resource,
        schedule,
    )])))
}

/// `<claim>-<UTC time to the second>`.
pub(super) fn backup_name(claim: &str, now: Timestamp) -> String {
    format!("{claim}-{}", now.strftime("%Y%m%d-%H%M%S"))
}

/// The change that backs `claim` up now, read as the person: a `Backup` that runs once the
/// schedule that covers the claim, as the project's backups show it. Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/volumes/{claim}/backups/now/plan", tag = "projects",
    operation_id = "planVolumeBackupNow",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("claim" = String, Path, description = "The claim")),
    responses((status = 200, body = Draft), Problems<403>, Problems<404>))]
pub(crate) async fn now(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, claim)): Path<(String, String)>,
) -> Result<Json<Draft>, ApiError> {
    let cluster = cluster.as_ref();
    let source = cluster
        .find::<PersistentVolumeClaim>(Some(&project), &claim)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("claim {claim}"),
                get_read("", "persistentvolumeclaims", Some(&project), &claim),
            )
        })?
        .ok_or_else(|| missing(&project, &format!("claim {claim}")))?;
    let schedules = k8up::schedules(&schedules(cluster, &project).await?)
        .complete()
        .map_err(|e| unread(e.status()))?;
    let volume = k8up::Volume {
        name: claim.clone(),
        labels: source.metadata.labels.unwrap_or_default(),
        annotations: source.metadata.annotations.unwrap_or_default(),
    };
    let schedule = k8up::covering_schedule(schedules, &volume)
        .ok_or_else(|| missing(&project, &format!("backup schedule of claim {claim}")))?;
    let backup = k8up::backup(&schedule, &backup_name(&claim, (state.clock)()));
    Ok(Json(Draft::of(vec![created(&backup, "K8up Backup")?])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prune_runs_an_hour_after_the_backup_across_midnight() {
        let late = Time {
            weekly: true,
            day: 6,
            minute: 23 * 60 + 30,
        };
        assert_eq!(late.cron(false), "30 23 * * 6");
        assert_eq!(late.later(60).cron(false), "30 0 * * 0");
        let daily = Time {
            weekly: false,
            day: 0,
            minute: 3 * 60,
        };
        assert_eq!(daily.later(60).cron(false), "0 4 * * *");
    }

    #[test]
    fn a_backup_is_named_for_the_claim_and_the_utc_second() {
        let now: Timestamp = "2026-12-08T09:05:03.250Z".parse().unwrap();
        assert_eq!(backup_name("data", now), "data-20261208-090503");
    }
}
