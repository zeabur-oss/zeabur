//! MOCO's `moco.cybozu.com/v1beta2` kinds, with only the fields Zeabur reads [moco-crd].
//!
//! A field the reading needs is required, so an object without it does not read. The test checks
//! every type against the CRDs of the chart release the catalogue installs
//! (`fixtures/crds/moco.yaml`).
//!
//! [moco-crd]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/crd_mysqlcluster_v1beta2.md

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[expect(
    clippy::disallowed_types,
    reason = "shown as the operator stores them, so a quantity keeps its number or string form"
)]
type StoredResources = serde_json::Value;

/// `MySQLCluster`: a MySQL primary and its replicas.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "moco.cybozu.com",
    version = "v1beta2",
    kind = "MySQLCluster",
    plural = "mysqlclusters",
    namespaced,
    status = "MySQLClusterStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct MySQLClusterSpec {
    /// Whether MOCO stops the members, keeping their data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline: Option<bool>,
    /// How many members it runs; one when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i64>,
    /// The `BackupPolicy` that backs it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_policy_name: Option<String>,
    /// The members' Pod.
    pub pod_template: PodTemplate,
    /// The members' claims; `mysql-data` holds the data.
    pub volume_claim_templates: Vec<ClaimTemplate>,
}

/// The members' Pod.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct PodTemplate {
    /// Its spec.
    pub spec: PodSpec,
}

/// The members' Pod spec.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct PodSpec {
    /// Its containers; `mysqld` runs MySQL.
    #[serde(default)]
    pub containers: Vec<Container>,
}

/// A container of the members' Pod.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Container {
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Its resources, shown as they are.
    ///
    /// Edge: shown as the operator stores them, so a quantity keeps its number or string form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<StoredResources>,
}

/// A claim of each member.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ClaimTemplate {
    /// Its name.
    pub metadata: ClaimMeta,
    /// Its spec.
    pub spec: ClaimSpec,
}

/// The name of a claim of each member.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ClaimMeta {
    /// The name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A claim's spec.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaimSpec {
    /// How it is mounted, such as `ReadWriteOnce`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub access_modes: Vec<String>,
    /// Its `StorageClass`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class_name: Option<String>,
    /// What it asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<ClaimResources>,
}

/// What a claim asks for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ClaimResources {
    /// The amounts, such as `storage: 1Gi`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requests: BTreeMap<String, IntOrString>,
}

/// A `MySQLCluster`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MySQLClusterStatus {
    /// Its conditions: `Initialized`, `Available` and `Healthy`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
    /// The last reconciliation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconcile_info: Option<ReconcileInfo>,
    /// How many members are in sync, the primary with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_replicas: Option<i64>,
    /// The index of the primary member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_primary_index: Option<i64>,
    /// When the operator finished restoring the data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_time: Option<k8s_openapi::apimachinery::pkg::apis::meta::v1::Time>,
    /// The last backup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<BackupStatus>,
}

/// A condition of a `MySQLCluster`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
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

/// The last reconciliation of a `MySQLCluster`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ReconcileInfo {
    /// The generation it reconciled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<i64>,
}

/// The last backup of a `MySQLCluster`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct BackupStatus {
    /// When it was taken, the point a restore of it names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
}

/// `BackupPolicy`: when and where MOCO backs up the clusters that name it.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "moco.cybozu.com",
    version = "v1beta2",
    kind = "BackupPolicy",
    plural = "backuppolicies",
    namespaced
)]
#[serde(rename_all = "camelCase")]
pub struct BackupPolicySpec {
    /// A cron expression.
    pub schedule: String,
    /// The time zone of the backup CronJob.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// What happens when a backup is due while one runs: `Forbid` skips it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concurrency_policy: Option<String>,
    /// The backup Job's settings.
    pub job_config: JobConfig,
}

/// A backup Job's settings.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct JobConfig {
    /// The ServiceAccount the Job runs as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_account_name: Option<String>,
    /// The bucket.
    pub bucket_config: BucketConfig,
    /// Where the Job's environment comes from; the first Secret holds the S3 keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_from: Vec<EnvFromSource>,
    /// The threads the backup uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<i64>,
    /// The CPU the Job asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<String>,
    /// The memory the Job asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
    /// The Job's scratch volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_volume: Option<WorkVolume>,
}

/// A backup Job's scratch volume.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct WorkVolume {
    /// A claim that lives as long as the Job's pod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ephemeral: Option<Ephemeral>,
}

/// An ephemeral volume.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Ephemeral {
    /// Its claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_claim_template: Option<EphemeralClaim>,
}

/// An ephemeral volume's claim.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct EphemeralClaim {
    /// Its spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<ClaimSpec>,
}

/// The bucket of a backup Job.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct BucketConfig {
    /// Its name.
    #[serde(rename = "bucketName")]
    pub bucket_name: String,
    /// The S3 endpoint.
    #[serde(
        rename = "endpointURL",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub endpoint_url: Option<String>,
    /// Whether the bucket is in the path rather than the host name.
    #[serde(
        rename = "usePathStyle",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub use_path_style: Option<bool>,
}

/// A source of a backup Job's environment.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnvFromSource {
    /// A Secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<SecretRef>,
}

/// A Secret of the same namespace.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct SecretRef {
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}
