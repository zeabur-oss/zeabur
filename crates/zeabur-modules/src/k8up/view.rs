//! The fields Zeabur reads of K8up's `Schedule`, `Backup`, `Restore` and `Snapshot`.
//!
//! Each field's doc comment gives its path in the upstream CRD [k8up-crds]. Every field is
//! optional, a value of another shape than expected is [`Field::Unread`], and unknown fields are
//! allowed, so a newer operator's object still reads. What Zeabur copies into a new `Backup` or
//! `Restore` is not here: it is copied from the object's JSON.
//!
//! [k8up-crds]: https://github.com/k8up-io/k8up/tree/v2.16.1/config/crd/apiextensions.k8s.io/v1

use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;
use serde::Deserialize;
use zeabur_model::Field;

/// The K8up release the views are of.
pub(super) const OPERATOR: &str = "K8up v2.16.1";

/// A `Schedule` of `k8up.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Schedule {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<ScheduleSpec>,
}

/// `Schedule.spec`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct ScheduleSpec {
    /// `spec.backend`.
    #[serde(default)]
    pub backend: Field<Backend>,
    /// `spec.backup`.
    #[serde(default)]
    pub backup: Field<ScheduleBackup>,
    /// `spec.prune`.
    #[serde(default)]
    pub prune: Field<Prune>,
}

/// `spec.backend`, and `spec.backup.backend`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Backend {
    /// `.s3`.
    #[serde(default)]
    pub s3: Field<S3>,
}

/// `.s3` of a backend.
#[derive(Debug, Default, Deserialize)]
pub(super) struct S3 {
    /// `.s3.endpoint`.
    #[serde(default)]
    pub endpoint: Field<String>,
    /// `.s3.bucket`.
    #[serde(default)]
    pub bucket: Field<String>,
}

/// `spec.backup` of a `Schedule`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScheduleBackup {
    /// `spec.backup.schedule`.
    #[serde(default)]
    pub schedule: Field<String>,
    /// `spec.backup.backend`.
    #[serde(default)]
    pub backend: Field<Backend>,
    /// `spec.backup.labelSelectors`.
    #[serde(default)]
    pub label_selectors: Field<Vec<LabelSelector>>,
}

/// `spec.prune`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Prune {
    /// `spec.prune.retention`.
    #[serde(default)]
    pub retention: Field<Retention>,
}

/// `spec.prune.retention`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Retention {
    /// `.keepLast`.
    #[serde(default, rename = "keepLast")]
    pub last: Field<i64>,
    /// `.keepHourly`.
    #[serde(default, rename = "keepHourly")]
    pub hourly: Field<i64>,
    /// `.keepDaily`.
    #[serde(default, rename = "keepDaily")]
    pub daily: Field<i64>,
    /// `.keepWeekly`.
    #[serde(default, rename = "keepWeekly")]
    pub weekly: Field<i64>,
    /// `.keepMonthly`.
    #[serde(default, rename = "keepMonthly")]
    pub monthly: Field<i64>,
    /// `.keepYearly`.
    #[serde(default, rename = "keepYearly")]
    pub yearly: Field<i64>,
}

/// A `Backup` of `k8up.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Backup {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<BackupSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Option<Status>,
}

/// `Backup.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupSpec {
    /// `spec.labelSelectors`.
    #[serde(default)]
    pub label_selectors: Field<Vec<LabelSelector>>,
}

/// `status` of a `Backup` or a `Restore`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Status {
    /// `status.conditions`.
    #[serde(default)]
    pub conditions: Field<Vec<Condition>>,
}

/// An entry of `status.conditions`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Condition {
    /// `.type`.
    #[serde(default)]
    pub r#type: Field<String>,
    /// `.status`.
    #[serde(default)]
    pub status: Field<String>,
    /// `.reason`.
    #[serde(default)]
    pub reason: Field<String>,
    /// `.message`.
    #[serde(default)]
    pub message: Field<String>,
    /// `.lastTransitionTime`.
    #[serde(default)]
    pub last_transition_time: Field<String>,
}

/// A `Restore` of `k8up.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Restore {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<RestoreSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Option<Status>,
}

/// `Restore.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestoreSpec {
    /// `spec.snapshot`.
    #[serde(default)]
    pub snapshot: Field<String>,
    /// `spec.delete`.
    #[serde(default)]
    pub delete: Field<bool>,
    /// `spec.restoreMethod`.
    #[serde(default)]
    pub restore_method: Field<RestoreMethod>,
}

/// `spec.restoreMethod`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct RestoreMethod {
    /// `spec.restoreMethod.folder`.
    #[serde(default)]
    pub folder: Field<Folder>,
}

/// `spec.restoreMethod.folder`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Folder {
    /// `.claimName`.
    #[serde(default)]
    pub claim_name: Field<String>,
}

/// A `Snapshot` of `k8up.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Snapshot {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<SnapshotSpec>,
}

/// `Snapshot.spec`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct SnapshotSpec {
    /// `spec.id`.
    #[serde(default)]
    pub id: Field<String>,
    /// `spec.date`.
    #[serde(default)]
    pub date: Field<String>,
    /// `spec.repository`.
    #[serde(default)]
    pub repository: Field<String>,
    /// `spec.paths`.
    #[serde(default)]
    pub paths: Field<Vec<String>>,
}
