//! K8up's `k8up.io/v1` kinds, with only the fields Zeabur reads or writes [k8up-api].
//!
//! Each field is declared once, for reads and for the objects Zeabur writes. A field the reading
//! needs is required, so an object without it does not read. The tests check every type against
//! the CRDs of the chart release the catalogue installs (`fixtures/crds/k8up.yaml`).
//!
//! [k8up-api]: https://docs.k8up.io/k8up/2.16/references/api-reference.html

use k8s_openapi::api::core::v1::{
    Container, EnvFromSource, LocalObjectReference, PodSecurityContext, ResourceRequirements,
    SecretKeySelector,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, Time};
use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;

#[expect(
    clippy::disallowed_types,
    reason = "K8up's settings, copied to a run as they are"
)]
type CopiedSetting = serde_json::Value;

/// `Schedule`: the backups it runs and where they go.
#[derive(CustomResource, Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[kube(group = "k8up.io", version = "v1", kind = "Schedule", namespaced)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleSpec {
    /// The backend of each job, unless the job names its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<Backend>,
    /// The Pod security context of each job, unless the job names its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_security_context: Option<PodSecurityContext>,
    /// The `PodConfig` of each job, unless the job names its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_config_ref: Option<LocalObjectReference>,
    /// The backups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<ScheduleBackup>,
    /// The prunes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prune: Option<Prune>,
}

/// A `Schedule`'s backups: a `Backup` spec and when it runs.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleBackup {
    /// The cron expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// What each run backs up, and how.
    #[serde(flatten)]
    pub run: BackupSpec,
}

/// A `Schedule`'s prunes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Prune {
    /// The cron expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// What a prune keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention>,
}

/// How many snapshots a prune keeps, by period.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[expect(
    missing_docs,
    clippy::struct_field_names,
    reason = "restic's `--keep-*` flags, one per field"
)]
pub struct Retention {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_last: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_hourly: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_daily: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_weekly: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_monthly: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_yearly: Option<i64>,
}

/// A restic backend. Zeabur reads where an S3 backend writes; the rest is copied as it is.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Backend {
    /// The key of the Secret that holds the restic repository's password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_password_secret_ref: Option<SecretKeySelector>,
    /// More variables of each job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_from: Option<Vec<EnvFromSource>>,
    /// An S3 bucket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s3: Option<S3>,
    /// The other fields.
    ///
    /// Edge: the other backends and their settings, copied to a run as they are.
    #[serde(flatten)]
    pub other: Map<String, CopiedSetting>,
}

/// An S3 bucket of a backend. Zeabur reads the endpoint and the bucket; the rest is copied as it
/// is.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct S3 {
    /// The endpoint's URL; absent when the operator's default applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// The bucket, with a path after it; absent when the operator's default applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bucket: Option<String>,
    /// The key of the Secret that holds the access key ID.
    #[serde(
        default,
        rename = "accessKeyIDSecretRef",
        skip_serializing_if = "Option::is_none"
    )]
    pub access_key_id_secret_ref: Option<SecretKeySelector>,
    /// The key of the Secret that holds the secret access key.
    #[serde(
        default,
        rename = "secretAccessKeySecretRef",
        skip_serializing_if = "Option::is_none"
    )]
    pub secret_access_key_secret_ref: Option<SecretKeySelector>,
    /// The other fields.
    ///
    /// Edge: the bucket's other settings, copied to a run as they are.
    #[serde(flatten)]
    pub other: Map<String, CopiedSetting>,
}

/// `PodConfig`: what K8up merges into the pods of a job that names it.
#[derive(CustomResource, Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[kube(group = "k8up.io", version = "v1", kind = "PodConfig", namespaced)]
pub struct PodConfigSpec {
    /// The pod template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<PodConfigTemplate>,
}

/// The pod template of a `PodConfig`. The CRD keeps no field of its `metadata`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
pub struct PodConfigTemplate {
    /// The parts of the pod spec that K8up merges into its pods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<PodConfigPodSpec>,
}

/// The parts of a pod spec Zeabur sets in a `PodConfig`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PodConfigPodSpec {
    /// The pod's security context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security_context: Option<PodSecurityContext>,
    /// The containers, which K8up merges by name.
    #[serde(default)]
    pub containers: Vec<Container>,
}

/// `Backup`: one backup of the claims of its namespace.
///
/// A run-now `Backup` copies the backup spec of its `Schedule`, so the fields Zeabur does not
/// read are here to be copied as they are.
#[derive(CustomResource, Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "k8up.io",
    version = "v1",
    kind = "Backup",
    namespaced,
    status = "RunStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct BackupSpec {
    /// The claims it backs up: those matching one of the selectors, every claim when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub label_selectors: Vec<LabelSelector>,
    /// Where it writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<Backend>,
    /// The Pod security context of its job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_security_context: Option<PodSecurityContext>,
    /// The `PodConfig` of its job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_config_ref: Option<LocalObjectReference>,
    /// How long its job may run, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_deadline_seconds: Option<i64>,
    /// The cluster name of its metrics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_name: Option<String>,
    /// How many failed jobs it keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_jobs_history_limit: Option<i64>,
    /// How many jobs it keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_jobs: Option<i64>,
    /// The Prometheus push gateway.
    #[serde(default, rename = "promURL", skip_serializing_if = "Option::is_none")]
    pub prom_url: Option<String>,
    /// The resources of its job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<ResourceRequirements>,
    /// Where it sends its statistics.
    #[serde(default, rename = "statsURL", skip_serializing_if = "Option::is_none")]
    pub stats_url: Option<String>,
    /// How many successful jobs it keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub successful_jobs_history_limit: Option<i64>,
    /// The restic tags of its snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The volumes its job mounts.
    ///
    /// Edge: K8up's own volume sources, copied to a run as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volumes: Option<CopiedSetting>,
}

/// `Restore`: one snapshot written back.
#[derive(CustomResource, Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "k8up.io",
    version = "v1",
    kind = "Restore",
    namespaced,
    status = "RunStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSpec {
    /// The restic ID of the snapshot; the newest when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<String>,
    /// Where the files go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_method: Option<RestoreMethod>,
    /// restic deletes the files the snapshot does not have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete: Option<bool>,
    /// Where it reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<Backend>,
    /// The Pod security context of its job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_security_context: Option<PodSecurityContext>,
    /// The `PodConfig` of its job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_config_ref: Option<LocalObjectReference>,
}

/// Where a `Restore` writes the files.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct RestoreMethod {
    /// Into a claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<FolderRestore>,
}

/// A restore into a claim.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderRestore {
    /// The claim.
    pub claim_name: String,
}

/// How a `Backup` or a `Restore` went [k8up-status].
///
/// [k8up-status]: https://docs.k8up.io/k8up/2.16/references/status.html
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct RunStatus {
    /// Its conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

/// A condition of a `Backup` or a `Restore`. The CRDs require every field.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Condition {
    /// What it is about.
    #[serde(rename = "type")]
    pub kind: ConditionType,
    /// Whether it holds.
    pub status: ConditionStatus,
    /// Why, in one word.
    pub reason: Reason,
    /// Why, for people.
    pub message: String,
    /// When `status` last changed.
    pub last_transition_time: Time,
}

/// The condition types Zeabur reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub enum ConditionType {
    /// The run is over, with the reason `Succeeded` or `Failed`.
    Completed,
    /// The run is going.
    Progressing,
    /// The job is created.
    Ready,
    /// Another type.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// A condition's status; Kubernetes fixes the three values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the values say it")]
pub enum ConditionStatus {
    True,
    False,
    Unknown,
}

/// The reasons Zeabur reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub enum Reason {
    /// The run finished well.
    Succeeded,
    /// The run failed.
    Failed,
    /// Another reason.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// `Snapshot`: one restic snapshot of a repository a backup wrote to.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(group = "k8up.io", version = "v1", kind = "Snapshot", namespaced)]
pub struct SnapshotSpec {
    /// restic's ID.
    pub id: String,
    /// When it was taken.
    pub date: Time,
    /// What it holds.
    pub paths: Vec<String>,
    /// The repository, as restic names it.
    pub repository: String,
}
