//! The whole cluster's backups as Velero keeps them, and the objects Zeabur writes to set them up.
//!
//! Where they go is a `BackupStorageLocation` [velero-bsl], when they run a `Schedule`
//! [velero-schedule], and how each went a `Backup` [velero-backup].
//!
//! # What Zeabur writes
//!
//! - The location `default` in Velero's namespace, through the AWS plugin, which speaks to any
//!   S3-compatible store (`s3Url`, path-style addressing) [velero-aws]. Its keys go in the Secret
//!   [`CREDENTIALS`] as an AWS credentials file under [`CREDENTIALS_KEY`], named by the location's
//!   `spec.credential` [velero-bsl]; a location that names no Secret keeps Velero's own. A store
//!   whose certificate a private CA signs has that CA in the Secret [`CA`] under [`CA_KEY`], named
//!   by `spec.objectStorage.caCertRef`, which must be in the location's namespace and replaces the
//!   deprecated `caCert` [velero-bsl-1.18].
//! - The schedule [`SCHEDULE`]: its cron, the namespaces it covers (`*` for all), its `ttl`, and
//!   file-system backup of every volume (`defaultVolumesToFsBackup`) [velero-fsb], since local-path
//!   volumes have no snapshots. That setting follows the node agent ([`NODE_AGENT`]): a cluster
//!   without it gets `false`, because Velero fails a backup that asks for file-system backup
//!   without the agent.
//! - A backup now: a `Backup` with the schedule's template and its `velero.io/schedule-name` label,
//!   named `<schedule>-<UTC time>`, as `velero backup create --from-schedule` makes one
//!   [velero-cli].
//! - A restore: a `Restore` of one namespace of a backup, named `<backup>-<UTC time>` as `velero
//!   restore create --from-backup` names one [velero-restore]. Velero skips an object that is
//!   already there [velero-restore], so Zeabur restores into a new project and leaves the original
//!   as it is:
//!   - while the namespace exists, into a new namespace through `namespaceMapping`
//!     [velero-restore]. Zeabur creates that namespace first as a project, so Velero keeps its
//!     labels. A resource modifier ([`paused_cron_jobs`]) sets `spec.suspend` on every CronJob, so
//!     the copy runs no scheduled job twice [velero-modifiers];
//!   - when the namespace no longer exists, under its own name.
//!
//!   Both leave out Ingresses and HTTPRoutes ([`HELD_BACK`]), so no restore claims a hostname
//!   before the person checks the project. The domains come back in a last step: a second
//!   `Restore` of only the routes ([`domains_restore`]), or a move from the project that serves
//!   them ([`moved_route`]).
//! - A download: a `DownloadRequest` for a backup's contents or its list of objects
//!   [velero-download]. Velero answers with a signed URL to the location.
//!
//! # Whether a location's status is current
//!
//! Velero checks each location every `spec.validationFrequency`, else every minute, and never
//! when it is `0s` [velero-bsl]; each check writes `status.lastValidationTime`. A phase whose
//! last check is older than three periods, and at least five minutes, is stale: Velero has
//! stopped checking, so the phase may no longer hold ([`check`]). Velero's message about a failed
//! check can name the endpoint and the bucket, so only its kind is sent ([`LocationProblem`]).
//!
//! # Sizes
//!
//! A `Backup` does not say how many bytes it holds. The bytes its file-system backups copied are
//! the sum of its `PodVolumeBackup`s' `status.progress.bytesDone`, by their
//! `velero.io/backup-name` label [velero-fsb]; objects add little to that.
//!
//! [velero-bsl]: https://velero.io/docs/v1.17/api-types/backupstoragelocation/
//! [velero-bsl-1.18]: https://velero.io/docs/v1.18/api-types/backupstoragelocation/
//! [velero-schedule]: https://velero.io/docs/v1.17/api-types/schedule/
//! [velero-backup]: https://velero.io/docs/v1.17/api-types/backup/
//! [velero-fsb]: https://velero.io/docs/v1.17/file-system-backup/
//! [velero-aws]: https://github.com/vmware-tanzu/velero-plugin-for-aws/blob/v1.13.0/backupstoragelocation.md
//! [velero-cli]: https://velero.io/docs/v1.17/backup-reference/
//! [velero-restore]: https://velero.io/docs/v1.17/restore-reference/
//! [velero-download]: https://velero.io/docs/v1.17/api-types/downloadrequest/
//! [velero-modifiers]: https://velero.io/docs/v1.17/restore-resource-modifiers/

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{ConfigMap, Secret, SecretKeySelector, TypedLocalObjectReference};
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::http_route::HttpRoute;
use zeabur_model::kernel::dns::is_dns_label;
use zeabur_model::kernel::s3::is_bucket_name;
use zeabur_model::{ObjectReference, Status};

pub use super::crd::Download;
use super::crd::{
    Backup, BackupPhase, BackupSpec, BackupStorageLocation, BackupStorageLocationSpec,
    DownloadPhase, DownloadRequest, DownloadRequestSpec, DownloadTarget, ObjectStorage,
    PodVolumeBackup, Restore, RestorePhase, RestoreSpec, Schedule, ScheduleSpec,
    StorageLocationPhase,
};
use crate::backups::{CoverageState, Outcome};
use crate::{Read, filled, wire_name};

/// `velero.io/v1` `BackupStorageLocation`, cluster-wide.
pub const LOCATIONS: Read = Read {
    group: "velero.io",
    version: "v1",
    resource: "backupstoragelocations",
    kind: "BackupStorageLocation",
};

/// `velero.io/v1` `PodVolumeBackup`, cluster-wide.
pub const POD_VOLUME_BACKUPS: Read = Read {
    group: "velero.io",
    version: "v1",
    resource: "podvolumebackups",
    kind: "PodVolumeBackup",
};

/// `velero.io/v1` `Restore`, cluster-wide.
pub const RESTORES: Read = Read {
    group: "velero.io",
    version: "v1",
    resource: "restores",
    kind: "Restore",
};

/// `velero.io/v1` `DownloadRequest`, cluster-wide.
pub const DOWNLOAD_REQUESTS: Read = Read {
    group: "velero.io",
    version: "v1",
    resource: "downloadrequests",
    kind: "DownloadRequest",
};

/// `gateway.networking.k8s.io/v1` `HTTPRoute`, cluster-wide.
pub const HTTP_ROUTES: Read = Read {
    group: "gateway.networking.k8s.io",
    version: "v1",
    resource: "httproutes",
    kind: "HTTPRoute",
};

/// The location Zeabur sets up, the one Velero's chart and CLI call `default`.
pub const LOCATION: &str = "default";
/// The schedule Zeabur sets up.
pub const SCHEDULE: &str = "zeabur";
/// The Secret holding the location's keys.
pub const CREDENTIALS: &str = "zeabur-backup-credentials";
/// Its key.
pub const CREDENTIALS_KEY: &str = "cloud";
/// The Secret holding the CA certificates of the location's store, in PEM.
pub const CA: &str = "zeabur-backup-ca";
/// Its key.
pub const CA_KEY: &str = "ca.crt";
/// The Secret holding the SSE-C key of a location Zeabur creates, as the catalog names it.
pub const BACKUP_KEY: &str = "velero-backup-key";
/// Its key. The AWS plugin needs a value of exactly 32 bytes.
pub const BACKUP_KEY_KEY: &str = "key";
/// The label Velero puts on a schedule's backups.
pub const SCHEDULE_LABEL: &str = "velero.io/schedule-name";
/// The label Velero puts on a volume backup, naming its backup.
pub const BACKUP_LABEL: &str = "velero.io/backup-name";
const API_VERSION: &str = "velero.io/v1";

/// Whether Velero can reach a location, from its `status.phase`. Sent as that phase, as Velero
/// writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationPhase {
    /// Velero's last check reached it.
    Available,
    /// Velero's last check failed.
    Unavailable,
    /// Not checked yet.
    Unknown,
}

/// Where backups go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroLocation)]
pub struct Location {
    /// Its name.
    pub name: String,
    /// Velero's namespace.
    pub namespace: String,
    /// Backups that name no location go here.
    pub default: bool,
    /// The object store plugin (`aws`).
    pub provider: String,
    /// The bucket.
    pub bucket: String,
    /// The folder in the bucket.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// The region.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// The S3-compatible endpoint (`s3Url`); absent for AWS itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// The Secret holding its keys; absent when it uses Velero's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// The Secret holding the CA certificates it trusts for the store (`caCertRef`); absent when
    /// it trusts the system's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ca_cert_ref: Option<String>,
    /// Velero's `status.phase`, as written (`Available`, `Unavailable`); absent before Velero
    /// checks it.
    #[serde(
        serialize_with = "written_phase",
        skip_serializing_if = "LocationPhase::unchecked"
    )]
    #[schema(value_type = Option<String>)]
    pub phase: LocationPhase,
    /// How it stands: not reachable, or the newest finished backup that wrote to it.
    pub state: CoverageState,
    /// When Velero last checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_validated_at: Option<Timestamp>,
    /// Whether `phase` is current: stale once Velero has not checked it for three of its
    /// periods, and at least five minutes.
    pub check: LocationCheck,
    /// What kind of failure Velero's last check met, when it is `Unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<LocationProblem>,
    /// How often Velero checks it; `None` when it does not, or the value does not read.
    #[serde(skip)]
    pub checks_every: Option<SignedDuration>,
    /// Why the object could not be read: `422 Invalid` when it does not match its definition.
    /// Every other field is then empty or unknown, and the row counts for nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
}

/// Whether a location's `phase` is current.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroLocationCheck)]
pub enum LocationCheck {
    /// Velero checked it within its period.
    Current,
    /// Velero has not checked it for longer: the phase may no longer hold.
    Stale,
    /// Velero has not checked it yet, or does not check it.
    Unknown,
}

/// The kind of failure Velero's last check of a location met, from its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroLocationProblem)]
pub enum LocationProblem {
    /// The store refused the keys.
    AccessDenied,
    /// The bucket does not exist.
    NotFound,
    /// The store did not answer.
    Unreachable,
    /// Anything else.
    Other,
}

/// When backups run and what they take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroSchedule)]
pub struct ScheduleView {
    /// Its name.
    pub name: String,
    /// Velero's namespace.
    pub namespace: String,
    /// The cron expression, in the Velero server's clock (UTC unless set otherwise).
    pub cron: String,
    /// No backups run while paused.
    pub paused: bool,
    /// How long each backup is kept, as Velero writes it (`168h0m0s`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttl: Option<String>,
    /// The same in whole days, when it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_days: Option<u32>,
    /// The namespaces it covers; empty for every namespace.
    pub namespaces: Vec<String>,
    /// The namespaces it leaves out.
    pub excluded: Vec<String>,
    /// It copies the files on every volume (file-system backup).
    pub fs_backup: bool,
    /// When it last made a backup, whatever became of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_backup: Option<Timestamp>,
    /// When its newest backup that left a copy in the store finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_success: Option<Timestamp>,
    /// The location its backups go to: the one its template names, else the default one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// Why Velero refused it (`status.validationErrors`).
    pub validation_errors: Vec<String>,
    /// It is the schedule Zeabur sets up ([`SCHEDULE`]).
    pub zeabur: bool,
    /// Why the object could not be read: `422 Invalid` when it does not match its definition.
    /// Every other field is then empty or unknown, and the row counts for nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Where its object is on the Objects page.
    pub object: ObjectReference,
}

/// Why a backup did not finish well, in the words the interface explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroFailure)]
pub enum Failure {
    /// The location could not be reached or does not exist.
    LocationUnavailable,
    /// Velero refused the backup's settings before it started.
    Invalid,
    /// It finished, but some objects or volumes were not copied.
    ItemsFailed,
    /// Anything else; `reason` says what Velero said.
    Other,
}

/// One backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroBackup)]
pub struct BackupView {
    /// Its name.
    pub name: String,
    /// The schedule that made it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// The location it wrote to: the one `spec.storageLocation` names, else the default one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// The namespaces it covers; empty for every namespace.
    pub namespaces: Vec<String>,
    /// Velero's phase.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// How it went.
    pub outcome: Outcome,
    /// When it started, else when its object was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When it finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// When Velero deletes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
    /// Objects copied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<u64>,
    /// Objects it set out to copy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_items: Option<u64>,
    /// Errors Velero counted.
    pub errors: u64,
    /// Warnings Velero counted.
    pub warnings: u64,
    /// Bytes its file-system backups copied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Why `bytes` is not known: its volume backups that do not match their definition, so any
    /// sum of the others would be too small.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bytes_errors: Vec<Status>,
    /// Why it did not finish well.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// Velero's own words for it (`failureReason`, `validationErrors`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Why the object could not be read: `422 Invalid` when it does not match its definition.
    /// Every other field is then empty or unknown, and the row counts for nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Where its object is on the Objects page.
    pub object: ObjectReference,
}

impl BackupView {
    /// A backup that does not read as its kind: only its name and why. Its outcome is unknown, so
    /// no answer about the newest backup rests on it.
    #[must_use]
    pub fn unreadable(namespace: &str, name: &str, error: Status) -> Self {
        Self {
            name: name.to_owned(),
            schedule: None,
            location: None,
            namespaces: Vec::new(),
            phase: None,
            outcome: Outcome::Unknown,
            started_at: None,
            finished_at: None,
            expires_at: None,
            items: None,
            total_items: None,
            errors: 0,
            warnings: 0,
            bytes: None,
            bytes_errors: Vec::new(),
            failure: None,
            reason: None,
            error: Some(error),
            object: super::BACKUPS.object(namespace, name),
        }
    }

    /// The time it is sorted by: [`crate::backups::started_at`].
    #[must_use]
    pub const fn time(&self) -> Option<Timestamp> {
        self.started_at
    }
}

/// One restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroRestore)]
pub struct RestoreView {
    /// Its name.
    pub name: String,
    /// The backup it restores.
    pub backup: String,
    /// The namespaces it restores; empty for every namespace of the backup.
    pub namespaces: Vec<String>,
    /// The new namespace it restores into, when it maps one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    /// Velero's phase.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// How it went.
    pub outcome: Outcome,
    /// When it started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When it finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// Errors Velero counted.
    pub errors: u64,
    /// Warnings Velero counted, such as objects that were already there.
    pub warnings: u64,
    /// Velero's own words when it failed (`failureReason`, `validationErrors`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The only kinds it restores (`includedResources`), as `resource.group`; empty for all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<String>,
    /// Why the object could not be read: `422 Invalid` when it does not match its definition.
    /// Every other field is then empty or unknown, and the row counts for nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Where its object is on the Objects page.
    pub object: ObjectReference,
}

impl Location {
    /// A location that does not read as its kind: only its name and why.
    #[must_use]
    pub fn unreadable(namespace: &str, name: &str, error: Status) -> Self {
        Self {
            name: name.to_owned(),
            namespace: namespace.to_owned(),
            default: false,
            provider: String::new(),
            bucket: String::new(),
            prefix: None,
            region: None,
            endpoint: None,
            credential: None,
            ca_cert_ref: None,
            phase: LocationPhase::Unknown,
            state: CoverageState::Unknown,
            last_validated_at: None,
            check: LocationCheck::Unknown,
            problem: None,
            checks_every: None,
            error: Some(error),
        }
    }
}

impl ScheduleView {
    /// A schedule that does not read as its kind: only its name and why.
    #[must_use]
    pub fn unreadable(namespace: &str, name: &str, error: Status) -> Self {
        Self {
            name: name.to_owned(),
            namespace: namespace.to_owned(),
            cron: String::new(),
            paused: false,
            ttl: None,
            keep_days: None,
            namespaces: Vec::new(),
            excluded: Vec::new(),
            fs_backup: false,
            last_backup: None,
            last_success: None,
            location: None,
            validation_errors: Vec::new(),
            zeabur: name == SCHEDULE,
            error: Some(error),
            object: super::SCHEDULES.object(namespace, name),
        }
    }
}

impl RestoreView {
    /// A restore that does not read as its kind: only its name and why.
    #[must_use]
    pub fn unreadable(namespace: &str, name: &str, error: Status) -> Self {
        Self {
            name: name.to_owned(),
            backup: String::new(),
            namespaces: Vec::new(),
            into: None,
            phase: None,
            outcome: Outcome::Unknown,
            started_at: None,
            finished_at: None,
            errors: 0,
            warnings: 0,
            reason: None,
            resources: Vec::new(),
            error: Some(error),
            object: RESTORES.object(namespace, name),
        }
    }
}

fn namespace(meta: &ObjectMeta) -> String {
    meta.namespace.clone().unwrap_or_default()
}

fn name(meta: &ObjectMeta) -> String {
    meta.name.clone().unwrap_or_default()
}

/// A count Velero writes, as a `u64`; `None` when absent or negative.
fn count(value: Option<i64>) -> Option<u64> {
    value.and_then(|n| u64::try_from(n).ok())
}

impl LocationPhase {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes a reference"
    )]
    const fn unchecked(&self) -> bool {
        matches!(self, Self::Unknown)
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's serialize_with passes a reference"
)]
fn written_phase<S: serde::Serializer>(
    phase: &LocationPhase,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match phase {
        LocationPhase::Available => serializer.serialize_str("Available"),
        LocationPhase::Unavailable => serializer.serialize_str("Unavailable"),
        LocationPhase::Unknown => serializer.serialize_none(),
    }
}

/// A location as the interface shows it.
#[must_use]
pub fn location(object: &BackupStorageLocation) -> Location {
    let read = object.clone();
    let status = read.status.unwrap_or_default();
    let phase = match status.phase {
        Some(StorageLocationPhase::Available) => LocationPhase::Available,
        Some(StorageLocationPhase::Unavailable) => LocationPhase::Unavailable,
        None => LocationPhase::Unknown,
    };
    let spec = read.spec;
    let config = spec.config.unwrap_or_default();
    let storage = spec.object_storage;
    Location {
        name: name(&object.metadata),
        namespace: namespace(&object.metadata),
        default: spec.default == Some(true),
        provider: spec.provider,
        bucket: storage.bucket,
        prefix: filled(storage.prefix.as_ref()),
        region: filled(config.get("region")),
        endpoint: filled(config.get("s3Url")),
        credential: filled(spec.credential.map(|c| c.name).as_ref()),
        ca_cert_ref: filled(storage.ca_cert_ref.map(|r| r.name).as_ref()),
        phase,
        state: CoverageState::Unknown,
        last_validated_at: status.last_validation_time.map(|t| t.0),
        check: LocationCheck::Unknown,
        problem: (phase == LocationPhase::Unavailable)
            .then(|| problem(status.message.as_deref().unwrap_or_default())),
        checks_every: checks_every(spec.validation_frequency.as_deref()),
        error: None,
    }
}

/// Velero's period when neither the location nor the server sets one [velero-bsl].
const VALIDATION_FREQUENCY: SignedDuration = SignedDuration::from_secs(60);

/// How often Velero checks a location with `validationFrequency`: `None` when `0s` turns the
/// checks off, or when the value does not read as a duration.
fn checks_every(frequency: Option<&str>) -> Option<SignedDuration> {
    let every = frequency.map_or(Ok(VALIDATION_FREQUENCY), str::parse::<SignedDuration>);
    every.ok().filter(SignedDuration::is_positive)
}

/// Whether a phase last checked at `last`, by a Velero that checks `every` period, is current at
/// `now`: stale once the check is older than three periods and at least five minutes.
#[must_use]
pub fn check(
    last: Option<Timestamp>,
    every: Option<SignedDuration>,
    now: Timestamp,
) -> LocationCheck {
    let (Some(last), Some(every)) = (last, every) else {
        return LocationCheck::Unknown;
    };
    let allowed = every
        .checked_mul(3)
        .unwrap_or(SignedDuration::MAX)
        .max(SignedDuration::from_mins(5));
    if now.duration_since(last) > allowed {
        LocationCheck::Stale
    } else {
        LocationCheck::Current
    }
}

/// The kind of failure in Velero's message about a check. The message itself, which can name
/// the endpoint, the bucket and the store's answer, is not kept.
fn problem(message: &str) -> LocationProblem {
    let message = message.to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| message.contains(w));
    if says(&[
        "accessdenied",
        "access denied",
        "invalidaccesskeyid",
        "signaturedoesnotmatch",
        "forbidden",
        "status code: 403",
    ]) {
        LocationProblem::AccessDenied
    } else if says(&["nosuchbucket", "status code: 404"]) {
        LocationProblem::NotFound
    } else if says(&[
        "no such host",
        "connection refused",
        "i/o timeout",
        "deadline exceeded",
        "network is unreachable",
        "no route to host",
    ]) {
        LocationProblem::Unreachable
    } else {
        LocationProblem::Other
    }
}

/// `168h0m0s` as 7; `None` for anything but whole days.
#[must_use]
pub fn keep_days(ttl: &str) -> Option<u32> {
    let hours: u32 = ttl
        .strip_suffix("h0m0s")
        .or_else(|| ttl.strip_suffix('h'))?
        .parse()
        .ok()?;
    (hours > 0 && hours.is_multiple_of(24)).then_some(hours / 24)
}

/// `days` as Velero writes a `ttl`.
#[must_use]
pub fn ttl(days: u32) -> String {
    format!("{}h0m0s", u64::from(days) * 24)
}

/// The namespaces a backup spec's `includedNamespaces` covers; empty for every namespace.
fn covered(included: Option<Vec<String>>) -> Vec<String> {
    let included = included.unwrap_or_default();
    if included.iter().any(|n| n == "*") {
        Vec::new()
    } else {
        included
    }
}

/// A schedule as the interface shows it, with the location its backups go to among `locations`
/// and its newest backup among `backups` that left a copy.
#[must_use]
pub fn schedule(object: &Schedule, locations: &[Location], backups: &[BackupView]) -> ScheduleView {
    let read = object.clone();
    let status = read.status.unwrap_or_default();
    let template = read.spec.template;
    let ttl = filled(template.ttl.as_ref());
    let own = name(&object.metadata);
    let last_success = backups
        .iter()
        .filter(|b| {
            b.schedule.as_ref() == Some(&own)
                && matches!(b.outcome, Outcome::Succeeded | Outcome::PartiallyFailed)
        })
        .filter_map(|b| b.finished_at.or(b.started_at))
        .max();
    ScheduleView {
        last_success,
        location: destination(template.storage_location.as_ref(), locations).0,
        name: name(&object.metadata),
        namespace: namespace(&object.metadata),
        cron: read.spec.schedule,
        paused: read.spec.paused == Some(true),
        keep_days: ttl.as_deref().and_then(keep_days),
        ttl,
        namespaces: covered(template.included_namespaces),
        excluded: template.excluded_namespaces.unwrap_or_default(),
        fs_backup: template.default_volumes_to_fs_backup == Some(true),
        last_backup: status.last_backup.map(|t| t.0),
        validation_errors: status.validation_errors.unwrap_or_default(),
        zeabur: object.metadata.name.as_deref() == Some(SCHEDULE),
        error: None,
        object: super::SCHEDULES.object(&namespace(&object.metadata), &name(&object.metadata)),
    }
}

/// The bytes each backup's file-system backups copied, by backup name.
#[must_use]
pub fn volume_bytes(pod_volume_backups: &[PodVolumeBackup]) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for pvb in pod_volume_backups {
        let Some(backup) = pvb
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(BACKUP_LABEL))
        else {
            continue;
        };
        let done = pvb
            .status
            .as_ref()
            .and_then(|s| s.progress.as_ref())
            .and_then(|p| count(p.bytes_done));
        let total: &mut u64 = out.entry(backup.clone()).or_default();
        *total = total.saturating_add(done.unwrap_or(0));
    }
    out
}

/// What went wrong, from the phase and the phase of the location the backup goes to. Velero's
/// own words are only shown, as `reason`.
const fn failure(
    phase: Option<&BackupPhase>,
    location: Option<LocationPhase>,
    errors: u64,
) -> Option<Failure> {
    let unreachable = matches!(location, Some(LocationPhase::Unavailable));
    match phase {
        Some(BackupPhase::FailedValidation | BackupPhase::Failed) if unreachable => {
            Some(Failure::LocationUnavailable)
        }
        Some(BackupPhase::FailedValidation) => Some(Failure::Invalid),
        Some(BackupPhase::Failed) => Some(Failure::Other),
        Some(
            BackupPhase::PartiallyFailed
            | BackupPhase::WaitingForPluginOperationsPartiallyFailed
            | BackupPhase::FinalizingPartiallyFailed,
        ) => Some(Failure::ItemsFailed),
        Some(BackupPhase::Completed) if errors > 0 => Some(Failure::ItemsFailed),
        Some(
            BackupPhase::New
            | BackupPhase::Queued
            | BackupPhase::ReadyToStart
            | BackupPhase::InProgress
            | BackupPhase::WaitingForPluginOperations
            | BackupPhase::Finalizing
            | BackupPhase::Completed
            | BackupPhase::Deleting,
        )
        | None => None,
    }
}

/// Velero's own words for why a backup or restore failed: `failureReason`, else its
/// `validationErrors`.
fn reason(failure_reason: Option<&String>, validation: Option<&[String]>) -> Option<String> {
    let validation = validation.unwrap_or_default();
    filled(failure_reason).or_else(|| (!validation.is_empty()).then(|| validation.join("; ")))
}

/// Sets each location's `check` at `now`, and its `state` from the backups that wrote to it.
///
/// Velero's failed check comes first, then the newest finished backup's outcome. A stale
/// `Available` says nothing about now. `backups_unread` says some backup did not read or the
/// list was refused, so what the rest show may hide a later failure.
pub fn locate(
    locations: &mut [Location],
    backups: &[BackupView],
    backups_unread: bool,
    now: Timestamp,
) {
    for location in locations {
        location.check = check(location.last_validated_at, location.checks_every, now);
        let phase = match location.check {
            LocationCheck::Stale if location.phase == LocationPhase::Available => {
                LocationPhase::Unknown
            }
            LocationCheck::Current | LocationCheck::Stale | LocationCheck::Unknown => {
                location.phase
            }
        };
        location.state = location_state(phase, &location.name, backups, backups_unread);
    }
}

fn location_state(
    phase: LocationPhase,
    name: &str,
    backups: &[BackupView],
    backups_unread: bool,
) -> CoverageState {
    if phase == LocationPhase::Unavailable {
        return CoverageState::Failing;
    }
    if backups_unread || phase == LocationPhase::Unknown {
        return CoverageState::Unknown;
    }
    let newest = backups
        .iter()
        .filter(|b| b.location.as_deref() == Some(name) && b.outcome != Outcome::Running)
        .max_by(|a, b| a.time().cmp(&b.time()).then_with(|| b.name.cmp(&a.name)));
    match newest.map(|b| b.outcome) {
        Some(Outcome::Failed | Outcome::PartiallyFailed) => CoverageState::Failing,
        Some(Outcome::Succeeded) => CoverageState::Ok,
        Some(Outcome::Unknown) => CoverageState::Unknown,
        Some(Outcome::Running) | None => CoverageState::Waiting,
    }
}

/// The location a backup spec goes to: the one `storageLocation` names, else the default one
/// among `locations`; with that location when it is there.
fn destination<'a>(
    named: Option<&String>,
    locations: &'a [Location],
) -> (Option<String>, Option<&'a Location>) {
    let named = filled(named);
    let found = locations
        .iter()
        .find(|l| named.as_ref().map_or(l.default, |n| *n == l.name));
    (named.or_else(|| found.map(|l| l.name.clone())), found)
}

/// A backup as the interface shows it; `bytes` from [`volume_bytes`]. Its location is the one
/// `spec.storageLocation` names, else the default one, among `locations`.
#[must_use]
pub fn backup(
    object: &Backup,
    bytes: &BTreeMap<String, u64>,
    locations: &[Location],
) -> BackupView {
    let read = object.clone();
    let status = read.status.unwrap_or_default();
    let phase = status.phase.as_ref();
    let errors = count(status.errors).unwrap_or(0);
    let (destination, written_to) = destination(read.spec.storage_location.as_ref(), locations);
    let location = written_to.map(|l| l.phase);
    let progress = status.progress.unwrap_or_default();
    let name = name(&object.metadata);
    BackupView {
        schedule: object
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(SCHEDULE_LABEL))
            .cloned(),
        location: destination,
        namespaces: covered(read.spec.included_namespaces),
        failure: failure(phase, location, errors),
        phase: phase.and_then(wire_name),
        outcome: super::outcome(phase),
        started_at: crate::backups::started_at(
            status.start_timestamp.map(|t| t.0),
            &object.metadata,
        ),
        finished_at: status.completion_timestamp.map(|t| t.0),
        expires_at: status.expiration.map(|t| t.0),
        items: count(progress.items_backed_up),
        total_items: count(progress.total_items),
        errors,
        warnings: count(status.warnings).unwrap_or(0),
        bytes: bytes.get(&name).copied(),
        bytes_errors: Vec::new(),
        reason: reason(
            status.failure_reason.as_ref(),
            status.validation_errors.as_deref(),
        ),
        error: None,
        object: super::BACKUPS.object(&namespace(&object.metadata), &name),
        name,
    }
}

/// A restore as the interface shows it; one without a phase is new, not yet taken up.
#[must_use]
pub fn restore(object: &Restore) -> RestoreView {
    let read = object.clone();
    let status = read.status.unwrap_or_default();
    let outcome = match status.phase {
        Some(RestorePhase::Completed) => Outcome::Succeeded,
        Some(RestorePhase::PartiallyFailed) => Outcome::PartiallyFailed,
        Some(RestorePhase::Failed | RestorePhase::FailedValidation) => Outcome::Failed,
        Some(
            RestorePhase::New
            | RestorePhase::InProgress
            | RestorePhase::WaitingForPluginOperations
            | RestorePhase::WaitingForPluginOperationsPartiallyFailed
            | RestorePhase::Finalizing
            | RestorePhase::FinalizingPartiallyFailed,
        )
        | None => Outcome::Running,
    };
    let spec = read.spec;
    RestoreView {
        name: name(&object.metadata),
        backup: spec.backup_name.unwrap_or_default(),
        into: spec.namespace_mapping.and_then(|m| m.into_values().next()),
        namespaces: covered(spec.included_namespaces),
        outcome,
        started_at: status.start_timestamp.map(|t| t.0),
        finished_at: status.completion_timestamp.map(|t| t.0),
        errors: count(status.errors).unwrap_or(0),
        warnings: count(status.warnings).unwrap_or(0),
        resources: spec
            .included_resources
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r != "*")
            .collect(),
        phase: status.phase.as_ref().and_then(wire_name),
        reason: reason(
            status.failure_reason.as_ref(),
            status.validation_errors.as_deref(),
        ),
        error: None,
        object: RESTORES.object(&namespace(&object.metadata), &name(&object.metadata)),
    }
}

/// Where backups should go, as a person sets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroLocationRequest)]
pub struct LocationRequest {
    /// The bucket.
    pub bucket: String,
    /// A folder in the bucket; the bucket's top when empty.
    #[serde(default)]
    pub prefix: String,
    /// The region; `us-east-1` when empty, which most S3-compatible stores accept.
    #[serde(default)]
    pub region: String,
    /// The endpoint, `https://…`; empty for AWS S3 itself.
    #[serde(default)]
    pub endpoint: String,
    /// Whether it trusts the CA in [`CA`]: `true` names it in `caCertRef`, `false` removes a
    /// `caCertRef` to it, and `None` keeps what the location names.
    #[serde(skip)]
    pub ca: Option<bool>,
}

/// When backups run and what they take, as a person sets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroScheduleRequest)]
pub struct ScheduleRequest {
    /// Five cron fields, in the Velero server's clock.
    pub cron: String,
    /// How many days each backup is kept, 1 to 365.
    pub keep_days: u32,
    /// The namespaces to back up; empty for every namespace.
    #[serde(default)]
    pub namespaces: Vec<String>,
}

const DEFAULT_REGION: &str = "us-east-1";

/// Why a location request cannot be written, in a sentence; `None` when it can.
#[must_use]
pub fn location_problem(request: &LocationRequest) -> Option<String> {
    if !is_bucket_name(request.bucket.trim()) {
        return Some(
            "Enter a bucket name of 3 to 63 lowercase letters, digits, dots and hyphens.".into(),
        );
    }
    let endpoint = request.endpoint.trim();
    let scheme = endpoint
        .strip_prefix("https://")
        .or_else(|| endpoint.strip_prefix("http://"));
    if !endpoint.is_empty() && scheme.is_none_or(|rest| rest.is_empty() || rest.contains(' ')) {
        return Some("Enter the endpoint as an http:// or https:// address.".into());
    }
    if request.prefix.contains("..") || request.prefix.chars().any(char::is_whitespace) {
        return Some("Enter a folder without spaces or \"..\".".into());
    }
    None
}

fn cron_ok(cron: &str) -> bool {
    let fields: Vec<&str> = cron.split_whitespace().collect();
    fields.len() == 5
        && fields.iter().all(|f| {
            f.bytes()
                .all(|b| b.is_ascii_digit() || b",-*/".contains(&b))
        })
}

/// How many days a schedule may keep each backup.
pub const KEEP_DAYS: std::ops::RangeInclusive<u32> = 1..=365;

/// The schedule a request without one gets: every day at 03:00 in the Velero server's clock.
pub const DEFAULT_CRON: &str = "0 3 * * *";

/// How many days a request without them keeps each backup.
pub const DEFAULT_KEEP_DAYS: u32 = 7;

/// The longest namespace name.
pub const NAMESPACE_MAX: usize = 63;

/// Why a schedule request cannot be written, in a sentence; `None` when it can.
#[must_use]
pub fn schedule_problem(request: &ScheduleRequest) -> Option<String> {
    if !cron_ok(&request.cron) {
        return Some("Enter the schedule as five cron fields, such as 0 3 * * *.".into());
    }
    if !KEEP_DAYS.contains(&request.keep_days) {
        return Some("Keep backups from 1 to 365 days.".into());
    }
    if let Some(bad) = request.namespaces.iter().find(|n| !is_dns_label(n)) {
        return Some(format!("{bad:?} is not a namespace name."));
    }
    None
}

fn meta(namespace: &str, name: &str) -> ObjectMeta {
    ObjectMeta {
        name: Some(name.to_owned()),
        namespace: Some(namespace.to_owned()),
        ..ObjectMeta::default()
    }
}

/// The location as it will be: `current` with the request's fields, or a new default location.
/// Whatever else `current` sets stays.
///
/// `credential` names the Secret with its keys, or keeps the one it names (none: Velero's own).
/// A new location has the store encrypt every object with the key in [`BACKUP_KEY`] (SSE-C).
/// A current location keeps its encryption: a key added later makes older objects unreadable
/// on stores that refuse SSE-C headers for objects written without them.
#[must_use]
pub fn location_object(
    namespace: &str,
    current: Option<&BackupStorageLocation>,
    request: &LocationRequest,
    credential: bool,
) -> BackupStorageLocation {
    let mut object = current.cloned().unwrap_or_else(|| BackupStorageLocation {
        metadata: meta(namespace, LOCATION),
        spec: BackupStorageLocationSpec {
            provider: "aws".to_owned(),
            default: Some(true),
            config: Some(BTreeMap::from([(
                "customerKeyEncryptionSecret".to_owned(),
                format!("{BACKUP_KEY}/{BACKUP_KEY_KEY}"),
            )])),
            credential: None,
            object_storage: ObjectStorage::default(),
            validation_frequency: None,
            other: Map::new(),
        },
        status: None,
    });
    let region = match request.region.trim() {
        "" => DEFAULT_REGION,
        region => region,
    };
    let prefix = request.prefix.trim().trim_matches('/');
    let spec = &mut object.spec;
    let storage = &mut spec.object_storage;
    request.bucket.trim().clone_into(&mut storage.bucket);
    storage.prefix = (!prefix.is_empty()).then(|| prefix.to_owned());
    match request.ca {
        Some(true) => {
            // Velero refuses a location with both.
            storage.ca_cert = None;
            storage.ca_cert_ref = Some(SecretKeySelector {
                name: CA.to_owned(),
                key: CA_KEY.to_owned(),
                optional: None,
            });
        }
        Some(false) => {
            if storage.ca_cert_ref.as_ref().map(|r| r.name.as_str()) == Some(CA) {
                storage.ca_cert_ref = None;
            }
        }
        None => {}
    }
    let config = spec.config.get_or_insert_default();
    config.insert("region".to_owned(), region.to_owned());
    let endpoint = request.endpoint.trim().trim_end_matches('/');
    if endpoint.is_empty() {
        config.remove("s3Url");
        config.remove("s3ForcePathStyle");
    } else {
        config.insert("s3Url".to_owned(), endpoint.to_owned());
        config.insert("s3ForcePathStyle".to_owned(), "true".to_owned());
    }
    if credential {
        spec.credential = Some(SecretKeySelector {
            name: CREDENTIALS.to_owned(),
            key: CREDENTIALS_KEY.to_owned(),
            optional: None,
        });
    }
    object
}

/// The Secret with the CA certificates `pem` of the location's store.
#[must_use]
pub fn ca_secret(namespace: &str, pem: &str) -> Secret {
    opaque_secret(namespace, CA, CA_KEY, pem.trim())
}

/// The keys as the AWS plugin reads them, an AWS shared credentials file.
#[must_use]
pub fn credentials_file(access_key_id: &str, secret_access_key: &str) -> String {
    format!(
        "[default]\naws_access_key_id={}\naws_secret_access_key={}\n",
        access_key_id.trim(),
        secret_access_key.trim()
    )
}

fn opaque_secret(namespace: &str, name: &str, key: &str, value: &str) -> Secret {
    Secret {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(namespace.to_owned()),
            ..ObjectMeta::default()
        },
        type_: Some("Opaque".to_owned()),
        string_data: Some(BTreeMap::from([(key.to_owned(), value.to_owned())])),
        ..Secret::default()
    }
}

/// The Secret with the SSE-C key `key` of a new location.
#[must_use]
pub fn backup_key_secret(namespace: &str, key: &str) -> Secret {
    opaque_secret(namespace, BACKUP_KEY, BACKUP_KEY_KEY, key)
}

/// The Secret with the keys under `string_data`, as Zeabur writes it with `stringData`.
#[must_use]
pub fn credentials_secret(namespace: &str, string_data: &str) -> Secret {
    opaque_secret(namespace, CREDENTIALS, CREDENTIALS_KEY, string_data)
}

/// The name of Velero's node agent, the DaemonSet that copies volume files.
pub const NODE_AGENT: &str = "node-agent";

/// The schedule as it will be: `current` with the request's fields, or Zeabur's new schedule.
/// Whatever else `current` sets (hooks, other filters, its location) stays.
///
/// `node_agent` is whether the node agent runs; `None` when that is not known, which keeps the
/// file-system backup setting of `current` and turns it off in a new schedule.
#[must_use]
pub fn schedule_object(
    namespace: &str,
    current: Option<&Schedule>,
    request: &ScheduleRequest,
    node_agent: Option<bool>,
) -> Schedule {
    let mut object = current.cloned().unwrap_or_else(|| Schedule {
        metadata: meta(namespace, SCHEDULE),
        spec: ScheduleSpec {
            schedule: String::new(),
            template: BackupSpec::default(),
            paused: None,
            other: Map::new(),
        },
        status: None,
    });
    object.spec.schedule = request
        .cron
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let namespaces = if request.namespaces.is_empty() {
        vec!["*".to_owned()]
    } else {
        request.namespaces.clone()
    };
    let template = &mut object.spec.template;
    template.included_namespaces = Some(namespaces);
    template.ttl = Some(ttl(request.keep_days));
    if let Some(files) = node_agent.or_else(|| current.is_none().then_some(false)) {
        template.default_volumes_to_fs_backup = Some(files);
    }
    object
}

/// The schedule paused or resumed.
#[must_use]
pub fn paused(current: &Schedule, paused: bool) -> Schedule {
    let mut object = current.clone();
    object.spec.paused = Some(paused);
    object
}

/// The name of a backup made now from `schedule`, as `velero backup create --from-schedule`
/// names it: the schedule's name and the UTC time as `YYYYMMDDhhmmss`.
#[must_use]
pub fn backup_name(schedule: &str, compact_time: &str) -> String {
    format!("{schedule}-{compact_time}")
}

/// A backup now with `schedule`'s template, labelled as the schedule's. Without the node agent
/// (`node_agent` is `Some(false)`) it does not ask for file-system backup.
#[must_use]
pub fn backup_now(schedule: &Schedule, name: &str, node_agent: Option<bool>) -> Backup {
    let mut labels = schedule.metadata.labels.clone().unwrap_or_default();
    labels.insert(
        SCHEDULE_LABEL.to_owned(),
        schedule.metadata.name.clone().unwrap_or_default(),
    );
    let mut spec = schedule.spec.template.clone();
    if node_agent == Some(false) && spec.default_volumes_to_fs_backup == Some(true) {
        spec.default_volumes_to_fs_backup = Some(false);
    }
    Backup {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: schedule.metadata.namespace.clone(),
            labels: Some(labels),
            ..ObjectMeta::default()
        },
        spec,
        status: None,
    }
}

/// What is wrong with restoring `namespace` from a backup of `covered` (empty for every
/// namespace); `None` when nothing is.
#[must_use]
pub fn restore_problem(covered: &[String], namespace: &str) -> Option<String> {
    if namespace.is_empty() {
        return Some("Choose the namespace to restore.".to_owned());
    }
    (!covered.is_empty() && !covered.iter().any(|n| n == namespace))
        .then(|| format!("The backup does not hold the namespace {namespace}."))
}

/// What is wrong with `into` as the name of a new namespace; `None` when nothing is.
#[must_use]
pub fn new_namespace_problem(source: &str, into: &str) -> Option<String> {
    if into == source {
        return Some(format!(
            "{source} still exists; choose another name for the new project."
        ));
    }
    if into.starts_with("kube-") {
        return Some(format!(
            "Names starting with kube- are kept for Kubernetes; {into} cannot be a project."
        ));
    }
    (!is_dns_label(into)).then(|| {
        format!(
            "{into:?} cannot name a namespace: use at most 63 lowercase letters, digits and \
             hyphens, starting and ending with a letter or digit."
        )
    })
}

/// The kinds that carry hostnames, as Velero names them (`resource.group`) [velero-restore].
pub const ROUTES: [&str; 2] = [
    "ingresses.networking.k8s.io",
    "httproutes.gateway.networking.k8s.io",
];

/// The kinds every project restore leaves out, so it claims no hostname.
///
/// These are the [`ROUTES`], and cert-manager's certificates and ACME challenges for those
/// hostnames. cert-manager makes the certificates again when a route comes back.
pub const HELD_BACK: [&str; 6] = [
    ROUTES[0],
    ROUTES[1],
    "certificates.cert-manager.io",
    "certificaterequests.cert-manager.io",
    "orders.acme.cert-manager.io",
    "challenges.acme.cert-manager.io",
];

fn restore_spec(backup: &str, source: &str, into: &str) -> RestoreSpec {
    RestoreSpec {
        backup_name: Some(backup.to_owned()),
        included_namespaces: Some(vec![source.to_owned()]),
        namespace_mapping: (into != source)
            .then(|| BTreeMap::from([(source.to_owned(), into.to_owned())])),
        ..RestoreSpec::default()
    }
}

fn kinds(kinds: &[&str]) -> Vec<String> {
    kinds.iter().map(|k| (*k).to_owned()).collect()
}

/// A restore of `source` from `backup` without the [`HELD_BACK`] kinds, in Velero's namespace
/// `namespace`.
///
/// With `into`, the restore goes into that new namespace and applies the resource modifier of
/// the same name ([`paused_cron_jobs`]). Without it, the restore keeps the name `source`.
#[must_use]
pub fn restore_object(
    namespace: &str,
    name: &str,
    backup: &str,
    source: &str,
    into: Option<&str>,
) -> Restore {
    let mut spec = restore_spec(backup, source, into.unwrap_or(source));
    spec.excluded_resources = Some(kinds(&HELD_BACK));
    if into.is_some() {
        spec.resource_modifier = Some(TypedLocalObjectReference {
            api_group: None,
            kind: "ConfigMap".to_owned(),
            name: name.to_owned(),
        });
    }
    Restore {
        metadata: meta(namespace, name),
        spec,
        status: None,
    }
}

/// The resource modifier `name` in Velero's namespace `namespace`: Velero sets `spec.suspend` on
/// each CronJob of `source` before it creates it [velero-modifiers].
///
/// The rules match the namespace in the backup, not the mapped one. Velero reads a JSON Patch
/// `value` of `"true"` as the boolean.
#[must_use]
pub fn paused_cron_jobs(namespace: &str, name: &str, source: &str) -> ConfigMap {
    let rules = format!(
        "version: v1\n\
         resourceModifierRules:\n\
         - conditions:\n    groupResource: cronjobs.batch\n    namespaces:\n    - {source}\n  \
         patches:\n  - operation: add\n    path: /spec/suspend\n    value: \"true\"\n"
    );
    ConfigMap {
        metadata: meta(namespace, name),
        data: Some(BTreeMap::from([("cronjobs.yaml".to_owned(), rules)])),
        ..ConfigMap::default()
    }
}

/// The JSON Patch that makes the `Restore` `restore` own an object, so the garbage collector
/// deletes the object with it; `None` when `restore` has no `uid` yet.
///
/// Edge: the patch is the wire body of the write.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "the patch is the wire body of the write"
)]
pub fn owned_by(restore: &Restore) -> Option<Value> {
    let uid = restore.metadata.uid.as_deref()?;
    let name = restore.metadata.name.as_deref()?;
    Some(
        json!([{"op": "add", "path": "/metadata/ownerReferences", "value": [{
            "apiVersion": API_VERSION, "kind": "Restore", "name": name, "uid": uid,
        }]}]),
    )
}

/// A restore of only the routes of `source` from `backup` into the namespace `into`, which may
/// be `source` itself [velero-restore]. Velero skips a route of the same name that is there.
#[must_use]
pub fn domains_restore(
    namespace: &str,
    name: &str,
    backup: &str,
    source: &str,
    into: &str,
) -> Restore {
    let mut spec = restore_spec(backup, source, into);
    spec.included_resources = Some(kinds(&ROUTES));
    Restore {
        metadata: meta(namespace, name),
        spec,
        status: None,
    }
}

/// What a backup holds of one namespace, from Velero's list of the backup's objects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VeleroBackupInventory)]
pub struct Inventory {
    /// The Services, whose in-cluster addresses name the namespace.
    pub services: Vec<String>,
    /// The Secrets.
    pub secrets: Vec<String>,
    /// The CronJobs.
    pub cron_jobs: Vec<String>,
    /// The routes, `Kind/name`.
    pub routes: Vec<String>,
}

/// The objects of `namespace` in a backup's list of objects (`BackupResourceList`): a map from
/// `group/version/Kind` (`v1/Kind` for the core group) to `namespace/name` [velero-describe].
///
/// [velero-describe]: https://github.com/vmware-tanzu/velero/blob/v1.17.0/pkg/backup/backed_up_items_map.go
#[must_use]
pub fn inventory(list: &BTreeMap<String, Vec<String>>, namespace: &str) -> Inventory {
    let mut out = Inventory::default();
    for (key, entries) in list {
        let parts: Vec<&str> = key.split('/').collect();
        let (group, kind) = match parts.as_slice() {
            [_, kind] => ("", *kind),
            [group, _, kind] => (*group, *kind),
            _ => continue,
        };
        let names = entries
            .iter()
            .filter_map(|e| e.split_once('/'))
            .filter(|(ns, _)| *ns == namespace)
            .map(|(_, name)| name);
        match (group, kind) {
            ("", "Service") => out.services.extend(names.map(str::to_owned)),
            ("", "Secret") => out.secrets.extend(
                names
                    .filter(|n| !n.starts_with("sh.helm.release.v1."))
                    .map(str::to_owned),
            ),
            ("batch", "CronJob") => out.cron_jobs.extend(names.map(str::to_owned)),
            ("networking.k8s.io", "Ingress") | ("gateway.networking.k8s.io", "HTTPRoute") => {
                out.routes.extend(names.map(|n| format!("{kind}/{n}")));
            }
            _ => {}
        }
    }
    for list in [
        &mut out.services,
        &mut out.secrets,
        &mut out.cron_jobs,
        &mut out.routes,
    ] {
        list.sort();
        list.dedup();
    }
    out
}

/// An object of one of the [`ROUTES`] kinds, with its spec as read.
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    /// A `networking.k8s.io/v1` `Ingress`.
    Ingress(Ingress),
    /// A `gateway.networking.k8s.io/v1` `HTTPRoute`.
    HttpRoute(HttpRoute),
}

impl Serialize for Route {
    /// The object as the cluster takes it: an `HTTPRoute` as read, with every field it has.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Ingress(ingress) => ingress.serialize(serializer),
            Self::HttpRoute(route) => route.serialize(serializer),
        }
    }
}

/// Edge: the cluster port answers a route of either kind as a [`DynamicObject`].
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers a route of either kind as a `DynamicObject`"
)]
impl TryFrom<DynamicObject> for Route {
    type Error = serde_json::Error;

    /// The route `object` is, by its `apiVersion` and `kind`.
    #[expect(
        clippy::disallowed_types,
        reason = "a module reads any kind through the generic list path"
    )]
    fn try_from(object: DynamicObject) -> Result<Self, Self::Error> {
        let types = object.types.clone().unwrap_or_default();
        let parse = |object: DynamicObject| serde_json::to_value(object);
        match (types.api_version.as_str(), types.kind.as_str()) {
            ("networking.k8s.io/v1", "Ingress") => {
                Ingress::deserialize(parse(object)?).map(Self::Ingress)
            }
            ("gateway.networking.k8s.io/v1", "HTTPRoute") => HttpRoute::from_value(parse(object)?)
                .map(Self::HttpRoute)
                .map_err(serde::de::Error::custom),
            (api_version, kind) => Err(serde::de::Error::custom(format!(
                "{api_version} {kind} is not an Ingress or an HTTPRoute"
            ))),
        }
    }
}

/// Edge: a route of either kind reads by its `apiVersion` and `kind`.
impl<'de> Deserialize<'de> for Route {
    #[expect(
        clippy::disallowed_types,
        reason = "a module reads any kind through the generic list path"
    )]
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let object = DynamicObject::deserialize(deserializer)?;
        Self::try_from(object).map_err(serde::de::Error::custom)
    }
}

impl Route {
    /// The route's metadata.
    #[must_use]
    pub const fn metadata(&self) -> &ObjectMeta {
        match self {
            Self::Ingress(ingress) => &ingress.metadata,
            Self::HttpRoute(route) => &route.metadata,
        }
    }

    /// The hostnames of an Ingress (`spec.rules[].host`) or an HTTPRoute (`spec.hostnames`),
    /// sorted, each once.
    #[must_use]
    pub fn hosts(&self) -> Vec<String> {
        let mut out: Vec<String> = match self {
            Self::Ingress(ingress) => ingress
                .spec
                .iter()
                .flat_map(|s| s.rules.iter().flatten())
                .filter_map(|r| r.host.clone())
                .collect(),
            Self::HttpRoute(route) => route.spec.hostnames.clone().unwrap_or_default(),
        };
        out.sort();
        out.dedup();
        out
    }
}

/// The copy of `route`, an object of one of the [`ROUTES`] kinds, that `into` gets when its
/// hostnames move there: the same spec, labels and annotations, without its status and what the
/// server or `kubectl` set.
#[must_use]
pub fn moved_route(route: &Route, into: &str) -> Route {
    let source = route.metadata();
    let annotations = source.annotations.clone().and_then(|mut annotations| {
        annotations.remove("kubectl.kubernetes.io/last-applied-configuration");
        (!annotations.is_empty()).then_some(annotations)
    });
    let metadata = ObjectMeta {
        name: source.name.clone(),
        namespace: Some(into.to_owned()),
        labels: source.labels.clone(),
        annotations,
        ..ObjectMeta::default()
    };
    match route {
        Route::Ingress(ingress) => Route::Ingress(Ingress {
            metadata,
            spec: ingress.spec.clone(),
            status: None,
        }),
        // The spec is copied as read, so a field outside the standard channel moves too.
        Route::HttpRoute(route) => Route::HttpRoute(route.with_metadata(metadata)),
    }
}

/// A `DownloadRequest` for `what` of `backup` [velero-download].
#[must_use]
pub fn download_request(
    namespace: &str,
    name: &str,
    backup: &str,
    what: Download,
) -> DownloadRequest {
    DownloadRequest {
        metadata: meta(namespace, name),
        spec: DownloadRequestSpec {
            target: DownloadTarget {
                kind: what,
                name: backup.to_owned(),
            },
        },
        status: None,
    }
}

/// The signed URL a `DownloadRequest` holds once Velero processed it, and when it expires.
#[must_use]
pub fn download_url(object: &DownloadRequest) -> Option<(String, Option<Timestamp>)> {
    let status = object.status.as_ref()?;
    let url = filled(status.download_url.as_ref())?;
    (status.phase == Some(DownloadPhase::Processed))
        .then(|| (url, status.expiration.as_ref().map(|t| t.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dynamic(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn object<K: kube::Resource<DynamicType = ()> + serde::de::DeserializeOwned>(
        value: Value,
    ) -> K {
        crate::try_parsed(&dynamic(value)).unwrap()
    }

    fn json_of(object: impl Serialize) -> Value {
        serde_json::to_value(object).unwrap()
    }

    fn typed<K: serde::de::DeserializeOwned>(value: Value) -> K {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_schedule_a_backup_and_a_restore_name_their_own_object() {
        let at = |kind: &str, name: &str| {
            ObjectReference::complete("velero.io/v1", kind, Some("velero"), name)
        };
        let meta = |kind: &str, name: &str| {
            let spec = if kind == "Schedule" {
                json!({"schedule": "0 3 * * *", "template": {}})
            } else {
                json!({})
            };
            json!({"apiVersion": API_VERSION, "kind": kind,
                   "metadata": {"name": name, "namespace": "velero"}, "spec": spec})
        };
        assert_eq!(
            schedule(&object(meta("Schedule", "daily")), &[], &[]).object,
            at("Schedule", "daily")
        );
        assert_eq!(
            backup(&object(meta("Backup", "daily-1")), &BTreeMap::new(), &[]).object,
            at("Backup", "daily-1")
        );
        assert_eq!(
            restore(&object(meta("Restore", "daily-1-copy"))).object,
            at("Restore", "daily-1-copy")
        );
    }

    #[test]
    fn a_location_reads_its_bucket_endpoint_keys_and_last_check() {
        let found = location(&object(json!({
            "apiVersion": API_VERSION, "kind": "BackupStorageLocation",
            "metadata": {"name": "default", "namespace": "velero"},
            "spec": {"provider": "aws", "default": true,
                     "objectStorage": {"bucket": "backups", "prefix": "prod"},
                     "config": {"region": "auto", "s3Url": "https://r2.example.com"},
                     "credential": {"name": CREDENTIALS, "key": "cloud"}},
            "status": {"phase": "Unavailable", "lastValidationTime": "2026-10-23T03:00:00Z",
                       "message": "BackupStorageLocation \"default\" is unavailable: AccessDenied"}
        })));
        assert_eq!(found.bucket, "backups");
        assert_eq!(found.prefix.as_deref(), Some("prod"));
        assert_eq!(found.endpoint.as_deref(), Some("https://r2.example.com"));
        assert_eq!(found.credential.as_deref(), Some(CREDENTIALS));
        assert_eq!(found.phase, LocationPhase::Unavailable);
        assert!(found.default);
    }

    fn bsl(name: &str, default: bool, status: &Value) -> Location {
        location(&object(json!({
            "apiVersion": API_VERSION, "kind": "BackupStorageLocation",
            "metadata": {"name": name, "namespace": "velero"},
            "spec": {"provider": "aws", "default": default,
                     "objectStorage": {"bucket": "backups"}},
            "status": status
        })))
    }

    fn at(time: &str) -> Timestamp {
        time.parse().unwrap()
    }

    #[test]
    fn each_schedule_goes_to_the_location_it_names_else_the_default_one() {
        let locations = [
            bsl("healthy", false, &json!({"phase": "Available"})),
            bsl("default", true, &json!({"phase": "Unavailable"})),
        ];
        let sched = |name: &str, template: Value| {
            object::<Schedule>(json!({"apiVersion": API_VERSION, "kind": "Schedule",
                "metadata": {"name": name, "namespace": "velero"},
                "spec": {"schedule": "0 3 * * *", "template": template},
                "status": {"lastBackup": "2026-12-02T03:00:00Z"}}))
        };
        let run = |name: &str, schedule: &str, phase: &str, done: &str| {
            backup(
                &object(json!({"apiVersion": API_VERSION, "kind": "Backup",
                    "metadata": {"name": name, "namespace": "velero",
                                 "labels": {SCHEDULE_LABEL: schedule}},
                    "spec": {},
                    "status": {"phase": phase, "completionTimestamp": done}})),
                &BTreeMap::new(),
                &locations,
            )
        };
        let backups = [
            run("named-2", "named", "Completed", "2026-12-02T03:05:00Z"),
            run(
                "implicit-1",
                "implicit",
                "Completed",
                "2026-12-01T03:05:00Z",
            ),
            run(
                "implicit-2",
                "implicit",
                "FailedValidation",
                "2026-12-02T03:00:01Z",
            ),
        ];
        assert_eq!(backups[2].failure, Some(Failure::LocationUnavailable));
        let named = schedule(
            &sched("named", json!({"storageLocation": "healthy"})),
            &locations,
            &backups,
        );
        assert_eq!(named.location.as_deref(), Some("healthy"));
        assert_eq!(named.last_success, Some(at("2026-12-02T03:05:00Z")));
        let implicit = schedule(&sched("implicit", json!({})), &locations, &backups);
        assert_eq!(implicit.location.as_deref(), Some("default"));
        assert_eq!(implicit.last_backup, Some(at("2026-12-02T03:00:00Z")));
        assert_eq!(implicit.last_success, Some(at("2026-12-01T03:05:00Z")));
        let nowhere = schedule(&sched("implicit", json!({})), &locations[..1], &[]);
        assert_eq!(nowhere.location, None);
        assert_eq!(nowhere.last_success, None);
    }

    #[test]
    fn a_location_status_is_stale_once_velero_stops_checking_it() {
        let now = at("2026-12-02T03:00:00Z");
        let minute = Some(SignedDuration::from_mins(1));
        let check_at = |last: &str, every| check(Some(at(last)), every, now);
        assert_eq!(
            check_at("2026-12-02T02:58:00Z", minute),
            LocationCheck::Current
        );
        assert_eq!(
            check_at("2026-12-02T02:54:00Z", minute),
            LocationCheck::Stale
        );
        let hourly = Some(SignedDuration::from_hours(1));
        assert_eq!(
            check_at("2026-12-02T01:00:00Z", hourly),
            LocationCheck::Current
        );
        assert_eq!(
            check_at("2026-12-01T23:00:00Z", hourly),
            LocationCheck::Stale
        );
        assert_eq!(check(None, minute, now), LocationCheck::Unknown);
        assert_eq!(checks_every(None), minute);
        assert_eq!(checks_every(Some("1h0m0s")), hourly);
        assert_eq!(checks_every(Some("0s")), None);

        let mut locations = [bsl(
            "default",
            true,
            &json!({"phase": "Available", "lastValidationTime": "2026-12-01T03:00:00Z"}),
        )];
        locate(&mut locations, &[], false, now);
        assert_eq!(locations[0].check, LocationCheck::Stale);
        assert_eq!(locations[0].state, CoverageState::Unknown);
        locate(&mut locations, &[], false, at("2026-12-01T03:01:00Z"));
        assert_eq!(locations[0].check, LocationCheck::Current);
        assert_eq!(locations[0].state, CoverageState::Waiting);
    }

    #[test]
    fn a_failed_check_sends_only_its_kind_never_the_endpoint_or_bucket() {
        let failed = |message: &str| {
            bsl(
                "default",
                true,
                &json!({"phase": "Unavailable", "message": message}),
            )
        };
        let denied = failed(
            "BackupStorageLocation \"default\" is unavailable: rpc error: code = Unknown desc = \
             AccessDenied: Access Denied\n\tstatus code: 403, request id: 17A, host id: \
             https://s3.secret.example.com/private-bucket?X-Amz-Credential=AKIAEXAMPLE",
        );
        assert_eq!(denied.problem, Some(LocationProblem::AccessDenied));
        let sent = json_of(&denied).to_string();
        for hidden in ["s3.secret.example.com", "private-bucket", "AKIAEXAMPLE"] {
            assert!(!sent.contains(hidden), "{sent}");
        }
        let kind = |message: &str| failed(message).problem;
        assert_eq!(
            kind("NoSuchBucket: The specified bucket does not exist"),
            Some(LocationProblem::NotFound)
        );
        assert_eq!(
            kind("dial tcp: lookup minio.example.com: no such host"),
            Some(LocationProblem::Unreachable)
        );
        assert_eq!(kind("something new"), Some(LocationProblem::Other));
        assert_eq!(
            bsl(
                "ok",
                true,
                &json!({"phase": "Available", "message": "AccessDenied"})
            )
            .problem,
            None
        );
    }

    #[test]
    fn a_new_location_speaks_s3_path_style_and_names_zeaburs_secrets() {
        let request = LocationRequest {
            bucket: "backups".into(),
            prefix: "/cluster/".into(),
            region: String::new(),
            endpoint: "https://minio.example.com/".into(),
            ca: None,
        };
        let written = json_of(location_object("velero", None, &request, true));
        assert_eq!(
            written["spec"],
            json!({"provider": "aws", "default": true,
                   "objectStorage": {"bucket": "backups", "prefix": "cluster"},
                   "config": {"region": "us-east-1", "s3Url": "https://minio.example.com",
                              "s3ForcePathStyle": "true",
                              "customerKeyEncryptionSecret": "velero-backup-key/key"},
                   "credential": {"name": CREDENTIALS, "key": "cloud"}})
        );
    }

    #[test]
    fn a_location_sends_the_phase_velero_writes_and_none_before_velero_checks_it() {
        for phase in [json!("Available"), json!("Unavailable"), Value::Null] {
            let read: BackupStorageLocation = typed(json!({
                "apiVersion": API_VERSION, "kind": "BackupStorageLocation",
                "metadata": {"name": "default", "namespace": "velero"},
                "spec": {"provider": "aws", "objectStorage": {"bucket": "b"}},
                "status": {"phase": phase}
            }));
            let sent = serde_json::to_value(location(&read)).unwrap();
            assert_eq!(sent.get("phase").unwrap_or(&Value::Null), &phase);
        }
    }

    #[test]
    fn editing_a_location_keeps_what_it_does_not_set_and_its_keys_when_none_are_given() {
        let current: BackupStorageLocation = typed(json!({
            "apiVersion": API_VERSION, "kind": "BackupStorageLocation",
            "metadata": {"name": "default", "namespace": "velero", "resourceVersion": "4"},
            "spec": {"provider": "aws", "default": true, "accessMode": "ReadWrite",
                     "objectStorage": {"bucket": "old", "prefix": "x"},
                     "config": {"region": "us-east-1", "s3Url": "http://minio:9000",
                                "s3ForcePathStyle": "true", "checksumAlgorithm": ""}}
        }));
        let request = LocationRequest {
            bucket: "new".into(),
            prefix: String::new(),
            region: "eu-west-1".into(),
            endpoint: String::new(),
            ca: None,
        };
        let written = json_of(location_object("velero", Some(&current), &request, false));
        assert_eq!(written["spec"]["accessMode"], "ReadWrite");
        assert_eq!(written["spec"]["objectStorage"], json!({"bucket": "new"}));
        assert_eq!(
            written["spec"]["config"],
            json!({"region": "eu-west-1", "checksumAlgorithm": ""})
        );
        assert!(written["spec"].get("credential").is_none());
    }

    #[test]
    fn a_location_trusts_zeaburs_ca_instead_of_an_inline_one_and_keeps_another_ref() {
        let with = |storage: Value| {
            json!({
                "apiVersion": API_VERSION, "kind": "BackupStorageLocation",
                "metadata": {"name": "default", "namespace": "velero"},
                "spec": {"provider": "aws", "objectStorage": storage}
            })
        };
        let request = |ca| LocationRequest {
            bucket: "b".into(),
            prefix: String::new(),
            region: String::new(),
            endpoint: "https://minio.lan".into(),
            ca,
        };
        let storage = |current: &Value, ca| {
            json_of(location_object(
                "velero",
                Some(&typed(current.clone())),
                &request(ca),
                false,
            ))["spec"]["objectStorage"]
                .clone()
        };
        let inline = with(json!({"bucket": "b", "caCert": "LS0t"}));
        assert_eq!(
            storage(&inline, Some(true)),
            json!({"bucket": "b", "caCertRef": {"name": CA, "key": CA_KEY}})
        );
        let ours = with(json!({"bucket": "b", "caCertRef": {"name": CA, "key": CA_KEY}}));
        assert_eq!(storage(&ours, Some(false)), json!({"bucket": "b"}));
        assert_eq!(storage(&ours, None), ours["spec"]["objectStorage"]);
        let catalogs =
            with(json!({"bucket": "b", "caCertRef": {"name": "velero-ca", "key": "ca.crt"}}));
        assert_eq!(
            storage(&catalogs, Some(false)),
            catalogs["spec"]["objectStorage"]
        );
        assert_eq!(location(&object(ours)).ca_cert_ref.as_deref(), Some(CA));
    }

    #[test]
    fn a_schedule_backs_up_every_namespace_or_the_chosen_ones_with_their_volumes() {
        let all = json_of(schedule_object(
            "velero",
            None,
            &ScheduleRequest {
                cron: "0  3 * * *".into(),
                keep_days: 7,
                namespaces: vec![],
            },
            Some(true),
        ));
        assert_eq!(all["spec"]["schedule"], "0 3 * * *");
        assert_eq!(
            all["spec"]["template"],
            json!({"includedNamespaces": ["*"], "ttl": "168h0m0s",
                   "defaultVolumesToFsBackup": true})
        );
        let view = schedule(&object(all), &[], &[]);
        assert_eq!(view.namespaces, Vec::<String>::new());
        assert_eq!(view.keep_days, Some(7));
        assert!(view.fs_backup && view.zeabur);

        let current: Schedule = typed(json!({"apiVersion": API_VERSION, "kind": "Schedule",
            "metadata": {"name": "zeabur", "namespace": "velero"},
            "spec": {"schedule": "0 3 * * *", "paused": true,
                     "template": {"includedNamespaces": ["*"], "storageLocation": "default",
                                  "hooks": {}}}}));
        let some = json_of(schedule_object(
            "velero",
            Some(&current),
            &ScheduleRequest {
                cron: "0 1 * * *".into(),
                keep_days: 30,
                namespaces: vec!["shop".into(), "blog".into()],
            },
            None,
        ));
        assert_eq!(some["spec"]["paused"], true);
        assert_eq!(some["spec"]["template"]["storageLocation"], "default");
        assert_eq!(
            some["spec"]["template"]["includedNamespaces"],
            json!(["shop", "blog"])
        );
        assert_eq!(some["spec"]["template"]["ttl"], "720h0m0s");
    }

    #[test]
    fn a_schedule_asks_for_file_backup_only_where_the_node_agent_runs() {
        let request = ScheduleRequest {
            cron: "0 3 * * *".into(),
            keep_days: 7,
            namespaces: vec![],
        };
        let files = |object: &Value| object["spec"]["template"]["defaultVolumesToFsBackup"].clone();
        assert_eq!(
            files(&json_of(schedule_object(
                "velero",
                None,
                &request,
                Some(false)
            ))),
            json!(false)
        );
        assert_eq!(
            files(&json_of(schedule_object("velero", None, &request, None))),
            json!(false)
        );
        let current = schedule_object("velero", None, &request, Some(true));
        assert_eq!(
            files(&json_of(schedule_object(
                "velero",
                Some(&current),
                &request,
                Some(false)
            ))),
            json!(false)
        );
        assert_eq!(
            files(&json_of(schedule_object(
                "velero",
                Some(&current),
                &request,
                None
            ))),
            json!(true)
        );
        let now = json_of(backup_now(&current, "zeabur-20261026000000", Some(false)));
        assert_eq!(now["spec"]["defaultVolumesToFsBackup"], json!(false));
    }

    #[test]
    fn requests_that_velero_would_refuse_are_named() {
        let location = |bucket: &str, endpoint: &str| LocationRequest {
            bucket: bucket.into(),
            prefix: String::new(),
            region: String::new(),
            endpoint: endpoint.into(),
            ca: None,
        };
        assert!(location_problem(&location("Backups", "")).is_some());
        assert!(location_problem(&location("backups", "minio:9000")).is_some());
        assert!(location_problem(&location("backups", "http://minio:9000")).is_none());
        let schedule = |cron: &str, keep_days: u32, namespaces: &[&str]| ScheduleRequest {
            cron: cron.into(),
            keep_days,
            namespaces: namespaces.iter().map(|n| (*n).to_owned()).collect(),
        };
        assert!(schedule_problem(&schedule("@daily", 7, &[])).is_some());
        assert!(schedule_problem(&schedule("0 3 * * *", 0, &[])).is_some());
        assert!(schedule_problem(&schedule("0 3 * * *", 7, &["Shop"])).is_some());
        assert!(schedule_problem(&schedule("0 */6 * * 1-5", 365, &["shop"])).is_none());
    }

    #[test]
    fn a_backup_now_copies_the_schedules_template_and_carries_its_label() {
        let raw = json!({"apiVersion": API_VERSION, "kind": "Schedule",
            "metadata": {"name": "zeabur", "namespace": "velero", "labels": {"team": "ops"}},
            "spec": {"schedule": "0 3 * * *",
                     "template": {"includedNamespaces": ["*"], "ttl": "168h0m0s",
                                  "defaultVolumesToFsBackup": true}}});
        let name = backup_name("zeabur", "20261023101500");
        let made = json_of(backup_now(&typed(raw.clone()), &name, None));
        assert_eq!(made["metadata"]["name"], "zeabur-20261023101500");
        assert_eq!(
            made["metadata"]["labels"],
            json!({"team": "ops", SCHEDULE_LABEL: "zeabur"})
        );
        assert_eq!(made["spec"], raw["spec"]["template"]);
    }

    #[test]
    fn failures_are_told_apart_and_sizes_come_from_the_volume_backups() {
        let run = |phase: &str, status: Value| {
            let mut status = status;
            status["phase"] = json!(phase);
            object(json!({"apiVersion": API_VERSION, "kind": "Backup",
                "metadata": {"name": "zeabur-1", "namespace": "velero",
                             "labels": {SCHEDULE_LABEL: "zeabur"}},
                "spec": {"includedNamespaces": ["*"]}, "status": status}))
        };
        let pvbs = [
            object(json!({"apiVersion": API_VERSION, "kind": "PodVolumeBackup",
                "metadata": {"name": "a", "namespace": "velero", "labels": {BACKUP_LABEL: "zeabur-1"}},
                "spec": {"backupStorageLocation": "default", "node": "node-1", "volume": "data",
                         "pod": {"name": "api-0", "namespace": "shop"}, "repoIdentifier": ""},
                "status": {"progress": {"bytesDone": 1000, "totalBytes": 1000}}})),
            object(json!({"apiVersion": API_VERSION, "kind": "PodVolumeBackup",
                "metadata": {"name": "b", "namespace": "velero", "labels": {BACKUP_LABEL: "zeabur-1"}},
                "spec": {"backupStorageLocation": "default", "node": "node-1", "volume": "data",
                         "pod": {"name": "api-0", "namespace": "shop"}, "repoIdentifier": ""},
                "status": {"progress": {"bytesDone": 24}}})),
        ];
        let bytes = volume_bytes(&pvbs);
        let bsl = |phase: &str| {
            location(&object(
                json!({"apiVersion": API_VERSION, "kind": "BackupStorageLocation",
                "metadata": {"name": "default", "namespace": "velero"},
                "spec": {"default": true, "provider": "aws",
                         "objectStorage": {"bucket": "backups"}},
                "status": {"phase": phase}}),
            ))
        };
        let done = backup(
            &run(
                "Completed",
                json!({"progress": {"itemsBackedUp": 120, "totalItems": 120}}),
            ),
            &bytes,
            &[],
        );
        assert_eq!(
            (done.outcome, done.failure, done.bytes, done.items),
            (Outcome::Succeeded, None, Some(1024), Some(120))
        );
        assert_eq!(done.schedule.as_deref(), Some("zeabur"));
        assert_eq!(done.namespaces, Vec::<String>::new());
        let said = "found a backup with status \"InProgress\" during the server starting";
        let failed = run("Failed", json!({"failureReason": said}));
        let unreachable = backup(&failed, &bytes, &[bsl("Unavailable")]);
        assert_eq!(unreachable.failure, Some(Failure::LocationUnavailable));
        let other = backup(&failed, &bytes, &[bsl("Available")]);
        assert_eq!(
            (other.failure, other.reason.as_deref()),
            (Some(Failure::Other), Some(said))
        );
        let refused = backup(
            &run(
                "FailedValidation",
                json!({"validationErrors": ["the default backup storage location wasn't found"]}),
            ),
            &bytes,
            &[],
        );
        assert_eq!(refused.failure, Some(Failure::Invalid));
        let partly = backup(&run("PartiallyFailed", json!({"errors": 2})), &bytes, &[]);
        assert_eq!(
            (partly.outcome, partly.failure, partly.errors),
            (Outcome::PartiallyFailed, Some(Failure::ItemsFailed), 2)
        );
    }

    #[test]
    fn a_restore_copies_into_a_new_namespace_without_routes_or_keeps_the_name_of_a_missing_one() {
        let copy = json_of(restore_object(
            "velero",
            "zeabur-1-2",
            "zeabur-1",
            "shop",
            Some("shop-2"),
        ));
        let mut read = copy.clone();
        read["status"] = json!({"phase": "PartiallyFailed", "warnings": 3, "errors": 1});
        let view = restore(&object(read));
        assert_eq!(view.backup, "zeabur-1");
        assert_eq!(view.namespaces, ["shop"]);
        assert_eq!(view.into.as_deref(), Some("shop-2"));
        assert_eq!(view.outcome, Outcome::PartiallyFailed);
        assert_eq!((view.errors, view.warnings), (1, 3));
        assert_eq!(copy["spec"]["excludedResources"], json!(HELD_BACK));
        assert_eq!(
            copy["spec"]["resourceModifier"],
            json!({"kind": "ConfigMap", "name": "zeabur-1-2"})
        );

        let same = json_of(restore_object(
            "velero",
            "zeabur-1-2",
            "zeabur-1",
            "shop",
            None,
        ));
        assert_eq!(
            same["spec"],
            json!({"backupName": "zeabur-1", "includedNamespaces": ["shop"],
                   "excludedResources": HELD_BACK})
        );
        assert_eq!(restore(&object(same)).into, None);

        assert!(restore_problem(&[], "shop").is_none());
        assert!(restore_problem(&["shop".to_owned()], "shop").is_none());
        assert!(restore_problem(&["shop".to_owned()], "").is_some());
        assert!(restore_problem(&["shop".to_owned()], "blog").is_some());
        assert!(new_namespace_problem("shop", "shop-2").is_none());
        for bad in ["shop", "Shop-2", "-x", ""] {
            assert!(new_namespace_problem("shop", bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn a_copy_pauses_the_cron_jobs_of_the_original_namespace_by_the_documented_rule_format() {
        let modifier = json_of(paused_cron_jobs("velero", "zeabur-1-2", "shop"));
        assert_eq!(modifier["metadata"]["name"], "zeabur-1-2");
        let rules: Value =
            serde_saphyr::from_str(modifier["data"]["cronjobs.yaml"].as_str().unwrap()).unwrap();
        assert_eq!(
            rules,
            json!({"version": "v1", "resourceModifierRules": [{
                "conditions": {"groupResource": "cronjobs.batch", "namespaces": ["shop"]},
                "patches": [{"operation": "add", "path": "/spec/suspend", "value": "true"}]
            }]})
        );
        let restore = object(json!({
            "apiVersion": API_VERSION, "kind": "Restore",
            "metadata": {"name": "zeabur-1-2", "namespace": "velero", "uid": "u-1"},
            "spec": {}
        }));
        assert_eq!(
            owned_by(&restore).unwrap()[0]["value"][0],
            json!({"apiVersion": API_VERSION, "kind": "Restore", "name": "zeabur-1-2", "uid": "u-1"})
        );
    }

    #[test]
    fn domains_come_back_as_a_restore_of_only_the_routes() {
        let back = json_of(domains_restore(
            "velero",
            "zeabur-1-3",
            "zeabur-1",
            "shop",
            "shop-2",
        ));
        assert_eq!(
            back["spec"],
            json!({"backupName": "zeabur-1", "includedNamespaces": ["shop"],
                   "namespaceMapping": {"shop": "shop-2"}, "includedResources": ROUTES})
        );
        let view = restore(&object(back));
        assert_eq!(view.resources, ROUTES);
        let home = json_of(domains_restore(
            "velero",
            "zeabur-1-3",
            "zeabur-1",
            "shop",
            "shop",
        ));
        assert_eq!(home["spec"].get("namespaceMapping"), None);
    }

    #[test]
    fn the_inventory_reads_one_namespace_of_the_backup_list() {
        let list: BTreeMap<String, Vec<String>> = serde_json::from_value(json!({
            "v1/Service": ["shop/api", "shop/postgres", "blog/web"],
            "v1/Secret": ["shop/db-app", "shop/sh.helm.release.v1.x.v1"],
            "batch/v1/CronJob": ["shop/nightly"],
            "networking.k8s.io/v1/Ingress": ["shop/web"],
            "gateway.networking.k8s.io/v1/HTTPRoute": ["blog/web"],
            "v1/Namespace": ["shop"],
            "apps/v1/Deployment": ["shop/api"]
        }))
        .unwrap();
        assert_eq!(
            inventory(&list, "shop"),
            Inventory {
                services: vec!["api".to_owned(), "postgres".to_owned()],
                secrets: vec!["db-app".to_owned()],
                cron_jobs: vec!["nightly".to_owned()],
                routes: vec!["Ingress/web".to_owned()],
            }
        );
    }

    #[test]
    fn a_moved_route_keeps_its_spec_and_hosts_and_drops_what_the_server_set() {
        let ingress = json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
            "metadata": {"name": "web", "namespace": "shop", "uid": "u", "resourceVersion": "9",
                         "labels": {"app": "web"},
                         "annotations": {"cert-manager.io/cluster-issuer": "le",
                                         "kubectl.kubernetes.io/last-applied-configuration": "{}"},
                         "managedFields": []},
            "spec": {"rules": [{"host": "shop.example.com"}, {"host": "www.example.com"}]},
            "status": {"loadBalancer": {}}
        });
        let ingress: Route = typed(ingress);
        let moved = json_of(moved_route(&ingress, "shop-2"));
        assert_eq!(
            moved,
            json!({
                "apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                "metadata": {"name": "web", "namespace": "shop-2", "labels": {"app": "web"},
                             "annotations": {"cert-manager.io/cluster-issuer": "le"}},
                "spec": {"rules": [{"host": "shop.example.com"}, {"host": "www.example.com"}]}
            })
        );
        assert_eq!(ingress.hosts(), ["shop.example.com", "www.example.com"]);
        let route: Route = typed(json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"hostnames": ["b.example.com", "a.example.com", "b.example.com"]}
        }));
        assert_eq!(route.hosts(), ["a.example.com", "b.example.com"]);
        let other = serde_json::from_value::<Route>(json!({
            "apiVersion": "v1", "kind": "Service", "metadata": {"name": "web"}
        }));
        assert!(other.is_err());
    }

    #[test]
    fn a_moved_http_route_keeps_its_spec_and_names_its_kind() {
        let route: Route = typed(json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
            "metadata": {"name": "web", "namespace": "shop", "uid": "u"},
            "spec": {"hostnames": ["shop.example.com"],
                     "rules": [{"backendRefs": [{"name": "web", "port": 80}]}]},
            "status": {"parents": []}
        }));
        let moved = json_of(moved_route(&route, "shop-2"));
        assert_eq!(moved["spec"], json_of(&route)["spec"]);
        assert_eq!(moved["kind"], "HTTPRoute");
        assert_eq!(moved["apiVersion"], "gateway.networking.k8s.io/v1");
        assert_eq!(
            moved["metadata"],
            json!({"name": "web", "namespace": "shop-2"})
        );
        assert_eq!(moved.get("status"), None);
    }

    #[test]
    fn ttls_in_whole_days_read_as_days() {
        assert_eq!(keep_days("168h0m0s"), Some(7));
        assert_eq!(keep_days("720h"), Some(30));
        assert_eq!(keep_days("36h0m0s"), None);
        assert_eq!(ttl(7), "168h0m0s");
    }

    /// The object `kind` named `pending`, with `spec` and no status, and the one named `odd`,
    /// with `status`.
    fn without_and_with_status(kind: &str, spec: &Value, status: &Value) -> [DynamicObject; 2] {
        let one = |name: &str| {
            json!({"apiVersion": API_VERSION, "kind": kind,
                "metadata": {"name": name, "namespace": "velero",
                             "labels": {BACKUP_LABEL: "zeabur-1"}},
                "spec": spec})
        };
        let mut odd = one("odd");
        odd["status"] = status.clone();
        [dynamic(one("pending")), dynamic(odd)]
    }

    fn unread<K: kube::Resource + serde::de::DeserializeOwned>(object: &DynamicObject) -> bool {
        crate::try_parsed::<K>(object).is_err()
    }

    fn written(name: &str, location: &str, phase: &str, started: &str) -> BackupView {
        let object = dynamic(json!({"apiVersion": API_VERSION, "kind": "Backup",
            "metadata": {"name": name, "namespace": "velero"},
            "spec": {"storageLocation": location},
            "status": {"phase": phase, "startTimestamp": started}}));
        let locations = [location_named(location)];
        backup(
            &crate::try_parsed(&object).unwrap(),
            &BTreeMap::new(),
            &locations,
        )
    }

    fn location_named(name: &str) -> Location {
        location(
            &crate::try_parsed(&dynamic(json!({"apiVersion": API_VERSION,
            "kind": "BackupStorageLocation",
            "metadata": {"name": name, "namespace": "velero"},
            "spec": {"provider": "aws", "objectStorage": {"bucket": "backups"}},
            "status": {"phase": "Available"}})))
            .unwrap(),
        )
    }

    #[test]
    fn a_reachable_location_follows_its_newest_finished_backup() {
        let backups = [
            written("old", "main", "Completed", "2026-12-01T00:00:00Z"),
            written("new", "main", "Failed", "2026-12-02T00:00:00Z"),
            written("elsewhere", "other", "Completed", "2026-12-03T00:00:00Z"),
        ];
        let state =
            |name: &str, unread| location_state(LocationPhase::Available, name, &backups, unread);
        assert_eq!(state("main", false), CoverageState::Failing);
        assert_eq!(state("other", false), CoverageState::Ok);
        assert_eq!(state("empty", false), CoverageState::Waiting);
        assert_eq!(state("other", true), CoverageState::Unknown);
        let unreachable = location_state(LocationPhase::Unavailable, "other", &backups, false);
        assert_eq!(unreachable, CoverageState::Failing);
        let unchecked = location_state(LocationPhase::Unknown, "other", &backups, false);
        assert_eq!(unchecked, CoverageState::Unknown);
    }

    #[test]
    fn a_backup_without_status_runs_and_one_whose_status_does_not_read_is_a_gap() {
        let [pending, odd] = without_and_with_status(
            "Backup",
            &json!({"includedNamespaces": ["*"]}),
            &json!({"phase": "Done"}),
        );
        let view = backup(&crate::try_parsed(&pending).unwrap(), &BTreeMap::new(), &[]);
        assert_eq!(view.outcome, Outcome::Running);
        assert_eq!(view.phase, None);
        assert!(unread::<Backup>(&odd));
    }

    #[test]
    fn a_schedule_without_status_has_no_backup_yet_and_one_whose_status_does_not_read_is_a_gap() {
        let [pending, odd] = without_and_with_status(
            "Schedule",
            &json!({"schedule": "0 3 * * *", "template": {}}),
            &json!({"lastBackup": "last night"}),
        );
        let view = schedule(&crate::try_parsed(&pending).unwrap(), &[], &[]);
        assert_eq!(view.last_backup, None);
        assert_eq!(view.error, None);
        assert!(unread::<Schedule>(&odd));
    }

    #[test]
    fn a_location_without_status_is_not_checked_yet_and_one_whose_status_does_not_read_is_a_gap() {
        let [pending, odd] = without_and_with_status(
            "BackupStorageLocation",
            &json!({"provider": "aws", "objectStorage": {"bucket": "backups"}}),
            &json!({"phase": "Reachable"}),
        );
        let view = location(&crate::try_parsed(&pending).unwrap());
        assert_eq!(view.phase, LocationPhase::Unknown);
        assert!(unread::<BackupStorageLocation>(&odd));
    }

    #[test]
    fn a_volume_backup_without_status_copied_nothing_yet_and_one_whose_status_does_not_read_is_a_gap()
     {
        let [pending, odd] = without_and_with_status(
            "PodVolumeBackup",
            &json!({"backupStorageLocation": "default", "node": "node-1", "volume": "data",
                    "pod": {"name": "api-0", "namespace": "shop"}, "repoIdentifier": ""}),
            &json!({"progress": {"bytesDone": "1 KiB"}}),
        );
        let bytes = volume_bytes(&[crate::try_parsed(&pending).unwrap()]);
        assert_eq!(bytes.get("zeabur-1"), Some(&0));
        assert!(unread::<PodVolumeBackup>(&odd));
    }

    #[test]
    fn a_restore_without_status_runs_and_one_whose_status_does_not_read_is_a_gap() {
        let [pending, odd] = without_and_with_status(
            "Restore",
            &json!({"backupName": "zeabur-1"}),
            &json!({"phase": "Done"}),
        );
        let view = restore(&crate::try_parsed(&pending).unwrap());
        assert_eq!(view.outcome, Outcome::Running);
        assert_eq!(view.phase, None);
        assert!(unread::<Restore>(&odd));
    }

    #[test]
    fn a_download_without_status_has_no_url_yet_and_one_whose_status_does_not_read_is_a_gap() {
        let [pending, odd] = without_and_with_status(
            "DownloadRequest",
            &json!({"target": {"kind": "BackupContents", "name": "zeabur-1"}}),
            &json!({"phase": "Processed", "downloadURL": "https://s3.example.com/x",
                    "expiration": "in an hour"}),
        );
        assert_eq!(download_url(&crate::try_parsed(&pending).unwrap()), None);
        assert!(unread::<DownloadRequest>(&odd));
    }
}
