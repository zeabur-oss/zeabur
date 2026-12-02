//! The fields Zeabur reads of the `SeaweedFS` Operator's `seaweed.seaweedfs.com/v1` kinds, as of
//! the operator's release 0.1.43 (`config/crd/bases` of
//! <https://github.com/seaweedfs/seaweedfs-operator/tree/seaweedfs-operator-0.1.43>).
//!
//! Each field names its upstream CRD path. A newer operator may add fields and enum values, which
//! the views ignore or read as text; a field of another shape is a gap (see
//! [`zeabur_model::ViewGap`]).

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::Deserialize;
use zeabur_model::Field;

/// The operator release the views are of.
pub(super) const OPERATOR: &str = "SeaweedFS Operator 0.1.43";

/// A `Seaweed`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Seaweed {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<SeaweedSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Option<SeaweedStatus>,
}

/// `Seaweed.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SeaweedSpec {
    /// `spec.image`.
    #[serde(default)]
    pub image: Field<String>,
    /// `spec.version`.
    #[serde(default)]
    pub version: Field<String>,
    /// `spec.master`.
    #[serde(default)]
    pub master: Field<Part>,
    /// `spec.volume`.
    #[serde(default)]
    pub volume: Field<Volume>,
    /// `spec.filer`.
    #[serde(default)]
    pub filer: Field<Part>,
    /// `spec.s3`.
    #[serde(default)]
    pub s3: Field<Gateway>,
}

/// `spec.master` and `spec.filer`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Part {
    /// `spec.<part>.replicas`.
    #[serde(default)]
    pub replicas: Field<i64>,
}

/// `spec.volume`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Volume {
    /// `spec.volume.replicas`.
    #[serde(default)]
    pub replicas: Field<i64>,
    /// `spec.volume.requests`.
    #[serde(default)]
    pub requests: Field<BTreeMap<String, IntOrString>>,
    /// `spec.volume.storageClassName`.
    #[serde(default)]
    pub storage_class_name: Field<String>,
}

/// `spec.s3`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Gateway {
    /// `spec.s3.replicas`.
    #[serde(default)]
    pub replicas: Field<i64>,
    /// `spec.s3.port`.
    #[serde(default)]
    pub port: Field<i64>,
}

/// `Seaweed.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SeaweedStatus {
    /// `status.observedGeneration`.
    #[serde(default)]
    pub observed_generation: Field<i64>,
    /// `status.conditions`.
    #[serde(default)]
    pub conditions: Field<Vec<Condition>>,
    /// `status.master`.
    #[serde(default)]
    pub master: Field<PartStatus>,
    /// `status.volume`.
    #[serde(default)]
    pub volume: Field<PartStatus>,
    /// `status.filer`.
    #[serde(default)]
    pub filer: Field<PartStatus>,
    /// `status.s3`.
    #[serde(default)]
    pub s3: Field<PartStatus>,
}

/// An entry of `status.conditions` of a `Seaweed`, a `Bucket` or an `S3Credentials`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Condition {
    /// `status.conditions[].type`.
    #[serde(default, rename = "type")]
    pub kind: Field<String>,
    /// `status.conditions[].status`.
    #[serde(default)]
    pub status: Field<String>,
    /// `status.conditions[].reason`.
    #[serde(default)]
    pub reason: Field<String>,
    /// `status.conditions[].message`.
    #[serde(default)]
    pub message: Field<String>,
}

/// `status.master`, `status.volume`, `status.filer` and `status.s3`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PartStatus {
    /// `status.<part>.replicas`.
    #[serde(default)]
    pub replicas: Field<i64>,
    /// `status.<part>.readyReplicas`.
    #[serde(default)]
    pub ready_replicas: Field<i64>,
}

/// A reference to a `Seaweed`: `spec.seaweedRef` of a `Bucket`, `S3Credentials`, `S3Identity`,
/// `S3Policy` or `S3PolicyBinding`, and `spec.clusterRef` of a `Bucket`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct SeaweedRef {
    /// `.name`.
    #[serde(default)]
    pub name: Field<String>,
    /// `.namespace`.
    #[serde(default)]
    pub namespace: Field<String>,
}

/// A `S3Identity`, `S3Policy` or `S3PolicyBinding`: only the `Seaweed` it is for is read.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Referring {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<ReferringSpec>,
}

/// `spec` of a [`Referring`].
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReferringSpec {
    /// `spec.seaweedRef`.
    #[serde(default)]
    pub seaweed_ref: Field<SeaweedRef>,
}

/// A `Bucket`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Bucket {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<BucketSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Option<BucketStatus>,
}

/// `Bucket.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BucketSpec {
    /// `spec.seaweedRef`.
    #[serde(default)]
    pub seaweed_ref: Field<SeaweedRef>,
    /// `spec.clusterRef`, the deprecated alias of `seaweedRef`.
    #[serde(default)]
    pub cluster_ref: Field<SeaweedRef>,
    /// `spec.name`.
    #[serde(default)]
    pub name: Field<String>,
    /// `spec.reclaimPolicy`.
    #[serde(default)]
    pub reclaim_policy: Field<String>,
}

/// `Bucket.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BucketStatus {
    /// `status.phase`.
    #[serde(default)]
    pub phase: Field<String>,
    /// `status.bucketName`.
    #[serde(default)]
    pub bucket_name: Field<String>,
    /// `status.usage`.
    #[serde(default)]
    pub usage: Field<Usage>,
    /// `status.conditions`.
    #[serde(default)]
    pub conditions: Field<Vec<Condition>>,
}

/// `Bucket.status.usage`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Usage {
    /// `status.usage.sizeBytes`.
    #[serde(default)]
    pub size_bytes: Field<i64>,
    /// `status.usage.objectCount`.
    #[serde(default)]
    pub object_count: Field<i64>,
}

/// An `S3Credentials`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Credentials {
    /// `spec`.
    #[serde(default)]
    pub spec: Option<CredentialsSpec>,
    /// `status`.
    #[serde(default)]
    pub status: Option<CredentialsStatus>,
}

/// `S3Credentials.spec`.
#[derive(Debug, Default, Deserialize)]
#[expect(clippy::struct_field_names, reason = "the CRD's own names")]
#[serde(rename_all = "camelCase")]
pub(super) struct CredentialsSpec {
    /// `spec.seaweedRef`.
    #[serde(default)]
    pub seaweed_ref: Field<SeaweedRef>,
    /// `spec.identityRef`.
    #[serde(default)]
    pub identity_ref: Field<IdentityRef>,
    /// `spec.secretRef`.
    #[serde(default)]
    pub secret_ref: Field<SecretRef>,
}

/// `spec.identityRef`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct IdentityRef {
    /// `spec.identityRef.name`.
    #[serde(default)]
    pub name: Field<String>,
}

/// `spec.secretRef`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SecretRef {
    /// `spec.secretRef.name`.
    #[serde(default)]
    pub name: Field<String>,
    /// `spec.secretRef.accessKeyField`.
    #[serde(default)]
    pub access_key_field: Field<String>,
    /// `spec.secretRef.secretKeyField`.
    #[serde(default)]
    pub secret_key_field: Field<String>,
}

/// `S3Credentials.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CredentialsStatus {
    /// `status.accessKey`.
    #[serde(default)]
    pub access_key: Field<String>,
    /// `status.identityName`.
    #[serde(default)]
    pub identity_name: Field<String>,
    /// `status.phase`.
    #[serde(default)]
    pub phase: Field<String>,
}
