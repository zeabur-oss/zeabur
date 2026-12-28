//! CloudNativePG's `postgresql.cnpg.io/v1` kinds and the Barman Cloud plugin's
//! `barmancloud.cnpg.io/v1` `ObjectStore`, with only the fields Zeabur reads [cnpg-crds]
//! [barman-crds].
//!
//! A field the reading needs is required, so an object without it does not read. The test checks
//! every type against the CRDs of the chart release the catalogue installs
//! (`fixtures/crds/cloudnative-pg.yaml`).
//!
//! [cnpg-crds]: https://github.com/cloudnative-pg/cloudnative-pg/tree/v1.30.1/config/crd/bases
//! [barman-crds]: https://github.com/cloudnative-pg/plugin-barman-cloud/tree/v0.15.1/config/crd/bases

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[expect(
    clippy::disallowed_types,
    reason = "shown as the operator stores them, so a quantity keeps its number or string form"
)]
type StoredResources = serde_json::Value;

/// `Cluster`: a PostgreSQL primary and its replicas.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "postgresql.cnpg.io",
    version = "v1",
    kind = "Cluster",
    plural = "clusters",
    namespaced,
    status = "ClusterStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct ClusterSpec {
    /// How many instances it runs, the primary included.
    pub instances: i64,
    /// The PostgreSQL image, when it does not come from an image catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_name: Option<String>,
    /// The image catalog and major version its image comes from, without `image_name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_catalog_ref: Option<ImageCatalogRef>,
    /// How the first instance starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bootstrap: Option<Bootstrap>,
    /// The CNPG-I plugins it uses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<Plugin>,
    /// The PostgreSQL configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postgresql: Option<Postgresql>,
    /// Each instance's data volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<Storage>,
    /// The instances' resources, shown as they are.
    ///
    /// Edge: shown as the operator stores them, so a quantity keeps its number or string form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<StoredResources>,
}

/// The image catalog entry a `Cluster` runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageCatalogRef {
    /// `ImageCatalog`, in the cluster's namespace, or `ClusterImageCatalog`.
    pub kind: String,
    /// The catalog's name.
    pub name: String,
    /// The PostgreSQL major version.
    pub major: i64,
}

/// `ClusterImageCatalog`: a PostgreSQL image for each major version, which every `Cluster` that
/// names it and a major runs. When an image changes, CloudNativePG rolls it out to them.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "postgresql.cnpg.io",
    version = "v1",
    kind = "ClusterImageCatalog",
    plural = "clusterimagecatalogs"
)]
#[serde(rename_all = "camelCase")]
pub struct ClusterImageCatalogSpec {
    /// The image of each major version.
    pub images: Vec<CatalogImage>,
}

/// One image of an image catalog.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogImage {
    /// The PostgreSQL major version.
    pub major: i64,
    /// The image.
    pub image: String,
}

/// How the first instance of a `Cluster` starts.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Bootstrap {
    /// A new, empty database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initdb: Option<Initdb>,
    /// A database started from a backup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Recovery>,
}

/// The external cluster named in a recovery bootstrap.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Recovery {
    /// The name in externalClusters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// The `initdb` bootstrap: the application database and its owner, `app` when absent.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Initdb {
    /// The application database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    /// The user that owns it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The Secret with the owner's credentials, when CloudNativePG does not make one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<LocalObjectReference>,
}

/// An object of the same namespace, by name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct LocalObjectReference {
    /// Its name.
    pub name: String,
}

/// An entry of a `Cluster`'s `spec.plugins`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Plugin {
    /// The plugin's name, such as `barman-cloud.cloudnative-pg.io`.
    pub name: String,
    /// Whether it is on; on when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Its settings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, String>,
}

/// A `Cluster`'s PostgreSQL configuration.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Postgresql {
    /// The `postgresql.conf` settings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, String>,
}

/// Each instance's data volume.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    /// Its size, such as `1Gi`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    /// Its `StorageClass`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
}

/// A `Cluster`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterStatus {
    /// The phase, in CloudNativePG's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// Why it is in that phase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_reason: Option<String>,
    /// The image the instances run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The instances that are ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_instances: Option<i64>,
    /// The primary instance's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_primary: Option<String>,
    /// When that instance last became the primary, in RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_primary_timestamp: Option<String>,
    /// The read-write Service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_service: Option<String>,
    /// Its conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

/// A condition of a `Cluster`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Condition {
    /// What it is about.
    #[serde(rename = "type")]
    pub kind: String,
    /// Whether it holds.
    pub status: ConditionStatus,
    /// Why, in one word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Why, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// When the status last changed.
    pub last_transition_time: Time,
}

/// A condition's status; Kubernetes fixes the three values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the values say it")]
pub enum ConditionStatus {
    True,
    False,
    Unknown,
}

impl ConditionStatus {
    /// The word Kubernetes writes.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::True => "True",
            Self::False => "False",
            Self::Unknown => "Unknown",
        }
    }
}

/// `ScheduledBackup`: backups of a `Cluster` on a schedule.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "postgresql.cnpg.io",
    version = "v1",
    kind = "ScheduledBackup",
    plural = "scheduledbackups",
    namespaced
)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledBackupSpec {
    /// A six-field cron expression whose first field is seconds.
    pub schedule: String,
    /// The `Cluster` it backs up.
    pub cluster: LocalObjectReference,
    /// Whether it is paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suspend: Option<bool>,
    /// What owns the backups it takes: `self`, `cluster` or `none`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_owner_reference: Option<String>,
    /// How it backs up, such as `plugin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// The plugin that backs up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_configuration: Option<PluginConfiguration>,
}

/// The plugin a backup goes through.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct PluginConfiguration {
    /// The plugin's name.
    pub name: String,
    /// What the plugin gets for this backup. The Barman Cloud plugin reads none of them; Zeabur
    /// keeps the location of the backup here (see `writes`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<BTreeMap<String, String>>,
}

/// `Backup`: one base backup of a `Cluster`.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "postgresql.cnpg.io",
    version = "v1",
    kind = "Backup",
    plural = "backups",
    namespaced,
    status = "BackupStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct BackupSpec {
    /// The `Cluster` it backs up.
    pub cluster: LocalObjectReference,
    /// How it backs up, such as `plugin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// The plugin that backs up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_configuration: Option<PluginConfiguration>,
}

/// A `Backup`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatus {
    /// Where the backup is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<BackupPhase>,
    /// When it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Time>,
    /// When it stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<Time>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The backup's ID in the store, which a recovery names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_id: Option<String>,
}

/// Where a `Backup` is [cnpg-phases].
///
/// [cnpg-phases]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/api/v1/backup_types.go
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub enum BackupPhase {
    /// Waiting to start.
    #[serde(rename = "pending")]
    Pending,
    /// Started.
    #[serde(rename = "started")]
    Started,
    /// Running.
    #[serde(rename = "running")]
    Running,
    /// Finishing.
    #[serde(rename = "finalizing")]
    Finalizing,
    /// Done.
    #[serde(rename = "completed")]
    Completed,
    /// Failed.
    #[serde(rename = "failed")]
    Failed,
    /// Failed because the write-ahead log does not archive.
    #[serde(rename = "walArchivingFailing")]
    WalArchivingFailing,
    /// Failed because its spec is not valid.
    #[serde(rename = "invalid backup definition")]
    Invalid,
    /// Another word, kept as the operator wrote it.
    #[serde(untagged)]
    #[schemars(skip)]
    Other(String),
}

/// `ObjectStore`: where the Barman Cloud plugin keeps a `Cluster`'s backups and archive.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "barmancloud.cnpg.io",
    version = "v1",
    kind = "ObjectStore",
    plural = "objectstores",
    namespaced,
    status = "ObjectStoreStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct ObjectStoreSpec {
    /// The bucket and how to reach it.
    pub configuration: Configuration,
    /// How long backups stay, such as `30d`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention_policy: Option<String>,
    /// The plugin's sidecar in each instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_sidecar_configuration: Option<SidecarConfiguration>,
}

/// The Barman Cloud sidecar of each instance.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct SidecarConfiguration {
    /// What it asks for and may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Resources>,
}

/// CPU and memory, as quantities by resource name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct Resources {
    /// What it asks for.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requests: BTreeMap<String, String>,
    /// What it may use.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limits: BTreeMap<String, String>,
}

/// How a backup or the archive compresses its files.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Compression {
    /// `snappy`, `gzip` and others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compression: Option<String>,
}

/// An `ObjectStore`'s bucket and how to reach it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Configuration {
    /// The bucket and folder, such as `s3://backups/db`.
    #[serde(rename = "destinationPath")]
    pub destination_path: String,
    /// The S3 endpoint, when it is not AWS.
    #[serde(
        default,
        rename = "endpointURL",
        skip_serializing_if = "Option::is_none"
    )]
    pub endpoint_url: Option<String>,
    /// The S3 access key.
    #[serde(
        default,
        rename = "s3Credentials",
        skip_serializing_if = "Option::is_none"
    )]
    pub s3_credentials: Option<S3Credentials>,
    /// How the write-ahead log is archived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wal: Option<Compression>,
    /// How base backups are written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Compression>,
}

/// An `ObjectStore`'s S3 access key.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct S3Credentials {
    /// The Secret key with the access key ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_key_id: Option<SecretKeySelector>,
    /// The Secret key with the secret access key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_access_key: Option<SecretKeySelector>,
    /// The Secret key with the region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<SecretKeySelector>,
}

/// A key of a Secret of the same namespace.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct SecretKeySelector {
    /// The Secret's name.
    pub name: String,
    /// The key.
    pub key: String,
}

/// An `ObjectStore`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectStoreStatus {
    /// What the store holds of each server, by server name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub server_recovery_window: BTreeMap<String, RecoveryWindow>,
}

/// What an `ObjectStore` holds of one server.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryWindow {
    /// The earliest time a recovery can reach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_recoverability_point: Option<Time>,
    /// When the newest backup that succeeded ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_successful_backup_time: Option<Time>,
}
