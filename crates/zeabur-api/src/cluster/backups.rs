//! The cluster's backups through Velero: where they go, when they run, how each went, and the
//! plans that set them up (see [`zeabur_modules::velero::cluster`]).
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/backups` | Velero's locations, schedules and backups, or that it is not installed |
//! | `POST /api/v1/cluster/backups/plan` | what setting the location or the schedule, pausing it, backing up now or restoring a backup writes; writes nothing |
//! | `POST /api/v1/cluster/backups/apply` | writes those writes, as the plan returned them |
//! | `GET /api/v1/cluster/backups/{backup}/download` | the backup's contents as a file (see [`super::backup_download`]) |
//! | `GET /api/v1/cluster/backups/projects` | every project, with how far back it can be restored (see [`super::backup_projects`]) |
//! | `GET /api/v1/cluster/backups/{backup}/projects` | the projects one backup can bring back (see [`super::backup_projects`]) |
//! | `GET /api/v1/cluster/backups/deleted-projects` | the projects only the backups still hold (see [`super::backup_projects`]) |
//!
//! A project restore never brings back routes. A copy of a project that still exists gets none, so
//! it takes no hostname from it. A project that was gone gets its domains back last:
//! `attachDomains` restores only the routes from the backup, and refuses while another project
//! serves one of their hostnames.
//!
//! Everything is read and written as the person; RBAC on `velero.io` and on Secrets in Velero's
//! namespace decides. Velero's API not being served is an answer (`not-installed`), not an error.
//! The plan returns its writes and the apply sends them back (see [`crate::writes`]): each patch
//! tests the `resourceVersion` the plan read, so kube-apiserver refuses a write to an object that
//! changed since, and the apply refuses a write outside the objects this module writes. The keys
//! copied from an S3 destination and a new location's backup key travel sealed. A plan's YAML
//! never holds the keys.

use std::collections::BTreeMap;

use axum::extract::State;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, Pod, Secret};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::tz::TimeZone;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_kube::{Cluster, ClusterExt as _, DynamicObject, LogOptions, ResourceRef};
use zeabur_model::adapters::selector;
use zeabur_model::kernel::s3::is_ca_bundle;
use zeabur_model::{AccessReview, Health, Listed, PodSecurityLevel};
use zeabur_modules::alertmanager::AlertmanagerEvent;
use zeabur_modules::backups::Outcome;
use zeabur_modules::database_backups::Time;
use zeabur_modules::velero::crd::{
    Backup as VeleroBackup, BackupStorageLocation, PodVolumeBackup, Restore as VeleroRestore,
    Schedule as VeleroSchedule,
};
use zeabur_modules::velero::sync_log::{UnreadBackup, unread_backups};
use zeabur_modules::velero::{self, cluster as v};
use zeabur_modules::{Reading, k8up};
use zeabur_plan::{FILLED_AT_APPLY, Fill, Write};

use crate::cluster::object_store::made_with_another_key;
use crate::cluster::restore_copy::{self, routes};
use crate::cluster::{backup_download, s3_destinations};
use crate::error::{ApiError, Problems, get_read, invalid, list_read, read_problem};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::notifications::Notice;
use crate::projects::backups::{BackupProvider, provider};
use crate::services::cron;
use crate::writes::{ClusterWrite, Sealer, WriteTarget};

/// Velero's API group.
pub(crate) const GROUP: &str = "velero.io";
/// The most backups an answer lists, newest first.
const SHOWN: usize = 100;
/// What a plan's YAML shows for the keys.
const HIDDEN: &str = "(hidden)";

/// The cluster's backups as Velero keeps them.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterBackups {
    /// Why Velero's objects could not be read: `404 NotFound` when Velero is not installed, the
    /// refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The namespace Velero's server works in; Velero's default when no server was found.
    pub namespace: String,
    /// Where backups go.
    pub locations: Listed<v::Location>,
    /// When they run.
    pub schedules: Listed<v::ScheduleView>,
    /// The newest backups, newest first, a hundred at most.
    pub backups: Listed<v::BackupView>,
    /// The backups in the buckets that Velero cannot read, so `backups` does not list them.
    pub unread: Vec<UnreadBackup>,
    /// The newest restores, newest first, a hundred at most.
    pub restores: Listed<v::RestoreView>,
    /// How many backups there are; absent when `backups` was not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_backups: Option<usize>,
    /// Whether the person may create schedules in Velero's namespace.
    pub can_change: AccessReview,
    /// Whether the person may create restores in Velero's namespace.
    pub can_restore: AccessReview,
    /// The S3 destination the main location's keys were copied from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys_from: Option<String>,
    /// What could not be read besides the lists: K8up's schedules, and Velero's volume backups,
    /// which the sizes come from.
    pub errors: Vec<Status>,
    /// The backup tools of the cluster: K8up for volumes and Velero for whole projects.
    pub providers: Vec<BackupProvider>,
    /// What the Backups tab says first.
    pub verdict: Verdict,
    /// When the next backup runs; absent when no schedule is active, or when one runs at times
    /// Zeabur does not work out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_run: Option<Timestamp>,
    /// Whether a channel of the cluster hears of a backup that failed.
    pub notice: Notice,
}

/// The cluster's backups in one state. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum VerdictState {
    /// Velero is not installed.
    NotInstalled,
    /// A location, schedule or backup list could not be read, or an object in it does not match
    /// its definition, so what the others say may not be the whole truth: `error` says why.
    Unknown,
    /// Zeabur does not work out the times of `schedule`, so it may have missed some.
    TimesUnknown,
    /// No Deployment of Velero's server is `Available`, so no schedule runs.
    ServerDown,
    /// There is no main location: none is the default and none is named `default`.
    NoLocation,
    /// Velero's last check could not reach the main location.
    LocationUnavailable,
    /// There is no schedule.
    NoSchedule,
    /// Every schedule is paused.
    Paused,
    /// Velero refused an active schedule, which then makes no backups. `reason` says why.
    ScheduleRefused,
    /// An active schedule made no backup at two of its times or more.
    Missed,
    /// A schedule runs, and no backup has finished yet.
    Waiting,
    /// The newest backup failed.
    Failed,
    /// The newest backup failed for some items.
    Partial,
    /// A backup is running.
    Running,
    /// Every active schedule makes its backups, and the bucket holds older ones that Velero cannot
    /// read: `unread` names them.
    Unread,
    /// As `unread`, and all of those were made with another backup key.
    OtherKey,
    /// The newest backup succeeded, and every active schedule makes its backups.
    Ok,
}

/// A location Velero cannot use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = BackupVerdictLocation)]
pub struct BrokenLocation {
    /// The S3 destination its keys came from, else its own name.
    pub name: String,
    /// What Velero's last check of it met.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<v::LocationProblem>,
}

/// What the Backups tab and Home say first: the state, how it shows, and the backup it is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupVerdict)]
pub struct Verdict {
    /// The state.
    pub state: VerdictState,
    /// How it shows.
    pub health: Health,
    /// The backup it is about: the newest one with a known outcome, for `failed`, `partial`,
    /// `running` and `ok`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    /// The schedule it is about, for `scheduleRefused`, `missed` and `timesUnknown`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// The location it is about, for `locationUnavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<BrokenLocation>,
    /// For `failed`, `partial` and `locationUnavailable`: when the first backup of the current run
    /// of failures started. Absent when none has failed yet. For `missed`: the first time without
    /// a backup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    /// Velero's own words, for `scheduleRefused`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Why the state is `unknown`: the read that failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
}

impl Verdict {
    const fn of(state: VerdictState) -> Self {
        let health = match state {
            VerdictState::NotInstalled | VerdictState::Unknown | VerdictState::TimesUnknown => {
                Health::Idle
            }
            VerdictState::NoLocation
            | VerdictState::NoSchedule
            | VerdictState::Paused
            | VerdictState::Partial
            | VerdictState::Unread
            | VerdictState::OtherKey => Health::Warn,
            VerdictState::ServerDown
            | VerdictState::LocationUnavailable
            | VerdictState::ScheduleRefused
            | VerdictState::Missed
            | VerdictState::Failed => Health::Fail,
            VerdictState::Waiting | VerdictState::Running => Health::Progress,
            VerdictState::Ok => Health::Ok,
        };
        Self {
            state,
            health,
            backup: None,
            schedule: None,
            location: None,
            since: None,
            reason: None,
            error: None,
        }
    }

    /// `unknown`, because of `error`.
    fn unknown(error: Status) -> Self {
        Self {
            error: Some(error),
            ..Self::of(VerdictState::Unknown)
        }
    }

    /// The verdict over what Velero holds: the main location first, then the schedules, then
    /// the newest backup. A schedule that makes no backups comes before them. A running backup
    /// counts even while every schedule is paused. `keys_from` is the S3 destination of the
    /// default location.
    fn read(
        locations: &[v::Location],
        keys_from: Option<&str>,
        schedules: &[v::ScheduleView],
        backups: &[v::BackupView],
    ) -> Self {
        let Some(location) = main_location(locations) else {
            return Self::of(VerdictState::NoLocation);
        };
        if location.phase == v::LocationPhase::Unavailable {
            return Self {
                location: Some(BrokenLocation {
                    name: keys_from
                        .filter(|_| location.default)
                        .unwrap_or(&location.name)
                        .to_owned(),
                    problem: location.problem,
                }),
                since: failing_since(backups),
                ..Self::of(VerdictState::LocationUnavailable)
            };
        }
        if schedules.is_empty() {
            return Self::of(VerdictState::NoSchedule);
        }
        if let Some(stopped) = Self::stopped(schedules) {
            return stopped;
        }
        let latest = backups.iter().find(|b| b.outcome != Outcome::Unknown);
        let about = |state| Self {
            backup: latest.map(|b| b.name.clone()),
            ..Self::of(state)
        };
        match latest.map(|b| b.outcome) {
            Some(Outcome::Running) => about(VerdictState::Running),
            _ if schedules.iter().all(|s| s.paused) => Self::of(VerdictState::Paused),
            None => Self::of(VerdictState::Waiting),
            Some(outcome @ (Outcome::Failed | Outcome::PartiallyFailed)) => Self {
                since: failing_since(backups),
                ..about(if outcome == Outcome::Failed {
                    VerdictState::Failed
                } else {
                    VerdictState::Partial
                })
            },
            Some(_) => schedules
                .iter()
                .find(|s| !s.paused && s.timing == v::Timing::Unknown)
                .map_or_else(
                    || about(VerdictState::Ok),
                    |s| Self {
                        schedule: Some(s.name.clone()),
                        ..Self::of(VerdictState::TimesUnknown)
                    },
                ),
        }
    }

    /// This verdict, unless it says that nothing is wrong while Velero cannot read `unread`.
    fn with(self, unread: &[UnreadBackup]) -> Self {
        if !unread.is_empty() && matches!(self.state, VerdictState::Waiting | VerdictState::Ok) {
            return Self::of(if unread.iter().all(|b| b.other_key) {
                VerdictState::OtherKey
            } else {
                VerdictState::Unread
            });
        }
        self
    }

    /// The verdict when an active one of `schedules` makes no backups: Velero refused it, or it
    /// missed its times.
    fn stopped(schedules: &[v::ScheduleView]) -> Option<Self> {
        let active = || schedules.iter().filter(|s| !s.paused);
        let refused = active()
            .find(|s| !s.validation_errors.is_empty())
            .map(|s| Self {
                schedule: Some(s.name.clone()),
                reason: Some(s.validation_errors.join("; ")),
                ..Self::of(VerdictState::ScheduleRefused)
            });
        refused.or_else(|| {
            active().find_map(|s| match s.timing {
                v::Timing::Missed { since } => Some(Self {
                    schedule: Some(s.name.clone()),
                    since: Some(since),
                    ..Self::of(VerdictState::Missed)
                }),
                v::Timing::OnTime | v::Timing::Unknown => None,
            })
        })
    }
}

/// When the current run of failures started: the oldest of the newest finished backups that went
/// as the newest one did. `backups` are newest first.
fn failing_since(backups: &[v::BackupView]) -> Option<Timestamp> {
    let mut finished = backups
        .iter()
        .filter(|b| !matches!(b.outcome, Outcome::Running | Outcome::Unknown))
        .peekable();
    let newest = finished.peek()?.outcome;
    if newest == Outcome::Succeeded {
        return None;
    }
    finished
        .take_while(|b| b.outcome == newest)
        .last()
        .and_then(v::BackupView::time)
}

/// When the next backup of `schedules` runs after `now`; `None` when an active one runs at times
/// other than once a day or a week. One that Velero refused never runs.
fn next_run(schedules: &[v::ScheduleView], now: Timestamp) -> Option<Timestamp> {
    schedules
        .iter()
        .filter(|s| !s.paused && s.validation_errors.is_empty())
        .map(|s| Time::of_cron(&s.cron)?.next_after(now))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .min()
}

/// The location Zeabur edits: the default one, else the one named `default`.
fn main_location(locations: &[v::Location]) -> Option<&v::Location> {
    v::location_for(locations, None, |l| (&l.name, l.default))
}

/// What to plan.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum BackupsPlanRequest {
    /// Set where backups go.
    Location {
        /// The bucket.
        #[schema(pattern = "^[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]$")]
        bucket: String,
        /// A folder in the bucket.
        #[serde(default)]
        prefix: String,
        /// The region; `us-east-1` when empty.
        #[serde(default)]
        region: String,
        /// The S3-compatible endpoint, `https://…`; empty for AWS S3.
        #[serde(default)]
        endpoint: String,
        /// The access key ID; empty with the secret to keep the keys the location has.
        #[serde(default, rename = "accessKeyId")]
        access_key_id: String,
        /// The secret access key.
        #[serde(default, rename = "secretAccessKey")]
        secret_access_key: String,
        /// An S3 destination of the cluster's list to copy the keys from, instead of the keys
        /// given. Its CA certificates replace `caCert`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        destination: Option<String>,
        /// The CA certificates in PEM that the store's certificate chains to; empty to trust the
        /// system's, absent to keep what the location trusts.
        #[serde(default, rename = "caCert", skip_serializing_if = "Option::is_none")]
        #[schema(max_length = 65536)]
        ca_cert: Option<String>,
    },
    /// Set Zeabur's schedule.
    Schedule {
        /// Five cron fields, in the Velero server's clock.
        #[serde(default = "default_cron")]
        #[schema(default = "0 3 * * *")]
        cron: String,
        /// Days to keep backups. Omit to keep the current retention or start with a week.
        #[serde(rename = "keepDays", skip_serializing_if = "Option::is_none")]
        #[schema(minimum = 1, maximum = 365, default = 7)]
        keep_days: Option<u32>,
        /// The namespaces to back up; empty for every namespace.
        #[serde(default)]
        namespaces: Vec<String>,
    },
    /// Pause Zeabur's schedule, or resume it.
    Pause {
        /// Paused after the change.
        paused: bool,
    },
    /// Back up now with Zeabur's schedule's settings.
    BackupNow,
    /// Restore one namespace of a backup without its routes. If the namespace exists, the backup
    /// goes into the new namespace `into` with its CronJobs paused. If it does not exist, the
    /// backup goes back under its own name.
    Restore {
        /// The backup.
        backup: String,
        /// The namespace to restore.
        namespace: String,
        /// The new namespace, needed while `namespace` exists.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schema(max_length = 63, pattern = "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$")]
        into: Option<String>,
    },
    /// Restore only the routes of one namespace of a backup, under its own name. Refused while
    /// another project serves one of their hostnames.
    AttachDomains {
        /// The backup.
        backup: String,
        /// The project, in the backup and in the cluster.
        namespace: String,
    },
}

fn default_cron() -> String {
    v::DEFAULT_CRON.to_owned()
}

impl std::fmt::Debug for BackupsPlanRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Location {
                bucket,
                prefix,
                region,
                endpoint,
                access_key_id,
                destination,
                ca_cert,
                ..
            } => f
                .debug_struct("Location")
                .field("bucket", bucket)
                .field("prefix", prefix)
                .field("region", region)
                .field("endpoint", endpoint)
                .field("access_key_id", access_key_id)
                .field("destination", destination)
                .field("ca_cert", ca_cert)
                .finish_non_exhaustive(),
            Self::Schedule {
                cron,
                keep_days,
                namespaces,
            } => f
                .debug_struct("Schedule")
                .field("cron", cron)
                .field("keep_days", keep_days)
                .field("namespaces", namespaces)
                .finish(),
            Self::Pause { paused } => f.debug_struct("Pause").field("paused", paused).finish(),
            Self::BackupNow => f.write_str("BackupNow"),
            Self::Restore {
                backup,
                namespace,
                into,
            } => f
                .debug_struct("Restore")
                .field("backup", backup)
                .field("namespace", namespace)
                .field("into", into)
                .finish(),
            Self::AttachDomains { backup, namespace } => f
                .debug_struct("AttachDomains")
                .field("backup", backup)
                .field("namespace", namespace)
                .finish(),
        }
    }
}

/// A hostname that another project serves.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = HeldDomain)]
pub struct Held {
    /// The hostname.
    pub host: String,
    /// The project whose route serves it.
    pub project: String,
}

/// A plan.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupsPlan {
    /// The writes, in order; empty when nothing changes. Send them to `apply` unchanged.
    pub writes: Vec<ClusterWrite>,
    /// When the keys the writes carry sealed stop opening; absent when they carry none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
    /// The backup a `backupNow` plan creates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    /// The restore a `restore` or `attachDomains` plan creates; absent while `held` is not
    /// empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore: Option<String>,
    /// What a `restore` plan copies, and what to check before it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<restore_copy::Copy>,
    /// The hostnames an `attachDomains` plan brings back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// The hostnames of an `attachDomains` plan that another project serves. While there are
    /// any, the plan writes nothing and apply refuses it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<Held>,
}

/// A plan to carry out.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct BackupsApply {
    /// The request the plan was made from.
    pub request: BackupsPlanRequest,
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// What an apply wrote.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BackupsApplied {
    /// The objects written, `Kind/name`.
    pub written: Vec<String>,
    /// The backup a `backupNow` plan created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    /// The restore a `restore` or `attachDomains` plan created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore: Option<String>,
}

/// What Velero's objects are, read as the person.
pub(crate) struct Objects {
    pub(crate) namespace: String,
    pub(crate) locations: Vec<BackupStorageLocation>,
    schedules: Vec<VeleroSchedule>,
}

pub(crate) enum Found {
    Read(Objects),
    NotInstalled,
}

pub(crate) fn not_installed() -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        "Velero is not installed in the cluster, so backups cannot be set up.",
    ))
}

async fn list<K>(
    cluster: &dyn Cluster,
    read: &zeabur_modules::Read,
    namespace: Option<&str>,
) -> Result<Option<Vec<K>>, ApiError>
where
    K: kube::Resource + serde::de::DeserializeOwned,
{
    cluster
        .list_objects(&read.resource(), namespace)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("Velero's {}", read.resource),
                list_read(GROUP, read.resource, namespace),
            )
        })?
        .map(|objects| objects.into_iter().map(typed).collect())
        .transpose()
}

/// The locations in Velero's `namespace`; `None` when Velero is not installed.
pub(crate) async fn locations(
    cluster: &dyn Cluster,
    namespace: &str,
) -> Result<Option<Vec<BackupStorageLocation>>, ApiError> {
    list(cluster, &v::LOCATIONS, Some(namespace)).await
}

/// The locations and schedules in Velero's `namespace`.
pub(crate) async fn objects(cluster: &dyn Cluster, namespace: &str) -> Result<Found, ApiError> {
    let Some(locations) = locations(cluster, namespace).await? else {
        return Ok(Found::NotInstalled);
    };
    let schedules = list::<VeleroSchedule>(cluster, &velero::SCHEDULES, Some(namespace))
        .await?
        .unwrap_or_default();
    Ok(Found::Read(Objects {
        locations,
        schedules,
        namespace: namespace.to_owned(),
    }))
}

/// Where Velero works, from its server's Deployment ([`velero::server`]).
pub(crate) enum Velero {
    /// The namespace its server works in.
    In(String),
    /// Servers run in more than one namespace, in order.
    Several(Vec<String>),
    /// kube-apiserver does not serve Velero's API, or no Deployment runs its server: `404
    /// NotFound`.
    NotInstalled(Status),
    /// The person may not list Deployments in every namespace.
    Refused(Status),
}

/// Finds Velero's server Deployments by their labels; Velero works in their namespace. Without
/// Velero's API it is not installed, whatever the person may list.
///
/// # Errors
///
/// When kube-apiserver fails.
pub(crate) async fn velero_namespace(cluster: &dyn Cluster) -> Result<Velero, ApiError> {
    let api = format!("{}/{}", velero::SCHEDULES.group, velero::SCHEDULES.version);
    match cluster.serves(&api).await {
        Ok(Some(false)) => {
            return Ok(Velero::NotInstalled(Status::not_found(
                velero::SCHEDULES.group,
                velero::SCHEDULES.resource,
            )));
        }
        Ok(_) => {}
        Err(error) => return Err(ApiError::from(error.into_problem("Velero's API"))),
    }
    let deployments = ResourceRef::of::<Deployment>();
    let mut namespaces = std::collections::BTreeSet::new();
    for (key, value) in velero::server::LABELS {
        match cluster.list_labelled(&deployments, None, key, value).await {
            Ok(listed) => namespaces.extend(listed.into_iter().filter_map(|meta| meta.namespace)),
            Err(error) => {
                return match error.into_unreadable(deployments.listed_in(None)) {
                    Ok(refusal) => Ok(Velero::Refused(refusal.into())),
                    Err(error) => Err(read_problem(
                        error,
                        "Velero's Deployment",
                        list_read("apps", "deployments", None),
                    )),
                };
            }
        }
    }
    let mut namespaces: Vec<String> = namespaces.into_iter().collect();
    Ok(match namespaces.len() {
        0 => Velero::NotInstalled(
            Status::new(404, "NotFound", "No Deployment runs Velero's server.").with_details(
                zeabur_core::problem::StatusDetails {
                    group: "apps".to_owned(),
                    kind: "deployments".to_owned(),
                    ..Default::default()
                },
            ),
        ),
        1 => Velero::In(namespaces.remove(0)),
        _ => Velero::Several(namespaces),
    })
}

/// The answer when a page or plan must pick one Velero namespace and servers run in several.
fn several_veleros(namespaces: &[String]) -> ApiError {
    ApiError::from(Problem::new(
        Kind::Conflict,
        format!(
            "Velero runs in more than one namespace ({}), so Zeabur cannot tell which one holds the cluster's backups.",
            namespaces.join(", ")
        ),
    ))
}

/// Velero's namespace for a page or plan that needs Velero: "not installed" when none runs.
pub(crate) async fn installed_velero(cluster: &dyn Cluster) -> Result<String, ApiError> {
    match velero_namespace(cluster).await? {
        Velero::In(namespace) => Ok(namespace),
        Velero::Several(namespaces) => Err(several_veleros(&namespaces)),
        Velero::NotInstalled(_) => Err(not_installed()),
        Velero::Refused(_) => {
            let mut problem = Problem::new(
                Kind::Forbidden,
                "The cluster does not let you list Deployments in every namespace, so Zeabur cannot find Velero.",
            );
            problem.deny(list_read("apps", "deployments", None));
            Err(ApiError::from(problem))
        }
    }
}

/// What one read gave: the objects that read as `K`, those that do not, and the refusal when the
/// person may not list them at all.
struct Parsed<K> {
    objects: Vec<K>,
    unparsed: Vec<Unparsed>,
    refusal: Option<Status>,
}

/// An object that does not read as its kind: where it is and why.
struct Unparsed {
    namespace: String,
    name: String,
    error: Status,
    labels: BTreeMap<String, String>,
}

impl<K> Default for Parsed<K> {
    fn default() -> Self {
        Self {
            objects: Vec::new(),
            unparsed: Vec::new(),
            refusal: None,
        }
    }
}

impl<K> Parsed<K> {
    /// Why some objects may be missing: the refused list, else the first object that does not
    /// read.
    fn error(&self) -> Option<&Status> {
        self.refusal
            .as_ref()
            .or_else(|| self.unparsed.first().map(|u| &u.error))
    }

    /// `rows`, then a row marked unreadable for each object that does not read; the refusal when
    /// the list was refused.
    fn listed<V>(&self, mut rows: Vec<V>, unreadable: fn(&str, &str, Status) -> V) -> Listed<V> {
        if let Some(refusal) = &self.refusal {
            return Listed::Error(refusal.clone());
        }
        rows.extend(
            self.unparsed
                .iter()
                .map(|u| unreadable(&u.namespace, &u.name, u.error.clone())),
        );
        Listed::Items(rows)
    }
}

/// A backup's size is a sum over its volume backups, so one that does not read makes the sum
/// unknown, not smaller. A volume backup that names no backup could belong to any.
fn unknown_size_if_volumes_unreadable(backup: &mut v::BackupView, unparsed: &[Unparsed]) {
    backup.bytes_errors = unparsed
        .iter()
        .filter(|u| {
            u.labels
                .get(v::BACKUP_LABEL)
                .is_none_or(|name| *name == backup.name)
        })
        .map(|u| u.error.clone())
        .collect();
    if !backup.bytes_errors.is_empty() {
        backup.bytes = None;
    }
}

/// The restores, newest first, [`SHOWN`] at most.
fn newest_restores(restores: &Parsed<VeleroRestore>) -> Vec<v::RestoreView> {
    let mut listed: Vec<v::RestoreView> = restores.objects.iter().map(v::restore).collect();
    // One Velero has not started yet is the newest.
    listed.sort_by(|a, b| {
        (b.started_at.is_none(), &b.started_at, &b.name).cmp(&(
            a.started_at.is_none(),
            &a.started_at,
            &a.name,
        ))
    });
    listed.truncate(SHOWN);
    listed
}

/// The objects of `read` as `K`, in `namespace` (cluster-wide for `None`). An object that does
/// not parse is kept apart with the parse error, so the page lists it as unreadable and counts
/// nothing from it.
async fn reading<K>(
    cluster: &dyn Cluster,
    read: &zeabur_modules::Read,
    namespace: Option<&str>,
) -> Result<Option<Parsed<K>>, ApiError>
where
    K: kube::Resource<DynamicType = ()> + serde::de::DeserializeOwned,
{
    let resource = read.resource();
    let result = crate::cluster::modules::read_in(cluster, read, namespace)
        .await
        .map_err(|e| ApiError::from(e.into_problem(&resource.key())))?;
    Ok(parsed(&result))
}

fn parsed<K>(result: &Reading<Status>) -> Option<Parsed<K>>
where
    K: kube::Resource<DynamicType = ()> + serde::de::DeserializeOwned,
{
    match result {
        Reading::Objects(objects) => {
            let mut parsed = Parsed::default();
            for object in objects {
                match zeabur_modules::try_parsed(object) {
                    Ok(object) => parsed.objects.push(object),
                    Err(error) => parsed.unparsed.push(Unparsed {
                        namespace: object.metadata.namespace.clone().unwrap_or_default(),
                        name: object.metadata.name.clone().unwrap_or_default(),
                        error: error.status(),
                        labels: object.metadata.labels.clone().unwrap_or_default(),
                    }),
                }
            }
            Some(parsed)
        }
        Reading::NotInstalled(_) => None,
        Reading::Refused(refusal) => Some(Parsed {
            refusal: Some(refusal.clone()),
            ..Parsed::default()
        }),
    }
}

/// The answer when `error` keeps every list from being read.
fn unread(
    namespace: Option<&str>,
    error: Status,
    providers: Vec<BackupProvider>,
) -> ClusterBackups {
    ClusterBackups {
        verdict: if error.is_not_found() {
            Verdict::of(VerdictState::NotInstalled)
        } else {
            Verdict::unknown(error.clone())
        },
        locations: Listed::Error(error.clone()),
        schedules: Listed::Error(error.clone()),
        backups: Listed::Error(error.clone()),
        unread: Vec::new(),
        restores: Listed::Error(error.clone()),
        error: Some(error),
        namespace: namespace.unwrap_or(velero::server::DEFAULT).to_owned(),
        total_backups: None,
        can_change: AccessReview::default(),
        can_restore: AccessReview::default(),
        keys_from: None,
        errors: Vec::new(),
        providers,
        next_run: None,
        notice: Notice::default(),
    }
}

/// The reads of `GET /cluster/backups` that decide whether the page opens: the Deployments in
/// every namespace, where Velero is found, and the S3 destinations its manager lists.
pub(crate) fn reads() -> Vec<Denied> {
    vec![
        list_read("apps", "deployments", None),
        list_read("", "configmaps", Some(s3_destinations::NAMESPACE)),
    ]
}

/// Whether the person may open Backups: see [`crate::head`].
#[utoipa::path(head, path = "/api/v1/cluster/backups", tag = "cluster",
    operation_id = "checkClusterBackups", responses((status = 200, description = "The person may open the page."), (status = 403, description = "None of its reads is allowed."), (status = 503, description = "Whether it is allowed could not be checked.")))]
pub(crate) async fn head(Person(cluster): Person) -> axum::http::StatusCode {
    crate::head::status(cluster.as_ref(), &reads()).await
}

/// Every backup, newest first, with its size unknown where the volume backups did not read.
fn newest_first(
    backups: &Parsed<VeleroBackup>,
    bytes: &BTreeMap<String, u64>,
    locations: &[v::Location],
    volumes: &Parsed<PodVolumeBackup>,
) -> Vec<v::BackupView> {
    let mut listed: Vec<v::BackupView> = backups
        .objects
        .iter()
        .map(|b| v::backup(b, bytes, locations))
        .collect();
    for backup in &mut listed {
        unknown_size_if_volumes_unreadable(backup, &volumes.unparsed);
    }
    listed.sort_by(|a, b| b.time().cmp(&a.time()).then_with(|| a.name.cmp(&b.name)));
    listed
}

/// Velero's backups that read, newest first, and why some may be missing.
#[derive(Default)]
pub(super) struct VeleroBackups {
    pub(super) backups: Vec<v::BackupView>,
    pub(super) error: Option<Status>,
}

/// The backups Velero keeps; none when it is not installed.
pub(super) async fn velero_backups(cluster: &dyn Cluster) -> Result<VeleroBackups, ApiError> {
    Ok(backup_history(cluster, &velero_namespace(cluster).await?)
        .await?
        .0)
}

pub(super) async fn backup_history(
    cluster: &dyn Cluster,
    at: &Velero,
) -> Result<(VeleroBackups, Option<Reading<Status>>), ApiError> {
    let error = match at {
        Velero::In(namespace) => {
            let runs = crate::cluster::modules::read_in(cluster, &velero::BACKUPS, Some(namespace))
                .await
                .map_err(|e| ApiError::from(e.into_problem(&velero::BACKUPS.resource().key())))?;
            return Ok((history(&parsed(&runs).unwrap_or_default()), Some(runs)));
        }
        Velero::Several(namespaces) => Some(several_veleros(namespaces).0.to_status()),
        Velero::NotInstalled(_) => None,
        Velero::Refused(error) => Some(error.clone()),
    };
    Ok((
        VeleroBackups {
            error,
            ..VeleroBackups::default()
        },
        None,
    ))
}

fn history(read: &Parsed<VeleroBackup>) -> VeleroBackups {
    VeleroBackups {
        error: read.error().cloned(),
        backups: newest_first(read, &BTreeMap::new(), &[], &Parsed::default()),
    }
}

/// The cluster's backups through Velero: its locations with whether Velero reaches them, its
/// schedules, and the newest hundred backups with how each went. Read as the person; Velero not
/// installed is the `error` `404`, and a refused list says so in its place.
#[utoipa::path(get, path = "/api/v1/cluster/backups", tag = "cluster",
    operation_id = "getClusterBackups",
    responses((status = 200, body = ClusterBackups), Problems<401>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ClusterBackups>, ApiError> {
    let cluster = cluster.as_ref();
    crate::head::require(cluster, &reads(), "the cluster's backups").await?;
    let components = crate::cluster::catalog::current(&state).await.components;
    let k8up = k8up_error(cluster).await?;
    let providers = |velero_error| {
        vec![
            provider(&components, &k8up::MODULE, k8up.clone()),
            provider(&components, &velero::MODULE, velero_error),
        ]
    };
    let mut backups = match velero_namespace(cluster).await? {
        Velero::In(namespace) => {
            read_velero(cluster, &namespace, providers, (state.clock)()).await?
        }
        Velero::Several(namespaces) => return Err(several_veleros(&namespaces)),
        Velero::NotInstalled(error) | Velero::Refused(error) => {
            unread(None, error.clone(), providers(Some(error)))
        }
    };
    if backups.error.is_none() {
        backups.notice =
            crate::notifications::cluster_notice(cluster, AlertmanagerEvent::BackupFailed).await;
    }
    backups.errors.extend(k8up.filter(Status::is_refusal));
    Ok(Json(backups))
}

/// The cluster's backups as Velero keeps them in `namespace`.
async fn read_velero(
    cluster: &dyn Cluster,
    namespace: &str,
    providers: impl Fn(Option<Status>) -> Vec<BackupProvider>,
    now: Timestamp,
) -> Result<ClusterBackups, ApiError> {
    let within = Some(namespace);
    let Some(schedules) = reading::<VeleroSchedule>(cluster, &velero::SCHEDULES, within).await?
    else {
        let error = Status::not_found(velero::SCHEDULES.group, velero::SCHEDULES.resource);
        let providers = providers(Some(error.clone()));
        return Ok(unread(Some(namespace), error, providers));
    };
    let locations = reading::<BackupStorageLocation>(cluster, &v::LOCATIONS, within)
        .await?
        .unwrap_or_default();
    let backups = reading::<VeleroBackup>(cluster, &velero::BACKUPS, within)
        .await?
        .unwrap_or_default();
    let volumes = reading::<PodVolumeBackup>(cluster, &v::POD_VOLUME_BACKUPS, within)
        .await?
        .unwrap_or_default();
    let restores = reading::<VeleroRestore>(cluster, &v::RESTORES, within)
        .await?
        .unwrap_or_default();
    if let (Some(error), Some(_), Some(_)) =
        (&schedules.refusal, &locations.refusal, &backups.refusal)
    {
        let error = error.clone();
        let providers = providers(Some(error.clone()));
        return Ok(ClusterBackups {
            locations: locations.listed(Vec::new(), v::Location::unreadable),
            schedules: schedules.listed(Vec::new(), v::ScheduleView::unreadable),
            backups: backups.listed(Vec::new(), v::BackupView::unreadable),
            restores: restores.listed(newest_restores(&restores), v::RestoreView::unreadable),
            errors: volumes.refusal.into_iter().collect(),
            ..unread(Some(namespace), error, providers)
        });
    }
    let servers = servers(cluster, namespace).await?;
    let bytes = v::volume_bytes(&volumes.objects);
    let mut readable_locations: Vec<v::Location> =
        locations.objects.iter().map(v::location).collect();
    let mut listed = newest_first(&backups, &bytes, &readable_locations, &volumes);
    let total_backups = listed.len();
    v::locate(&mut readable_locations, &listed, backups.error().is_some());
    let mut readable_schedules: Vec<v::ScheduleView> = schedules
        .objects
        .iter()
        .map(|s| {
            let view = v::schedule(s, &readable_locations, &listed, timing(s, now));
            unsure(
                view,
                &readable_locations,
                locations.error(),
                backups.error(),
            )
        })
        .collect();
    listed.truncate(SHOWN);
    readable_locations.sort_by(|a, b| (!a.default, &a.name).cmp(&(!b.default, &b.name)));
    let keys_from = keys_from(cluster, namespace, &readable_locations).await;
    readable_schedules.sort_by(|a, b| (!a.zeabur, &a.name).cmp(&(!b.zeabur, &b.name)));
    // What cannot be read may be the main location, a schedule or the newest backup, so no
    // verdict about them is certain.
    let missing = locations
        .error()
        .or_else(|| schedules.error())
        .or_else(|| backups.error());
    let (unread, log_error) =
        unread_in_buckets(cluster, &servers, &locations.objects, &backups).await;
    let verdict = if !servers.iter().any(available) {
        Verdict::of(VerdictState::ServerDown)
    } else if let Some(error) = missing {
        Verdict::unknown(error.clone())
    } else {
        Verdict::read(
            &readable_locations,
            keys_from.as_deref(),
            &readable_schedules,
            &listed,
        )
        .with(&unread)
    };
    Ok(ClusterBackups {
        verdict,
        unread,
        next_run: schedules
            .error()
            .is_none()
            .then(|| next_run(&readable_schedules, now))
            .flatten(),
        notice: Notice::default(),
        error: None,
        namespace: namespace.to_owned(),
        locations: locations.listed(readable_locations, v::Location::unreadable),
        schedules: schedules.listed(readable_schedules, v::ScheduleView::unreadable),
        total_backups: backups.refusal.is_none().then_some(total_backups),
        backups: backups.listed(listed, v::BackupView::unreadable),
        restores: restores.listed(newest_restores(&restores), v::RestoreView::unreadable),
        can_change: may_create(cluster, "schedules", namespace).await,
        can_restore: may_create(cluster, "restores", namespace).await,
        keys_from,
        errors: volumes.refusal.into_iter().chain(log_error).collect(),
        providers: providers(None),
    })
}

/// `view` with what could not be read of its location and of its backups.
fn unsure(
    mut view: v::ScheduleView,
    known: &[v::Location],
    locations: Option<&Status>,
    backups: Option<&Status>,
) -> v::ScheduleView {
    if !known
        .iter()
        .any(|l| Some(&l.name) == view.location.as_ref())
    {
        view.location_errors.extend(locations.cloned());
    }
    if view.last_success.is_none() {
        view.history_errors.extend(backups.cloned());
    }
    view
}

/// When `schedule` runs. Velero reads its times in its server's clock, which is UTC unless set
/// otherwise.
fn timing(schedule: &VeleroSchedule, now: Timestamp) -> v::Timing {
    v::Timing::of(schedule, now, |after| {
        cron::next(&schedule.spec.schedule, &TimeZone::UTC, after)
    })
}

/// The Deployments of Velero's server in `namespace` ([`velero::server::LABELS`]).
async fn servers(cluster: &dyn Cluster, namespace: &str) -> Result<Vec<Deployment>, ApiError> {
    let mut deployments: Vec<Deployment> =
        cluster.list(Some(namespace)).await.map_err(|error| {
            read_problem(
                error,
                "Velero's Deployment",
                list_read("apps", "deployments", Some(namespace)),
            )
        })?;
    deployments.retain(|d| {
        let labels = d.metadata.labels.as_ref();
        velero::server::LABELS.iter().any(|(key, value)| {
            labels.and_then(|l| l.get(*key)).map(String::as_str) == Some(*value)
        })
    });
    Ok(deployments)
}

/// Whether `deployment` has the condition `Available` and a replica available: a Deployment
/// scaled to zero is `Available` too.
fn available(deployment: &Deployment) -> bool {
    deployment.status.as_ref().is_some_and(|status| {
        status.available_replicas.is_some_and(|n| n > 0)
            && status
                .conditions
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|c| c.type_ == "Available" && c.status == "True")
    })
}

/// How long before the end of a location's last sync its errors are looked for: Velero records only
/// when a sync ended. Only a sync that imports many backups takes longer, and the next one logs
/// each backup that it cannot read again.
const SYNC_TAKES: SignedDuration = SignedDuration::from_secs(30);
/// The most bytes read of the server's log. It is a few kilobytes, unless a backup runs at the same
/// time: Velero logs each object of it.
const SYNC_LOG_BYTES: i64 = 8 << 20;

/// The backups in the buckets of `locations` that Velero's last syncs could not read, and why
/// the log of Velero's `servers` was not read, or not to its end. Nothing when `backups` were
/// refused: a backup that Velero read since would be among them.
async fn unread_in_buckets(
    cluster: &dyn Cluster,
    servers: &[Deployment],
    locations: &[BackupStorageLocation],
    backups: &Parsed<VeleroBackup>,
) -> (Vec<UnreadBackup>, Option<Status>) {
    let synced = |l: &BackupStorageLocation| Some(l.status.as_ref()?.last_synced_time.as_ref()?.0);
    let oldest = locations.iter().filter_map(synced).min();
    let (Some(oldest), None) = (oldest, &backups.refusal) else {
        return (Vec::new(), None);
    };
    let options = LogOptions {
        since_time: Some(oldest - SYNC_TAKES),
        limit_bytes: Some(SYNC_LOG_BYTES),
        ..LogOptions::default()
    };
    let log = match server_log(cluster, servers, options).await {
        Ok(log) => log,
        Err(error) => return (Vec::new(), Some(error)),
    };
    let listed = backups
        .objects
        .iter()
        .filter_map(|b| b.metadata.name.as_deref())
        .chain(backups.unparsed.iter().map(|b| b.name.as_str()))
        .collect();
    let found = locations
        .iter()
        .flat_map(|location| unread_backups(&log, location, &listed))
        .collect();
    let cut = i64::try_from(log.len()).is_ok_and(|read| read >= SYNC_LOG_BYTES);
    let error = cut.then(|| {
        Status::new(
            503,
            "ServiceUnavailable",
            "Velero's log is too long to look for backups that it could not read.",
        )
    });
    (found, error)
}

/// The part `options` ask for of the log of a running pod of `servers`; empty without one.
async fn server_log(
    cluster: &dyn Cluster,
    servers: &[Deployment],
    options: LogOptions,
) -> Result<String, Status> {
    let Some(namespace) = servers
        .first()
        .and_then(|d| d.metadata.namespace.as_deref())
    else {
        return Ok(String::new());
    };
    let pods: Vec<Pod> = cluster
        .list(Some(namespace))
        .await
        .map_err(|e| crate::views::unread(list_read("", "pods", Some(namespace)), e))?;
    let running = pods.iter().find_map(|pod| {
        let spec = servers
            .iter()
            .filter_map(|d| d.spec.as_ref())
            .find(|spec| {
                pod.metadata
                    .labels
                    .as_ref()
                    .is_some_and(|labels| selector::matches(&spec.selector, labels))
            })?;
        let phase = pod.status.as_ref()?.phase.as_deref()?;
        (phase == "Running").then_some((pod.metadata.name.as_deref()?, spec))
    });
    let Some((pod, spec)) = running else {
        return Ok(String::new());
    };
    let options = LogOptions {
        container: spec
            .template
            .spec
            .as_ref()
            .and_then(|s| s.containers.first())
            .map(|c| c.name.clone()),
        ..options
    };
    cluster
        .pod_logs(namespace, pod, &options)
        .await
        .map_err(|e| crate::views::unread(get_read("", "pods/log", Some(namespace), pod), e))
}

/// Why K8up's schedules could not be read cluster-wide: not installed, or refused.
async fn k8up_error(cluster: &dyn Cluster) -> Result<Option<Status>, ApiError> {
    let resource = k8up::SCHEDULES.resource();
    Ok(
        match crate::cluster::modules::read(cluster, &k8up::SCHEDULES)
            .await
            .map_err(|e| ApiError::from(e.into_problem(&resource.key())))?
        {
            Reading::Objects(_) => None,
            Reading::NotInstalled(status) | Reading::Refused(status) => Some(status),
        },
    )
}

async fn may_create(cluster: &dyn Cluster, resource: &str, namespace: &str) -> AccessReview {
    AccessReview::from(
        cluster
            .review_access(&Denied::new(
                "create",
                GROUP,
                resource,
                Some(namespace),
                None,
            ))
            .await,
    )
}

/// The S3 destination the main location's keys were copied from; `None` when unknown.
async fn keys_from(
    cluster: &dyn Cluster,
    namespace: &str,
    locations: &[v::Location],
) -> Option<String> {
    let main = main_location(locations)?;
    let secret: Secret = typed(
        cluster
            .find_object(&secrets(), Some(namespace), main.credential.as_deref()?)
            .await
            .ok()??,
    )
    .ok()?;
    s3_destinations::copied_from(&secret.metadata)
}

fn secrets() -> ResourceRef {
    ResourceRef::of::<Secret>()
}

/// What a plan reads and writes.
struct Computed {
    writes: Vec<ClusterWrite>,
    /// What a restore copies, before the backup's list is read.
    copy: Option<restore_copy::Copy>,
    /// The hostnames an attach brings back.
    hosts: Vec<String>,
    /// The hostnames of an attach that another project serves.
    held: Vec<Held>,
}

fn version<K: kube::Resource>(object: Option<&K>) -> String {
    object
        .and_then(|o| o.meta().resource_version.clone())
        .unwrap_or_default()
}

/// `object` as JSON, for a write body or the YAML a plan shows. This is an edge: the wire format
/// stays a `Value`.
#[expect(clippy::disallowed_types, reason = "the wire format stays a `Value`")]
pub(crate) fn value(object: &impl Serialize) -> Result<Value, ApiError> {
    serde_json::to_value(object).map_err(|e| unreadable(&e))
}

/// `object` as the kind `K`; a problem when it does not parse, so no write is planned from a
/// misread object. This is an edge: the cluster port answers a custom resource or a Secret as a
/// `DynamicObject`, and this is where it becomes typed.
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers a custom resource or a Secret as a `DynamicObject`, and this is where it becomes typed"
)]
pub(crate) fn typed<K>(object: DynamicObject) -> Result<K, ApiError>
where
    K: kube::Resource + serde::de::DeserializeOwned,
{
    object.try_parse().map_err(|e| unreadable(&e))
}

fn unreadable(e: &impl std::fmt::Display) -> ApiError {
    ApiError::from(Problem::new(
        Kind::Internal,
        format!("Zeabur could not read a Velero object: {e}"),
    ))
}

/// The creation of the object `after` as the write of a plan. `after` is the body the write sends,
/// so it is a `Value`: an edge.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn create(resource: &ResourceRef, namespace: &str, name: &str, after: Value) -> ClusterWrite {
    let shown = after.clone();
    ClusterWrite::create(WriteTarget::of(resource, namespace, name), after, &shown)
}

/// The change of `before` into `after`: a creation, or a patch of `spec` that refuses an object
/// changed since it was read; `None` when nothing changes.
///
/// The `spec` compared and patched is the object's own JSON, as the patch sends it, so `after`
/// and the patch are `Value`s: an edge.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn change<K>(
    resource: &ResourceRef,
    namespace: &str,
    name: &str,
    before: Option<&K>,
    after: Value,
) -> Result<Option<ClusterWrite>, ApiError>
where
    K: kube::Resource + Serialize,
{
    let Some(before) = before else {
        return Ok(Some(create(resource, namespace, name, after)));
    };
    let current = value(before)?;
    if current.get("spec") == after.get("spec") {
        return Ok(None);
    }
    let operations = vec![
        json!({"op": "test", "path": "/metadata/resourceVersion", "value": version(Some(before))}),
        json!({"op": "add", "path": "/spec", "value": after.get("spec")}),
    ];
    Ok(Some(ClusterWrite::new(
        WriteTarget::of(resource, namespace, name),
        Write::patch(before.meta().uid.as_deref(), operations),
        Some(&current),
        Some(&after),
    )))
}

/// The location Zeabur edits: the default one, else the one named `default`.
fn chosen_location(locations: &[BackupStorageLocation]) -> Option<&BackupStorageLocation> {
    v::location_for(locations, None, location_fields)
}

fn location_fields(location: &BackupStorageLocation) -> (&str, bool) {
    (
        location.metadata.name.as_deref().unwrap_or_default(),
        location.spec.default == Some(true),
    )
}

/// The location that holds `backup`: the one it names, and no other when that one is gone. Velero
/// writes the name into every backup it runs; without one it is the default location.
pub(crate) fn location_of<'a>(
    backup: &VeleroBackup,
    locations: &'a [BackupStorageLocation],
) -> Result<&'a BackupStorageLocation, ApiError> {
    let named = backup.spec.storage_location.as_deref();
    v::location_for(locations, named, location_fields).ok_or_else(|| {
        let backup = backup.metadata.name.as_deref().unwrap_or_default();
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!(
                "Backup {backup} is in the storage location {}, which Velero doesn't have. \
                     Add the location again to use the backup.",
                named.unwrap_or(v::LOCATION)
            ),
        ))
    })
}

fn zeabur_schedule(schedules: &[VeleroSchedule]) -> Option<&VeleroSchedule> {
    schedules
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(v::SCHEDULE))
}

fn no_schedule() -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        format!(
            "Velero has no schedule {:?}; set the schedule up first.",
            v::SCHEDULE
        ),
    ))
}

/// What a location request gives besides the location: keys, the destination they came from,
/// and CA certificates.
struct Given<'a> {
    keys: Option<(&'a str, &'a str)>,
    destination: Option<&'a str>,
    ca_cert: Option<&'a str>,
}

async fn location_writes(
    cluster: &dyn Cluster,
    objects: &Objects,
    request: &v::LocationRequest,
    given: Given<'_>,
    sealer: &Sealer,
) -> Result<Vec<ClusterWrite>, ApiError> {
    let (keys, destination) = (given.keys, given.destination);
    if let Some(problem) = v::location_problem(request) {
        return Err(invalid(problem));
    }
    let namespace = objects.namespace.as_str();
    let current = chosen_location(&objects.locations);
    if current.is_none() && keys.is_none() {
        return Err(invalid(
            "Enter the access key ID and the secret access key of the bucket.".to_owned(),
        ));
    }
    let mut writes = Vec::new();
    if let Some((access, secret)) = keys {
        let existing: Option<Secret> = cluster
            .find_object(&secrets(), Some(namespace), v::CREDENTIALS)
            .await
            .map_err(|e| {
                read_problem(
                    e,
                    &format!("Secret {} in {namespace}", v::CREDENTIALS),
                    get_read("", "secrets", Some(namespace), v::CREDENTIALS),
                )
            })?
            .map(typed)
            .transpose()?;
        let file = v::credentials_file(access, secret);
        let annotated = |mut secret: Secret| {
            if let Some(name) = destination {
                s3_destinations::mark(&mut secret, name, v::CREDENTIALS_KEY);
            }
            value(&secret)
        };
        let shown = annotated(v::credentials_secret(namespace, HIDDEN))?;
        // Keys copied from a destination are read again at apply, so the newest keys are written.
        let written = if destination.is_some() {
            FILLED_AT_APPLY
        } else {
            file.as_str()
        };
        let write = match existing.as_ref() {
            None => Write::Create {
                body: annotated(v::credentials_secret(namespace, written))?,
            },
            Some(existing) => {
                let mut operations = vec![
                    json!({"op": "test", "path": "/metadata/resourceVersion",
                           "value": version(Some(existing))}),
                    json!({"op": "add", "path": "/stringData",
                           "value": { v::CREDENTIALS_KEY: written }}),
                ];
                operations.extend(s3_destinations::mark_ops(
                    &existing.metadata,
                    destination,
                    v::CREDENTIALS_KEY,
                ));
                Write::patch(existing.metadata.uid.as_deref(), operations)
            }
        };
        let mut write = ClusterWrite::new(
            WriteTarget::of(&secrets(), namespace, v::CREDENTIALS),
            write,
            None,
            Some(&shown),
        );
        if let Some(destination) = destination {
            write.fill = Some(Fill::S3CredentialsFile {
                destination: destination.to_owned(),
                key: v::CREDENTIALS_KEY.to_owned(),
            });
        }
        writes.push(write);
    }
    if let Some(pem) = given.ca_cert.map(str::trim).filter(|pem| !pem.is_empty()) {
        writes.push(ca_write(cluster, namespace, pem).await?);
    }
    let name = current
        .and_then(|c| c.metadata.name.clone())
        .unwrap_or_else(|| v::LOCATION.to_owned());
    if current.is_none() {
        writes.extend(backup_key_write(cluster, namespace, sealer).await?);
    }
    let after = value(&v::location_object(
        namespace,
        current,
        request,
        keys.is_some(),
    ))?;
    writes.extend(change(
        &v::LOCATIONS.resource(),
        namespace,
        &name,
        current,
        after,
    )?);
    Ok(writes)
}

/// Writes the CA certificates into [`v::CA`], creating it or replacing its value. They are not
/// secret, so the plan shows them.
async fn ca_write(
    cluster: &dyn Cluster,
    namespace: &str,
    pem: &str,
) -> Result<ClusterWrite, ApiError> {
    let existing: Option<Secret> = cluster
        .find_object(&secrets(), Some(namespace), v::CA)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("Secret {} in {namespace}", v::CA),
                get_read("", "secrets", Some(namespace), v::CA),
            )
        })?
        .map(typed)
        .transpose()?;
    let shown = value(&v::ca_secret(namespace, pem))?;
    let write = existing.as_ref().map_or_else(
        || Write::Create {
            body: shown.clone(),
        },
        |existing| {
            let operations = vec![
                json!({"op": "test", "path": "/metadata/resourceVersion",
                       "value": version(Some(existing))}),
                json!({"op": "add", "path": "/stringData", "value": { v::CA_KEY: pem }}),
            ];
            Write::patch(existing.metadata.uid.as_deref(), operations)
        },
    );
    Ok(ClusterWrite::new(
        WriteTarget::of(&secrets(), namespace, v::CA),
        write,
        None,
        Some(&shown),
    ))
}

/// Creates the SSE-C key of a new location when it does not exist. An existing key stays, because
/// the backups it encrypted need it.
async fn backup_key_write(
    cluster: &dyn Cluster,
    namespace: &str,
    sealer: &Sealer,
) -> Result<Option<ClusterWrite>, ApiError> {
    let existing: Option<Secret> = cluster
        .find_object(&secrets(), Some(namespace), v::BACKUP_KEY)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("Secret {} in {namespace}", v::BACKUP_KEY),
                get_read("", "secrets", Some(namespace), v::BACKUP_KEY),
            )
        })?
        .map(typed)
        .transpose()?;
    if existing.is_some() {
        return Ok(None);
    }
    // 24 random bytes in base64url are the 32 bytes the AWS plugin needs.
    let key = zeabur_core::crypto::random::<24>()
        .map(|b| URL_SAFE_NO_PAD.encode(b))
        .map_err(|_random| {
            ApiError::from(Problem::new(
                Kind::Internal,
                "The system random number generator failed, so Zeabur could not make the backup key.",
            ))
        })?;
    let mut write = ClusterWrite::create(
        WriteTarget::of(&secrets(), namespace, v::BACKUP_KEY),
        value(&v::backup_key_secret(namespace, FILLED_AT_APPLY))?,
        &value(&v::backup_key_secret(namespace, HIDDEN))?,
    );
    sealer.seal(
        &mut write,
        BTreeMap::from([(v::BACKUP_KEY_KEY.to_owned(), key)]),
    )?;
    Ok(Some(write))
}

fn namespaces() -> ResourceRef {
    ResourceRef::new("", "v1", "namespaces", "Namespace")
}

async fn namespace_object(
    cluster: &dyn Cluster,
    name: &str,
) -> Result<Option<Namespace>, ApiError> {
    cluster
        .find_object(&namespaces(), None, name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("namespace {name}"),
                get_read("", "namespaces", None, name),
            )
        })?
        .map(typed)
        .transpose()
}

/// The namespace of a copy: a project like a new one, enforcing the Pod Security level of the
/// original, so its pods run there as they ran in the original. It warns at `restricted`, as a new
/// project does.
///
/// The body of the create is a `Value`: an edge.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn copy_namespace(into: &str, source: &Namespace) -> Result<Value, ApiError> {
    let made = zeabur_plan::project_namespace(
        &zeabur_plan::Conventions::ZEABUR,
        into,
        None,
        PodSecurityLevel::Restricted,
    );
    let mut namespace: Namespace = serde_json::from_value(made).map_err(|e| unreadable(&e))?;
    let enforce = source
        .metadata
        .labels
        .as_ref()
        .and_then(|labels| labels.get(PodSecurityLevel::ENFORCE))
        .map(String::as_str)
        .and_then(PodSecurityLevel::parse);
    let labels = namespace.metadata.labels.get_or_insert_default();
    for key in [PodSecurityLevel::ENFORCE, PodSecurityLevel::AUDIT] {
        match enforce {
            Some(level) => {
                labels.insert(key.to_owned(), level.as_str().to_owned());
            }
            None => {
                labels.remove(key);
            }
        }
    }
    value(&namespace)
}

/// The backup `backup` in Velero's namespace `namespace`, once it has finished and holds
/// `source`.
async fn finished_backup(
    state: &AppState,
    cluster: &dyn Cluster,
    namespace: &str,
    backup: &str,
    source: &str,
    whole_project: bool,
) -> Result<Option<v::Inventory>, ApiError> {
    use velero::holds::Holds;
    if source.is_empty() {
        return Err(invalid("Choose the namespace to restore.".to_owned()));
    }
    let found: VeleroBackup = cluster
        .find_object(&velero::BACKUPS.resource(), Some(namespace), backup)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("backup {backup}"),
                get_read(GROUP, "backups", Some(namespace), backup),
            )
        })?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("Velero has no backup {backup:?}."),
            ))
        })
        .and_then(typed)?;
    let view = v::backup(&found, &BTreeMap::new(), &[]);
    if !matches!(view.outcome, Outcome::Succeeded | Outcome::PartiallyFailed) {
        return Err(invalid(format!(
            "Backup {backup} has not finished, so it cannot be restored."
        )));
    }
    let missing = || invalid(format!("The backup doesn't hold the namespace {source}."));
    if whole_project && found.spec.holds_whole_projects() != Holds::Yes {
        return Err(invalid(format!(
            "Zeabur can't confirm that the backup covers the whole project {source}."
        )));
    }
    let inventory = match found.spec.takes_namespace(source) {
        Holds::Yes => None,
        Holds::No => return Err(missing()),
        Holds::Unclear => {
            let list = backup_download::resource_list(state, cluster, backup).await?;
            if !list
                .get("v1/Namespace")
                .is_some_and(|names| names.iter().any(|name| name == source))
            {
                return Err(missing());
            }
            Some(v::inventory(&list, source))
        }
    };
    let locations = locations(cluster, namespace)
        .await?
        .ok_or_else(not_installed)?;
    location_of(&found, &locations).map(|_location| inventory)
}

/// The namespace `source` as it is in `backup`, with only the fields Velero brings back: its
/// labels, annotations and spec [velero-restore]. Velero leaves a namespace that exists as it is.
///
/// [velero-restore]: https://github.com/vmware-tanzu/velero/blob/v1.18.2/pkg/restore/restore.go
async fn backup_namespace(
    state: &AppState,
    cluster: &dyn Cluster,
    backup: &str,
    source: &str,
) -> Result<Namespace, ApiError> {
    let held = backup_download::namespaces(state, cluster, backup, vec![source.to_owned()]).await?;
    let found = held.into_iter().next().unwrap_or_default();
    Ok(Namespace {
        metadata: ObjectMeta {
            name: Some(source.to_owned()),
            labels: found.metadata.labels,
            annotations: found.metadata.annotations,
            ..ObjectMeta::default()
        },
        spec: found.spec,
        status: None,
    })
}

/// The restore of `source` from `backup`, named `made`, without routes: into the new project
/// `into` with its CronJobs paused while `source` exists, else under its own name. The backup
/// must have finished.
///
/// Both create the namespace first, so Kubernetes refuses the apply when someone made one of that
/// name meanwhile, and Velero writes into no project of theirs.
#[expect(
    clippy::too_many_arguments,
    reason = "one per part of the request and of the plan"
)]
async fn restore_writes(
    state: &AppState,
    cluster: &dyn Cluster,
    namespace: &str,
    backup: &str,
    source: &str,
    into: Option<&str>,
    made: Option<&str>,
    computed: &mut Computed,
) -> Result<Vec<ClusterWrite>, ApiError> {
    let inventory = finished_backup(state, cluster, namespace, backup, source, true).await?;
    let original = namespace_object(cluster, source).await?;
    let name = made.unwrap_or_default();
    let mut writes = Vec::new();
    let mut owned = None;
    let into = match &original {
        None => {
            let made = backup_namespace(state, cluster, backup, source).await?;
            writes.push(create(
                &ResourceRef::of::<Namespace>(),
                "",
                source,
                value(&made)?,
            ));
            None
        }
        Some(original) => {
            let into = into.map_or("", str::trim);
            if let Some(problem) = v::new_namespace_problem(source, into) {
                return Err(invalid(problem));
            }
            if namespace_object(cluster, into).await?.is_some() {
                return Err(ApiError::from(Problem::new(
                    Kind::Conflict,
                    format!("A namespace named {into} already exists; choose another name."),
                )));
            }
            writes.push(create(
                &ResourceRef::of::<Namespace>(),
                "",
                into,
                copy_namespace(into, original)?,
            ));
            let modifier = value(&v::paused_cron_jobs(namespace, name, source))?;
            writes.push(create(
                &ResourceRef::of::<ConfigMap>(),
                namespace,
                name,
                modifier.clone(),
            ));
            // Velero reads the resource modifier as it starts the restore, so the modifier is made
            // first and gets its owner after.
            let body = v::owned_by(name, FILLED_AT_APPLY);
            let mut after = modifier.clone();
            json_patch::merge(&mut after, &body);
            owned = Some(ClusterWrite {
                fill: Some(Fill::OwnerUid),
                ..ClusterWrite::new(
                    WriteTarget::of(&ResourceRef::of::<ConfigMap>(), namespace, name),
                    Write::MergePatch { uid: None, body },
                    Some(&modifier),
                    Some(&after),
                )
            });
            Some(into)
        }
    };
    computed.copy = Some(restore_copy::Copy {
        source: source.to_owned(),
        into: into.unwrap_or(source).to_owned(),
        same_name: into.is_none(),
        inventory,
        error: None,
    });
    let object = value(&v::restore_object(namespace, name, backup, source, into))?;
    writes.push(create(&v::RESTORES.resource(), namespace, name, object));
    writes.extend(owned);
    Ok(writes)
}

/// The hostnames among `hosts` that a route outside `source` serves, read as the person across the
/// cluster.
async fn held_elsewhere(
    cluster: &dyn Cluster,
    hosts: &[String],
    source: &str,
) -> Result<Vec<Held>, ApiError> {
    let mut held = Vec::new();
    for resource in routes() {
        let listed = cluster.list_objects(&resource, None).await.map_err(|e| {
            read_problem(
                e,
                &resource.resource,
                list_read(&resource.group, &resource.resource, None),
            )
        })?;
        for route in listed.into_iter().flatten() {
            let route = v::Route::try_from(route).map_err(|e| unreadable(&e))?;
            let project = route.metadata().namespace.clone().unwrap_or_default();
            if project == source {
                continue;
            }
            held.extend(
                route
                    .hosts()
                    .into_iter()
                    .filter(|host| hosts.contains(host))
                    .map(|host| Held {
                        host,
                        project: project.clone(),
                    }),
            );
        }
    }
    held.sort();
    held.dedup();
    Ok(held)
}

/// The hostnames the routes of `source` in `backup` serve; refused when there are none.
async fn backup_hosts(
    state: &AppState,
    cluster: &dyn Cluster,
    backup: &str,
    source: &str,
) -> Result<Vec<String>, ApiError> {
    let mut hosts = Vec::new();
    for route in backup_download::routes(state, cluster, backup, source).await? {
        hosts.extend(route.hosts());
    }
    hosts.sort();
    hosts.dedup();
    if hosts.is_empty() {
        return Err(invalid(format!(
            "Backup {backup} holds no domains of {source}."
        )));
    }
    Ok(hosts)
}

/// The restore of only the routes of `source` in `backup`, named `made`; nothing while
/// another project serves one of their hostnames.
async fn attach_writes(
    state: &AppState,
    cluster: &dyn Cluster,
    namespace: &str,
    backup: &str,
    source: &str,
    made: Option<&str>,
    computed: &mut Computed,
) -> Result<Vec<ClusterWrite>, ApiError> {
    finished_backup(state, cluster, namespace, backup, source, false).await?;
    namespace_object(cluster, source).await?.ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("There is no namespace {source}."),
        ))
    })?;
    let hosts = backup_hosts(state, cluster, backup, source).await?;
    computed.held = held_elsewhere(cluster, &hosts, source).await?;
    computed.hosts = hosts;
    if !computed.held.is_empty() {
        return Ok(Vec::new());
    }
    let name = made.unwrap_or_default();
    let object = value(&v::domains_restore(namespace, name, backup, source))?;
    Ok(vec![create(
        &v::RESTORES.resource(),
        namespace,
        name,
        object,
    )])
}

/// Whether Velero's node agent runs in `namespace`; `None` when the person may not list
/// DaemonSets there.
async fn node_agent(cluster: &dyn Cluster, namespace: &str) -> Option<bool> {
    let daemon_sets: Vec<DaemonSet> = cluster.list(Some(namespace)).await.ok()?;
    Some(
        daemon_sets
            .iter()
            .any(|d| d.metadata.name.as_deref() == Some(v::NODE_AGENT)),
    )
}

/// The writes of `request`; `made` names the backup or restore the plan creates.
#[expect(clippy::too_many_lines, reason = "one arm per request kind")]
async fn compute(
    state: &AppState,
    cluster: &dyn Cluster,
    objects: &Objects,
    request: &BackupsPlanRequest,
    made: Option<&str>,
    sealer: &Sealer,
) -> Result<Computed, ApiError> {
    let namespace = objects.namespace.as_str();
    let mut computed = Computed {
        writes: Vec::new(),
        copy: None,
        hosts: Vec::new(),
        held: Vec::new(),
    };
    let schedule = zeabur_schedule(&objects.schedules);
    let writes = match request {
        BackupsPlanRequest::Location {
            bucket,
            prefix,
            region,
            endpoint,
            access_key_id,
            secret_access_key,
            destination,
            ca_cert,
        } => {
            let copied = match destination {
                Some(name) => Some(s3_destinations::keys(cluster, name).await?),
                None => None,
            };
            let ca_cert = match destination {
                Some(name) => Some(s3_destinations::ca_cert(cluster, name).await?.0),
                None => ca_cert.clone(),
            };
            if ca_cert
                .as_deref()
                .map(str::trim)
                .is_some_and(|pem| !pem.is_empty() && !is_ca_bundle(pem))
            {
                return Err(invalid(s3_destinations::CA_PROBLEM.to_owned()));
            }
            let keys = match (access_key_id.trim(), secret_access_key.trim()) {
                _ if copied.is_some() => copied.as_ref().map(|(a, s)| (a.as_str(), s.as_str())),
                ("", "") => None,
                ("", _) | (_, "") => {
                    return Err(invalid(
                        "Enter both the access key ID and the secret access key, or neither to \
                         keep the keys the location has."
                            .to_owned(),
                    ));
                }
                (access, secret) => Some((access, secret)),
            };
            let location = v::LocationRequest {
                bucket: bucket.clone(),
                prefix: prefix.clone(),
                region: region.clone(),
                endpoint: endpoint.clone(),
                ca: ca_cert.as_ref().map(|pem| !pem.trim().is_empty()),
            };
            location_writes(
                cluster,
                objects,
                &location,
                Given {
                    keys,
                    destination: destination.as_deref(),
                    ca_cert: ca_cert.as_deref(),
                },
                sealer,
            )
            .await?
        }
        BackupsPlanRequest::Schedule {
            cron,
            keep_days,
            namespaces,
        } => {
            let request = v::ScheduleRequest {
                cron: cron.clone(),
                keep_days: *keep_days,
                namespaces: namespaces.clone(),
            };
            if let Some(problem) = v::schedule_problem(&request) {
                return Err(invalid(problem));
            }
            let after = value(&v::schedule_object(
                namespace,
                schedule,
                &request,
                node_agent(cluster, namespace).await,
            ))?;
            change(
                &velero::SCHEDULES.resource(),
                namespace,
                v::SCHEDULE,
                schedule,
                after,
            )?
            .into_iter()
            .collect()
        }
        BackupsPlanRequest::Pause { paused } => {
            let current = schedule.ok_or_else(no_schedule)?;
            let after = value(&v::paused(current, *paused))?;
            change(
                &velero::SCHEDULES.resource(),
                namespace,
                v::SCHEDULE,
                Some(current),
                after,
            )?
            .into_iter()
            .collect()
        }
        BackupsPlanRequest::BackupNow => {
            let current = schedule.ok_or_else(no_schedule)?;
            let name = made.unwrap_or_default();
            let made = value(&v::backup_now(
                current,
                name,
                node_agent(cluster, namespace).await,
            ))?;
            vec![create(&velero::BACKUPS.resource(), namespace, name, made)]
        }
        BackupsPlanRequest::Restore {
            backup,
            namespace: source,
            into,
        } => {
            restore_writes(
                state,
                cluster,
                namespace,
                backup,
                source,
                into.as_deref(),
                made,
                &mut computed,
            )
            .await?
        }
        BackupsPlanRequest::AttachDomains {
            backup,
            namespace: source,
        } => {
            attach_writes(
                state,
                cluster,
                namespace,
                backup,
                source,
                made,
                &mut computed,
            )
            .await?
        }
    };
    computed.writes = writes;
    Ok(computed)
}

/// An empty list hands the retained location to Backups.
async fn check_location_owner(
    cluster: &dyn Cluster,
    writes: &[ClusterWrite],
) -> Result<(), ApiError> {
    let location = WriteTarget::of(
        &v::LOCATIONS.resource(),
        velero::server::DEFAULT,
        v::LOCATION,
    );
    if !writes.iter().any(|w| w.target == location) {
        return Ok(());
    }
    if location_in_settings(cluster).await? {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            "Velero's settings hold the backup location. Move it out of the settings first, then try again. The steps: https://oss.zeabur.com/docs/zeabur/upgrade/catalog-v4#velero",
        )));
    }
    Ok(())
}

pub(super) async fn location_in_settings(cluster: &dyn Cluster) -> Result<bool, ApiError> {
    let path = "configuration.backupStorageLocation";
    let set = super::components::helm_value(cluster, velero::server::DEFAULT, path).await?;
    Ok(set.is_some_and(|locations| locations.as_array().is_some_and(|l| !l.is_empty())))
}

/// Whether the location that Catalog v3 made still signs in with the keys the chart mounts, which
/// Catalog v4 no longer does. It stays when the settings give it up and when Velero is removed.
/// Catalog v3 fixed its `caCertRef` to the Secret `velero-ca`.
pub(super) async fn location_reads_chart_keys(cluster: &dyn Cluster) -> Result<bool, ApiError> {
    let found = locations(cluster, velero::server::DEFAULT).await?;
    let made =
        (found.into_iter().flatten()).find(|l| l.metadata.name.as_deref() == Some(v::LOCATION));
    Ok(made.is_some_and(|l| {
        let ca = l.spec.object_storage.ca_cert_ref;
        l.spec.credential.is_none() && ca.is_some_and(|ca| ca.name == "velero-ca")
    }))
}

/// Works out what setting the backup location or Zeabur's schedule, pausing or resuming it,
/// backing up now, restoring a project, or bringing back or moving its domains writes; writes
/// nothing. The keys of a location never appear in the answer.
#[utoipa::path(post, path = "/api/v1/cluster/backups/plan", tag = "cluster",
    operation_id = "planClusterBackups", request_body = BackupsPlanRequest,
    responses((status = 200, body = BackupsPlan),
              Problems<409>,
              Problems<403>,
              Problems<404>,
              Problems<422>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<BackupsPlanRequest>,
) -> Result<Json<BackupsPlan>, ApiError> {
    if let BackupsPlanRequest::Schedule { cron, .. } = &request
        && !cron::numeric(cron)
    {
        return Err(invalid("Enter five cron fields, such as 0 3 * * *."));
    }
    let sealer = crate::writes::sealer(&state, cluster.as_ref()).await?;
    let namespace = installed_velero(cluster.as_ref()).await?;
    let Found::Read(objects) = objects(cluster.as_ref(), &namespace).await? else {
        return Err(not_installed());
    };
    let now = (state.clock)();
    let at = now.strftime("%Y%m%d%H%M%S").to_string();
    let made = match &request {
        BackupsPlanRequest::BackupNow => Some(v::backup_name(v::SCHEDULE, &at)),
        BackupsPlanRequest::Restore { backup, .. }
        | BackupsPlanRequest::AttachDomains { backup, .. } => Some(v::backup_name(backup, &at)),
        BackupsPlanRequest::Location { .. }
        | BackupsPlanRequest::Schedule { .. }
        | BackupsPlanRequest::Pause { .. } => None,
    };
    let mut computed = compute(
        &state,
        cluster.as_ref(),
        &objects,
        &request,
        made.as_deref(),
        &sealer,
    )
    .await?;
    if let (Some(copy), BackupsPlanRequest::Restore { backup, .. }) = (
        computed.copy.as_mut().filter(|c| c.inventory.is_none()),
        &request,
    ) {
        match backup_download::resource_list(&state, cluster.as_ref(), backup).await {
            Ok(list) => copy.inventory = Some(v::inventory(&list, &copy.source)),
            Err(e) if made_with_another_key(&e) => return Err(e),
            Err(e) => copy.error = Some(e.0.to_status()),
        }
    }
    check_location_owner(cluster.as_ref(), &computed.writes).await?;
    let restoring = restores(&request);
    let (backup, restore) = if !restoring {
        (made.clone(), None)
    } else if computed.held.is_empty() {
        (None, made.clone())
    } else {
        (None, None)
    };
    let carries_sealed = computed
        .writes
        .iter()
        .any(|w| matches!(w.fill, Some(Fill::Sealed { .. })));
    Ok(Json(BackupsPlan {
        writes: computed.writes,
        expires_at: carries_sealed.then(|| sealer.expires_at()),
        backup,
        restore,
        copy: computed.copy,
        hosts: computed.hosts,
        held: computed.held,
    }))
}

/// Whether `request` creates a `Restore`.
const fn restores(request: &BackupsPlanRequest) -> bool {
    matches!(
        request,
        BackupsPlanRequest::Restore { .. } | BackupsPlanRequest::AttachDomains { .. }
    )
}

/// Why `write` is not one a backups plan for `request` makes with Velero in `namespace`, if it
/// is not.
fn out_of_scope(
    namespace: &str,
    request: &BackupsPlanRequest,
    write: &ClusterWrite,
) -> Option<&'static str> {
    let target = &write.target;
    let velero = [
        &v::LOCATIONS.resource(),
        &velero::SCHEDULES.resource(),
        &velero::BACKUPS.resource(),
        &v::RESTORES.resource(),
        &secrets(),
        &ResourceRef::of::<ConfigMap>(),
    ];
    let creates = matches!(write.write, Write::Create { .. });
    let owns = matches!(
        (&write.write, &write.fill),
        (Write::MergePatch { uid: None, body }, Some(Fill::OwnerUid))
            if *body == v::owned_by(&target.name, FILLED_AT_APPLY)
    ) && target.is("", "configmaps")
        && matches!(request, BackupsPlanRequest::Restore { .. });
    let fits = if velero.iter().any(|r| target.is(&r.group, &r.resource)) {
        target.namespace == namespace
            && (owns
                || matches!(
                    write.write,
                    Write::Create { .. } | Write::Patch { .. } | Write::Delete { .. }
                ))
    } else {
        target.is("", "namespaces")
            && creates
            && matches!(request, BackupsPlanRequest::Restore { namespace: source, into, .. }
                if target.name == *source || into.as_deref().map(str::trim) == Some(&target.name))
    };
    (!fits).then_some("a backups plan does not make that write")
}

/// The name of the `kind` in `group` that `writes` create.
fn created<'a>(writes: &'a [ClusterWrite], resource: &ResourceRef) -> Option<&'a WriteTarget> {
    writes
        .iter()
        .filter(|w| matches!(w.write, Write::Create { .. }))
        .map(|w| &w.target)
        .find(|t| t.is(&resource.group, &resource.resource))
}

/// Carries out a backups plan: checks each write is one this module makes, dry-runs every
/// write, then writes.
#[utoipa::path(post, path = "/api/v1/cluster/backups/apply", tag = "cluster",
    operation_id = "applyClusterBackups", request_body = BackupsApply,
    responses((status = 200, body = BackupsApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(apply): Json<BackupsApply>,
) -> Result<Json<BackupsApplied>, ApiError> {
    let shared = cluster;
    let cluster = shared.as_ref();
    let namespace = installed_velero(cluster).await?;
    crate::writes::in_scope(&apply.writes, |w| {
        out_of_scope(&namespace, &apply.request, w)
    })?;
    check_location_owner(cluster, &apply.writes).await?;
    let backup = created(&apply.writes, &velero::BACKUPS.resource()).map(|t| t.name.clone());
    let restore = created(&apply.writes, &v::RESTORES.resource()).map(|t| t.name.clone());
    let written = crate::writes::apply(&state, &shared, apply.writes).await?;
    if matches!(
        apply.request,
        BackupsPlanRequest::Schedule { .. } | BackupsPlanRequest::Pause { paused: false }
    ) {
        crate::used::tell(&state, zeabur_telemetry::Feature::BackupEnabled);
    }
    if matches!(apply.request, BackupsPlanRequest::Restore { .. }) {
        let restored =
            zeabur_telemetry::Feature::DataRestored(zeabur_telemetry::RestoreKind::Project);
        crate::used::tell(&state, restored);
    }
    Ok(Json(BackupsApplied {
        written,
        backup,
        restore,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restore_patches_a_config_map_only_to_name_its_owner() {
        let request: BackupsPlanRequest = serde_json::from_value(serde_json::json!({
            "op": "restore", "backup": "b", "namespace": "shop", "into": "shop-2"}))
        .unwrap();
        let patch = |body: Value| ClusterWrite {
            fill: Some(Fill::OwnerUid),
            ..ClusterWrite::new(
                WriteTarget::of(&ResourceRef::of::<ConfigMap>(), "velero", "b-1"),
                Write::MergePatch { uid: None, body },
                None,
                None,
            )
        };
        let owned = v::owned_by("b-1", FILLED_AT_APPLY);
        assert_eq!(
            out_of_scope("velero", &request, &patch(owned.clone())),
            None
        );
        let mut more = owned;
        json_patch::merge(&mut more, &serde_json::json!({"data": {"other": "x"}}));
        assert!(out_of_scope("velero", &request, &patch(more)).is_some());
        let another = v::owned_by("b-2", FILLED_AT_APPLY);
        assert!(out_of_scope("velero", &request, &patch(another)).is_some());
    }

    #[test]
    fn a_schedule_left_out_is_daily_at_three_and_leaves_retention_alone() {
        let request: BackupsPlanRequest =
            serde_json::from_value(serde_json::json!({"op":"schedule"})).unwrap();
        assert_eq!(
            request,
            BackupsPlanRequest::Schedule {
                cron: "0 3 * * *".to_owned(),
                keep_days: None,
                namespaces: Vec::new(),
            }
        );
    }

    #[test]
    fn debug_leaves_the_secret_access_key_out() {
        let request = BackupsPlanRequest::Location {
            bucket: "backups".to_owned(),
            prefix: String::new(),
            region: String::new(),
            endpoint: String::new(),
            access_key_id: "AKIA".to_owned(),
            secret_access_key: "S3CR3T".to_owned(),
            destination: None,
            ca_cert: None,
        };
        assert!(!format!("{request:?}").contains("S3CR3T"));
    }
}
