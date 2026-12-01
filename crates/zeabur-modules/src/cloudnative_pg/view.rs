//! The fields Zeabur reads of CloudNativePG's `Cluster`, `ScheduledBackup` and `Backup`, and of
//! the Barman Cloud plugin's `ObjectStore`.
//!
//! Each field's doc comment gives its path in the upstream CRD [cnpg-crds] [barman-crds]. Every
//! field is optional, a value of another shape than expected is [`Field::Unread`], and unknown
//! fields are allowed, so a newer operator's object still reads. The views are of the releases the
//! catalog installs, [`OPERATOR`] and [`PLUGIN`].
//!
//! [cnpg-crds]: https://github.com/cloudnative-pg/cloudnative-pg/tree/v1.30.1/config/crd/bases
//! [barman-crds]: https://github.com/cloudnative-pg/plugin-barman-cloud/tree/v0.15.1/config/crd/bases

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::ResourceRequirements;
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use serde::Deserialize;
use zeabur_model::Field;

/// The CloudNativePG release the views are of.
pub(super) const OPERATOR: &str = "CloudNativePG v1.30.1";

/// The Barman Cloud plugin release the `ObjectStore` view is of.
pub(super) const PLUGIN: &str = "plugin-barman-cloud v0.15.1";

/// A `Cluster` of `postgresql.cnpg.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Cluster {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<ClusterSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Option<ClusterStatus>,
}

/// `Cluster.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClusterSpec {
    /// `spec.instances`.
    #[serde(default)]
    pub instances: Field<i64>,
    /// `spec.imageName`.
    #[serde(default)]
    pub image_name: Field<String>,
    /// `spec.bootstrap`.
    #[serde(default)]
    pub bootstrap: Field<Bootstrap>,
    /// `spec.plugins`.
    #[serde(default)]
    pub plugins: Field<Vec<Plugin>>,
    /// `spec.postgresql`.
    #[serde(default)]
    pub postgresql: Field<Postgresql>,
    /// `spec.storage`.
    #[serde(default)]
    pub storage: Field<Storage>,
    /// `spec.resources`.
    #[serde(default)]
    pub resources: Field<ResourceRequirements>,
}

/// `spec.bootstrap`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Bootstrap {
    /// `spec.bootstrap.initdb`.
    #[serde(default)]
    pub initdb: Field<Initdb>,
}

/// `spec.bootstrap.initdb`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Initdb {
    /// `spec.bootstrap.initdb.database`.
    #[serde(default)]
    pub database: Field<String>,
    /// `spec.bootstrap.initdb.owner`.
    #[serde(default)]
    pub owner: Field<String>,
    /// `spec.bootstrap.initdb.secret`.
    #[serde(default)]
    pub secret: Field<LocalObjectReference>,
}

/// A reference to an object of the same namespace, by `name`: `spec.bootstrap.initdb.secret`,
/// `spec.cluster` of a `ScheduledBackup` and of a `Backup`, and the Secret keys of an
/// `ObjectStore`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct LocalObjectReference {
    /// `.name`.
    #[serde(default)]
    pub name: Field<String>,
}

/// An entry of `spec.plugins`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Plugin {
    /// `spec.plugins[].name`.
    #[serde(default)]
    pub name: Field<String>,
    /// `spec.plugins[].enabled`.
    #[serde(default)]
    pub enabled: Field<bool>,
    /// `spec.plugins[].parameters`.
    #[serde(default)]
    pub parameters: Field<BTreeMap<String, String>>,
}

/// `spec.postgresql`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Postgresql {
    /// `spec.postgresql.parameters`.
    #[serde(default)]
    pub parameters: Field<BTreeMap<String, String>>,
}

/// `spec.storage`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Storage {
    /// `spec.storage.size`.
    #[serde(default)]
    pub size: Field<Quantity>,
    /// `spec.storage.storageClass`.
    #[serde(default)]
    pub storage_class: Field<String>,
}

/// `Cluster.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClusterStatus {
    /// `status.phase`.
    #[serde(default)]
    pub phase: Field<String>,
    /// `status.phaseReason`.
    #[serde(default)]
    pub phase_reason: Field<String>,
    /// `status.image`.
    #[serde(default)]
    pub image: Field<String>,
    /// `status.readyInstances`.
    #[serde(default)]
    pub ready_instances: Field<i64>,
    /// `status.currentPrimary`.
    #[serde(default)]
    pub current_primary: Field<String>,
    /// `status.writeService`.
    #[serde(default)]
    pub write_service: Field<String>,
    /// `status.conditions`.
    #[serde(default)]
    pub conditions: Field<Vec<Condition>>,
}

/// An entry of `status.conditions`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Condition {
    /// `status.conditions[].type`.
    #[serde(default, rename = "type")]
    pub kind: Field<String>,
    /// `status.conditions[].status`: `True`, `False` or `Unknown`.
    #[serde(default)]
    pub status: Field<String>,
    /// `status.conditions[].reason`.
    #[serde(default)]
    pub reason: Field<String>,
    /// `status.conditions[].message`.
    #[serde(default)]
    pub message: Field<String>,
    /// `status.conditions[].lastTransitionTime`.
    #[serde(default)]
    pub last_transition_time: Field<String>,
}

/// A `ScheduledBackup` of `postgresql.cnpg.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct ScheduledBackup {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<ScheduledBackupSpec>,
}

/// `ScheduledBackup.spec`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct ScheduledBackupSpec {
    /// `spec.schedule`.
    #[serde(default)]
    pub schedule: Field<String>,
    /// `spec.cluster`.
    #[serde(default)]
    pub cluster: Field<LocalObjectReference>,
    /// `spec.suspend`.
    #[serde(default)]
    pub suspend: Field<bool>,
}

/// A `Backup` of `postgresql.cnpg.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Backup {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<BackupSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Option<BackupStatus>,
}

/// `Backup.spec`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct BackupSpec {
    /// `spec.cluster`.
    #[serde(default)]
    pub cluster: Field<LocalObjectReference>,
}

/// `Backup.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupStatus {
    /// `status.phase`: `pending`, `started`, `running`, `finalizing`, `completed`, `failed` and
    /// others a newer release may add.
    #[serde(default)]
    pub phase: Field<String>,
    /// `status.startedAt`.
    #[serde(default)]
    pub started_at: Field<String>,
    /// `status.stoppedAt`.
    #[serde(default)]
    pub stopped_at: Field<String>,
    /// `status.error`.
    #[serde(default)]
    pub error: Field<String>,
    /// `status.backupId`.
    #[serde(default)]
    pub backup_id: Field<String>,
}

/// An `ObjectStore` of `barmancloud.cnpg.io/v1`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct ObjectStore {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<ObjectStoreSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Option<ObjectStoreStatus>,
}

/// `ObjectStore.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ObjectStoreSpec {
    /// `spec.configuration`.
    #[serde(default)]
    pub configuration: Field<Configuration>,
    /// `spec.retentionPolicy`.
    #[serde(default)]
    pub retention_policy: Field<String>,
}

/// `spec.configuration`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Configuration {
    /// `spec.configuration.destinationPath`.
    #[serde(default, rename = "destinationPath")]
    pub destination_path: Field<String>,
    /// `spec.configuration.endpointURL`.
    #[serde(default, rename = "endpointURL")]
    pub endpoint_url: Field<String>,
    /// `spec.configuration.s3Credentials`.
    #[serde(default, rename = "s3Credentials")]
    pub s3_credentials: Field<S3Credentials>,
}

/// `spec.configuration.s3Credentials`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct S3Credentials {
    /// `spec.configuration.s3Credentials.secretAccessKey`.
    #[serde(default, rename = "secretAccessKey")]
    pub secret_access_key: Field<LocalObjectReference>,
}

/// `ObjectStore.status`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct ObjectStoreStatus {
    /// `status.serverRecoveryWindow`, by server name.
    #[serde(default, rename = "serverRecoveryWindow")]
    pub server_recovery_window: Field<BTreeMap<String, RecoveryWindow>>,
}

/// An entry of `status.serverRecoveryWindow`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct RecoveryWindow {
    /// `status.serverRecoveryWindow.<server>.firstRecoverabilityPoint`.
    #[serde(default, rename = "firstRecoverabilityPoint")]
    pub first_recoverability_point: Field<String>,
    /// `status.serverRecoveryWindow.<server>.lastSuccessfulBackupTime`.
    #[serde(default, rename = "lastSuccessfulBackupTime")]
    pub last_successful_backup_time: Field<String>,
}
