//! What a form asks for, as a change: `zeabur-api` reads what the form needs from the cluster and
//! turns it into the changes the planner makes writes of, before it plans. The planner refuses
//! these changes. The notes are what the changes do not say themselves; the plan returns them.

use k8s_openapi::api::core::v1::ResourceRequirements;
use serde::{Deserialize, Serialize};
use zeabur_model::WorkloadRef;

use crate::change::NameValue;
use crate::checks::ResourceRef;

/// A note of a plan. An open set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlanNote {
    /// The address other services reach a new Service at.
    #[serde(rename_all = "camelCase")]
    PrivateAddress {
        /// `<service>.<namespace>.svc:<port>`.
        address: String,
    },
    /// The other ports the containers declare, which the new Service also has.
    #[serde(rename_all = "camelCase")]
    OtherPorts {
        /// Each port, as `8080` or `53/UDP`.
        ports: Vec<String>,
    },
}

/// A [`Change::PrivateAddress`](crate::Change::PrivateAddress).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PrivateAddressForm {
    /// The workload: a Deployment, a StatefulSet or a DaemonSet.
    pub workload: WorkloadRef,
    /// The port the app answers on, 1 to 65535.
    pub port: i32,
}

/// A [`Change::BuildOptionsForm`](crate::Change::BuildOptionsForm): what the options form of a
/// `Build` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct BuildOptionsForm {
    /// The `Build`'s name.
    pub build: String,
    /// The build context inside the repository or folder; empty for its root.
    pub directory: String,
    /// The Dockerfile, relative to the context; empty for `Dockerfile`.
    pub dockerfile: String,
    /// The variables to remove.
    #[serde(default)]
    pub removed: Vec<String>,
    /// The variables to set, each with its value.
    #[serde(default)]
    pub set: Vec<NameValue>,
}

/// A [`Change::BackUpVolume`](crate::Change::BackUpVolume): a schedule of backups of one claim,
/// to an S3 bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct VolumeBackupForm {
    /// The claim.
    pub claim: String,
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
    pub time: BackupTime,
    /// One backup a day, for this many days.
    #[cfg_attr(feature = "openapi", schema(minimum = 1, maximum = 365))]
    pub keep_days: u32,
    /// The newest backups to keep, whatever their age.
    #[cfg_attr(feature = "openapi", schema(maximum = 100))]
    pub keep_last: u32,
    /// One backup a week, for this many weeks.
    #[cfg_attr(feature = "openapi", schema(maximum = 520))]
    pub keep_weekly: u32,
    /// Who the backup and prune pods run as.
    #[serde(rename = "as")]
    pub run_as: BackupUser,
}

/// The keys of the bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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

/// When a backup runs, in UTC: daily, or weekly on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BackupTime {
    /// Weekly on `day`; daily when false.
    pub weekly: bool,
    /// The day of a weekly backup, Sunday 0.
    #[cfg_attr(feature = "openapi", schema(maximum = 6))]
    pub day: u32,
    /// Minutes past midnight.
    #[cfg_attr(feature = "openapi", schema(maximum = 1439))]
    pub minute: u32,
}

/// Who K8up's backup and prune pods run as: the service's own user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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

/// A [`Change::RestoreVolume`](crate::Change::RestoreVolume): a restore of one snapshot of a
/// claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct VolumeRestoreForm {
    /// The claim.
    pub claim: String,
    /// restic's ID of the snapshot: one of the claim's.
    pub snapshot: String,
    /// Where the files go.
    pub into: RestoreTarget,
}

/// Where a restore writes the files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RestoreTarget {
    /// A new claim like the claim, of this name. The claim stays as it is.
    NewClaim {
        /// The new claim's name.
        name: String,
    },
    /// The claim itself. `workload` mounts it: it stops while the restore runs, and the files
    /// the snapshot does not have are deleted.
    Claim {
        /// The workload that mounts the claim.
        workload: WorkloadRef,
    },
}

/// A [`Change::DatabaseBackups`](crate::Change::DatabaseBackups): backups of a database to an S3
/// bucket, on a schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DatabaseBackupsForm {
    /// The database's resource.
    pub resource: ResourceRef,
    /// The database's name.
    pub name: String,
    /// The bucket's endpoint: an `http` or `https` URL.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The folder in the bucket; the database's name when empty. MySQL ignores it: MOCO writes to
    /// `moco/<namespace>/<name>`.
    #[serde(default)]
    pub path: String,
    /// The bucket's region; `us-east-1` when empty, or the region the keys Secret holds.
    #[serde(default)]
    pub region: String,
    /// The bucket's keys; absent keeps the keys of the database's keys Secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<BackupKeys>,
    /// When the backups run.
    pub time: BackupTime,
    /// How many days of backups to keep.
    #[cfg_attr(feature = "openapi", schema(minimum = 1, maximum = 365))]
    pub keep_days: u32,
}

/// A [`Change::ReshapeDatabase`](crate::Change::ReshapeDatabase): the members of a database, the
/// size of each, and its storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReshapeDatabaseForm {
    /// The database's resource.
    pub resource: ResourceRef,
    /// The database's name.
    pub name: String,
    /// How many members it runs.
    #[cfg_attr(feature = "openapi", schema(minimum = 1))]
    pub members: i64,
    /// What each member asks for and may use; absent leaves it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Object>))]
    pub resources: Option<MemberResources>,
    /// Each member's storage, a quantity such as `10Gi`; it only grows. Dragonfly keeps its own.
    pub storage: String,
}

/// A container's `resources`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MemberResources(pub ResourceRequirements);

// Quantities compare as their text, which is an equivalence.
impl Eq for MemberResources {}
