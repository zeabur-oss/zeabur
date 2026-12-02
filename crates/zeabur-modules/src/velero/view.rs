//! The fields Zeabur reads of Velero's `Backup`, `Schedule`, `Restore`, `BackupStorageLocation`,
//! `PodVolumeBackup` and `DownloadRequest`.
//!
//! Each field's doc comment gives its path in the upstream CRD [velero-crds]. Every field is
//! optional, a value of another shape than expected is [`Field::Unread`], and unknown fields are
//! allowed, so a newer Velero's object still reads. A phase is a string: a phase of a newer
//! Velero is not an error. What Zeabur writes is not here: it is built as JSON.
//!
//! [velero-crds]: https://github.com/vmware-tanzu/velero/tree/v1.18.4/config/crd/v1/bases

use std::collections::BTreeMap;

use serde::Deserialize;
use zeabur_model::Field;

/// The Velero release the views are of.
pub(super) const VELERO: &str = "Velero v1.18.4";

/// A `Backup` of `velero.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Backup {
    /// `spec`.
    #[serde(default)]
    pub spec: Field<BackupSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Field<BackupStatus>,
}

/// `Backup.spec`, and `Schedule.spec.template`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupSpec {
    /// `.includedNamespaces`.
    #[serde(default)]
    pub included_namespaces: Field<Vec<String>>,
    /// `.excludedNamespaces`.
    #[serde(default)]
    pub excluded_namespaces: Field<Vec<String>>,
    /// `.defaultVolumesToFsBackup`.
    #[serde(default)]
    pub default_volumes_to_fs_backup: Field<bool>,
    /// `.storageLocation`.
    #[serde(default)]
    pub storage_location: Field<String>,
    /// `.ttl`.
    #[serde(default)]
    pub ttl: Field<String>,
}

/// `Backup.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupStatus {
    /// `status.phase`.
    #[serde(default)]
    pub phase: Field<String>,
    /// `status.errors`.
    #[serde(default)]
    pub errors: Field<i64>,
    /// `status.warnings`.
    #[serde(default)]
    pub warnings: Field<i64>,
    /// `status.startTimestamp`.
    #[serde(default)]
    pub start_timestamp: Field<String>,
    /// `status.completionTimestamp`.
    #[serde(default)]
    pub completion_timestamp: Field<String>,
    /// `status.expiration`.
    #[serde(default)]
    pub expiration: Field<String>,
    /// `status.progress`.
    #[serde(default)]
    pub progress: Field<BackupProgress>,
    /// `status.failureReason`.
    #[serde(default)]
    pub failure_reason: Field<String>,
    /// `status.validationErrors`.
    #[serde(default)]
    pub validation_errors: Field<Vec<String>>,
}

/// `status.progress` of a `Backup`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupProgress {
    /// `.itemsBackedUp`.
    #[serde(default)]
    pub items_backed_up: Field<i64>,
    /// `.totalItems`.
    #[serde(default)]
    pub total_items: Field<i64>,
}

/// A `Schedule` of `velero.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Schedule {
    /// `spec`.
    #[serde(default)]
    pub spec: Field<ScheduleSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Field<ScheduleStatus>,
}

/// `Schedule.spec`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct ScheduleSpec {
    /// `spec.schedule`.
    #[serde(default)]
    pub schedule: Field<String>,
    /// `spec.paused`.
    #[serde(default)]
    pub paused: Field<bool>,
    /// `spec.template`.
    #[serde(default)]
    pub template: Field<BackupSpec>,
}

/// `Schedule.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScheduleStatus {
    /// `status.lastBackup`.
    #[serde(default)]
    pub last_backup: Field<String>,
    /// `status.validationErrors`.
    #[serde(default)]
    pub validation_errors: Field<Vec<String>>,
}

/// A `Restore` of `velero.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Restore {
    /// `spec`.
    #[serde(default)]
    pub spec: Field<RestoreSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Field<RestoreStatus>,
}

/// `Restore.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestoreSpec {
    /// `spec.backupName`.
    #[serde(default)]
    pub backup_name: Field<String>,
    /// `spec.namespaceMapping`.
    #[serde(default)]
    pub namespace_mapping: Field<BTreeMap<String, String>>,
    /// `spec.includedNamespaces`.
    #[serde(default)]
    pub included_namespaces: Field<Vec<String>>,
    /// `spec.includedResources`.
    #[serde(default)]
    pub included_resources: Field<Vec<String>>,
}

/// `Restore.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestoreStatus {
    /// `status.phase`.
    #[serde(default)]
    pub phase: Field<String>,
    /// `status.errors`.
    #[serde(default)]
    pub errors: Field<i64>,
    /// `status.warnings`.
    #[serde(default)]
    pub warnings: Field<i64>,
    /// `status.startTimestamp`.
    #[serde(default)]
    pub start_timestamp: Field<String>,
    /// `status.completionTimestamp`.
    #[serde(default)]
    pub completion_timestamp: Field<String>,
    /// `status.failureReason`.
    #[serde(default)]
    pub failure_reason: Field<String>,
    /// `status.validationErrors`.
    #[serde(default)]
    pub validation_errors: Field<Vec<String>>,
}

/// A `BackupStorageLocation` of `velero.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Location {
    /// `spec`.
    #[serde(default)]
    pub spec: Field<LocationSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Field<LocationStatus>,
}

/// `BackupStorageLocation.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LocationSpec {
    /// `spec.provider`.
    #[serde(default)]
    pub provider: Field<String>,
    /// `spec.default`.
    #[serde(default)]
    pub default: Field<bool>,
    /// `spec.config`.
    #[serde(default)]
    pub config: Field<BTreeMap<String, String>>,
    /// `spec.objectStorage`.
    #[serde(default)]
    pub object_storage: Field<ObjectStorage>,
    /// `spec.credential`.
    #[serde(default)]
    pub credential: Field<SecretRef>,
}

/// `spec.objectStorage` of a location.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ObjectStorage {
    /// `.bucket`.
    #[serde(default)]
    pub bucket: Field<String>,
    /// `.prefix`.
    #[serde(default)]
    pub prefix: Field<String>,
    /// `.caCertRef`.
    #[serde(default)]
    pub ca_cert_ref: Field<SecretRef>,
}

/// A reference to a Secret's key.
#[derive(Debug, Default, Deserialize)]
pub(super) struct SecretRef {
    /// `.name`.
    #[serde(default)]
    pub name: Field<String>,
}

/// `BackupStorageLocation.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LocationStatus {
    /// `status.phase`.
    #[serde(default)]
    pub phase: Field<String>,
    /// `status.lastValidationTime`.
    #[serde(default)]
    pub last_validation_time: Field<String>,
    /// `status.message`.
    #[serde(default)]
    pub message: Field<String>,
}

/// A `PodVolumeBackup` of `velero.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct PodVolumeBackup {
    /// `status`.
    #[serde(default)]
    pub status: Field<PodVolumeBackupStatus>,
}

/// `PodVolumeBackup.status`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct PodVolumeBackupStatus {
    /// `status.progress`.
    #[serde(default)]
    pub progress: Field<PodVolumeBackupProgress>,
}

/// `PodVolumeBackup.status.progress`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PodVolumeBackupProgress {
    /// `status.progress.bytesDone`.
    #[serde(default)]
    pub bytes_done: Field<i64>,
}

/// A `DownloadRequest` of `velero.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct DownloadRequest {
    /// `status`.
    #[serde(default)]
    pub status: Field<DownloadRequestStatus>,
}

/// `DownloadRequest.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DownloadRequestStatus {
    /// `status.downloadURL`.
    #[serde(default, rename = "downloadURL")]
    pub download_url: Field<String>,
    /// `status.expiration`.
    #[serde(default)]
    pub expiration: Field<String>,
    /// `status.phase`.
    #[serde(default)]
    pub phase: Field<String>,
}

/// `field` as text; `None` when it is not set or empty.
pub(super) fn text(
    field: &Field<String>,
    path: &str,
    gaps: &mut Vec<zeabur_model::ViewGap>,
) -> Option<String> {
    crate::filled(field.get(path, VELERO, gaps))
}

/// `field` as a time; one that is set and does not parse is a gap.
pub(super) fn time(
    field: &Field<String>,
    path: &str,
    gaps: &mut Vec<zeabur_model::ViewGap>,
) -> Option<k8s_openapi::jiff::Timestamp> {
    let text = text(field, path, gaps)?;
    text.parse()
        .map_err(|error| gaps.push(zeabur_model::ViewGap::unread(path, VELERO, &error)))
        .ok()
}

/// `field` as a count; a negative one is a gap.
pub(super) fn count(
    field: &Field<i64>,
    path: &str,
    gaps: &mut Vec<zeabur_model::ViewGap>,
) -> Option<u64> {
    let n = *field.get(path, VELERO, gaps)?;
    u64::try_from(n)
        .map_err(|error| gaps.push(zeabur_model::ViewGap::unread(path, VELERO, &error)))
        .ok()
}

/// `field` as a list; empty when it is not set or does not read, which the second case records.
pub(super) fn list(
    field: &Field<Vec<String>>,
    path: &str,
    gaps: &mut Vec<zeabur_model::ViewGap>,
) -> Vec<String> {
    field.get(path, VELERO, gaps).cloned().unwrap_or_default()
}
