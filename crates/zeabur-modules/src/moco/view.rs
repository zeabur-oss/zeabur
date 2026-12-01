//! The fields Zeabur reads of MOCO's `moco.cybozu.com/v1beta2` kinds, as of MOCO v0.37.0
//! (`config/crd/bases` of <https://github.com/cybozu-go/moco/tree/v0.37.0>).
//!
//! Each field names its upstream CRD path. A newer MOCO may add fields and enum values, which
//! the views ignore or read as text; a field of another shape is a gap (see
//! [`zeabur_model::ViewGap`]).

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::Deserialize;
use serde_json::Value;
use zeabur_model::Field;

/// `MySQLCluster`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Cluster {
    #[serde(default)]
    pub spec: ClusterSpec,
    #[serde(default)]
    pub status: Option<ClusterStatus>,
}

/// `MySQLCluster.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ClusterSpec {
    /// `spec.offline`.
    pub offline: Field<bool>,
    /// `spec.replicas`.
    pub replicas: Field<i64>,
    /// `spec.backupPolicyName`.
    pub backup_policy_name: Field<String>,
    /// `spec.podTemplate`.
    pub pod_template: Field<PodTemplate>,
    /// `spec.volumeClaimTemplates`.
    pub volume_claim_templates: Field<Vec<ClaimTemplate>>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct PodTemplate {
    pub spec: Option<PodSpec>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct PodSpec {
    pub containers: Option<Vec<Container>>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Container {
    pub name: Option<String>,
    pub image: Option<String>,
    /// As written, for the Database's resources.
    pub resources: Option<Value>,
}

/// An entry of `spec.volumeClaimTemplates`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct ClaimTemplate {
    pub metadata: Option<Named>,
    pub spec: Option<ClaimSpec>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Named {
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClaimSpec {
    pub storage_class_name: Option<String>,
    pub resources: Option<ClaimResources>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ClaimResources {
    pub requests: Option<BTreeMap<String, IntOrString>>,
}

/// `MySQLCluster.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ClusterStatus {
    /// `status.conditions`.
    pub conditions: Field<Vec<StatusCondition>>,
    /// `status.reconcileInfo`.
    pub reconcile_info: Field<ReconcileInfo>,
    /// `status.syncedReplicas`.
    pub synced_replicas: Field<i64>,
    /// `status.currentPrimaryIndex`.
    pub current_primary_index: Field<i64>,
    /// `status.backup`.
    pub backup: Field<BackupStatus>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct StatusCondition {
    pub r#type: Option<String>,
    pub status: Option<String>,
    pub reason: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ReconcileInfo {
    pub generation: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct BackupStatus {
    pub time: Option<String>,
}

/// `BackupPolicy`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Policy {
    #[serde(default)]
    pub spec: PolicySpec,
}

/// `BackupPolicy.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct PolicySpec {
    /// `spec.schedule`.
    pub schedule: Field<String>,
    /// `spec.jobConfig`.
    pub job_config: Field<JobConfig>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct JobConfig {
    pub bucket_config: Option<BucketConfig>,
    pub env_from: Option<Vec<EnvFrom>>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct BucketConfig {
    #[serde(rename = "bucketName")]
    pub bucket_name: Option<String>,
    #[serde(rename = "endpointURL")]
    pub endpoint_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EnvFrom {
    pub secret_ref: Option<Named>,
}
