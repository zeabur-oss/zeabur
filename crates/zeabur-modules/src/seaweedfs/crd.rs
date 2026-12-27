//! The `SeaweedFS` Operator's `seaweed.seaweedfs.com/v1` kinds, with only the fields Zeabur reads.
//!
//! A field the reading needs is required, so an object without it does not read. The tests check
//! every type against the CRDs of the chart release the catalogue installs
//! (`fixtures/crds/seaweedfs-operator.yaml`).

use std::collections::BTreeMap;

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `Seaweed`: a master, volume servers, a filer and an S3 gateway.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "seaweed.seaweedfs.com",
    version = "v1",
    kind = "Seaweed",
    plural = "seaweeds",
    namespaced,
    status = "SeaweedStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct SeaweedSpec {
    /// The `SeaweedFS` image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The `SeaweedFS` version, when the image does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<Part>,
    /// The volume servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<Volume>,
    /// The filer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filer: Option<Part>,
    /// The S3 gateway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s3: Option<Gateway>,
}

/// The master or the filer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Part {
    /// How many pods it runs.
    pub replicas: i64,
}

/// The volume servers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    /// How many pods they run.
    pub replicas: i64,
    /// The disk each asks for, under `storage`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<BTreeMap<String, Quantity>>,
    /// The `StorageClass` of the disks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class_name: Option<String>,
}

/// The S3 gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Gateway {
    /// How many pods it runs.
    pub replicas: i64,
    /// The port it listens on; 8333 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
    /// The gateway serves only HTTPS.
    #[serde(rename = "httpsOnly", default, skip_serializing_if = "Option::is_none")]
    pub https_only: Option<bool>,
}

/// A `Seaweed`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeaweedStatus {
    /// The generation the operator last handled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// Its conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
    /// The master's pods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<PartStatus>,
    /// The volume servers' pods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<PartStatus>,
    /// The filer's pods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filer: Option<PartStatus>,
    /// The gateway's pods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s3: Option<PartStatus>,
}

/// How many pods a part has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PartStatus {
    /// The pods that exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i64>,
    /// The pods that are ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_replicas: Option<i64>,
}

/// A condition of a `Seaweed` or a `Bucket`.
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

/// A reference to a `Seaweed`: `spec.seaweedRef` of every kind but `Seaweed`, and a `Bucket`'s
/// `spec.clusterRef`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct SeaweedRef {
    /// Its name.
    pub name: String,
    /// Its namespace; the object's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}

/// `Bucket`: an S3 bucket in a `Seaweed`.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "seaweed.seaweedfs.com",
    version = "v1",
    kind = "Bucket",
    plural = "buckets",
    namespaced,
    status = "BucketStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct BucketSpec {
    /// The `Seaweed` it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seaweed_ref: Option<SeaweedRef>,
    /// The deprecated name of `seaweedRef`, which buckets made before the rename keep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_ref: Option<SeaweedRef>,
    /// The S3 bucket name, when it is not the object's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What happens to the contents when the object goes; `Retain` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_policy: Option<ReclaimPolicy>,
    /// The users that may use it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub access: Vec<BucketAccess>,
}

/// A user's access to a bucket.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct BucketAccess {
    /// The IAM user.
    pub user: String,
    /// What it may do: `Read`, `Write`, `List`, `Tagging` or `Admin`.
    pub actions: Vec<String>,
}

/// What happens in `SeaweedFS` to what an object stands for, a bucket and its contents or a key,
/// when the object goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub enum ReclaimPolicy {
    /// It stays.
    Retain,
    /// It goes too.
    Delete,
    /// Another policy.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// A `Bucket`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketStatus {
    /// `Pending`, `Ready`, `Failed` or `Terminating`, shown as the operator writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The S3 bucket name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bucket_name: Option<String>,
    /// What it holds, as last counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// Its conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

/// What a bucket holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// The bytes stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<i64>,
    /// The objects stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_count: Option<i64>,
}

/// `S3Credentials`: an access key of an IAM user, which the operator writes to a Secret.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "seaweed.seaweedfs.com",
    version = "v1",
    kind = "S3Credentials",
    plural = "s3credentials",
    namespaced,
    status = "CredentialsStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct CredentialsSpec {
    /// The `Seaweed` it is for.
    pub seaweed_ref: SeaweedRef,
    /// The IAM user it belongs to.
    pub identity_ref: IdentityRef,
    /// Where the operator writes the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<SecretRef>,
    /// Whether the key stays in `SeaweedFS` when the object goes; `Delete` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_policy: Option<ReclaimPolicy>,
}

/// The IAM user of an `S3Credentials`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct IdentityRef {
    /// Its name.
    pub name: String,
}

/// The Secret of an `S3Credentials`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SecretRef {
    /// Its name; the object's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its namespace; the object's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// The key holding the access key ID; `accessKey` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_key_field: Option<String>,
    /// The key holding the secret; `secretKey` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_key_field: Option<String>,
}

/// An `S3Credentials`' status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CredentialsStatus {
    /// The access key ID, once the operator made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_key: Option<String>,
    /// The IAM user's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_name: Option<String>,
    /// `Pending`, `Ready`, `Failed` or `Terminating`, shown as the operator writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
}

/// `S3Identity`: an IAM user.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "seaweed.seaweedfs.com",
    version = "v1",
    kind = "S3Identity",
    plural = "s3identities",
    namespaced,
    status = "IdentityStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct IdentitySpec {
    /// The `Seaweed` it is for.
    pub seaweed_ref: SeaweedRef,
    /// The IAM name, when it is not the object's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether what it stands for stays in `SeaweedFS` when the object goes; `Delete` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_policy: Option<ReclaimPolicy>,
    /// Its keys do not work while this is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
}

/// An `S3Identity`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct IdentityStatus {
    /// The generation the operator last reconciled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// `Ready` once `observed_generation` is applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The IAM name it was made with, which a change of `spec.name` does not change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_name: Option<String>,
}

/// `S3Policy`: an IAM policy, as statements or as a raw policy document.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "seaweed.seaweedfs.com",
    version = "v1",
    kind = "S3Policy",
    plural = "s3policies",
    namespaced,
    status = "PolicyStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct PolicySpec {
    /// The `Seaweed` it is for.
    pub seaweed_ref: SeaweedRef,
    /// The IAM name, when it is not the object's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The policy as statements; empty when `policyDocument` holds it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statements: Vec<PolicyStatement>,
    /// The policy as a raw AWS policy document, for what statements cannot say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_document: Option<String>,
    /// Whether what it stands for stays in `SeaweedFS` when the object goes; `Delete` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_policy: Option<ReclaimPolicy>,
}

/// An `S3Policy`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PolicyStatus {
    /// The generation the operator last reconciled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// `Ready` once `observed_generation` is applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The IAM name it was made with, which a change of `spec.name` does not change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_name: Option<String>,
}

/// One statement of an `S3Policy`, in the AWS policy shape.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct PolicyStatement {
    /// `Allow` or `Deny`.
    pub effect: PolicyEffect,
    /// S3 actions such as `s3:GetObject`, or `*` and `s3:*`.
    pub actions: Vec<String>,
    /// ARNs, or the operator's shorthand `<bucket>` and `<bucket>/*`, or `*`.
    pub resources: Vec<String>,
}

/// Whether a statement allows or denies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the values say it")]
pub enum PolicyEffect {
    Allow,
    Deny,
}

/// `S3PolicyBinding`: a policy given to users.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "seaweed.seaweedfs.com",
    version = "v1",
    kind = "S3PolicyBinding",
    plural = "s3policybindings",
    namespaced,
    status = "PolicyBindingStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct PolicyBindingSpec {
    /// The `Seaweed` it is for.
    pub seaweed_ref: SeaweedRef,
    /// The policy: an `S3Policy` of the namespace, else an IAM policy by name.
    pub policy_ref: PolicyRef,
    /// The users it is given to, and the buckets whose bucket policy it adds to.
    pub subjects: Vec<Subject>,
    /// Whether what it stands for stays in `SeaweedFS` when the object goes; `Delete` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_policy: Option<ReclaimPolicy>,
}

/// An `S3PolicyBinding`'s status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PolicyBindingStatus {
    /// The generation the operator last reconciled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// `Ready` once `observed_generation` is applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The IAM policy it gave, which a later change of `spec.policyRef` does not change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_name: Option<String>,
    /// The IAM users it gave the policy to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_subjects: Vec<String>,
    /// The buckets whose bucket policy has its statements.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_buckets: Vec<String>,
}

/// The policy of an `S3PolicyBinding`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct PolicyRef {
    /// Its name.
    pub name: String,
}

/// A subject of an `S3PolicyBinding`: an `S3Identity` or a `Bucket` of the namespace, else an IAM
/// user or a bucket by name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Subject {
    /// `S3Identity` when absent.
    #[serde(default)]
    pub kind: SubjectKind,
    /// Its name.
    pub name: String,
}

/// What a [`Subject`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the values say it")]
pub enum SubjectKind {
    #[default]
    S3Identity,
    Bucket,
}

/// A resource quantity: a whole number, which `IntOrString` would limit to 32 bits, or text such
/// as `10Gi`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Quantity {
    /// A whole number of units.
    Number(i64),
    /// Text, such as `10Gi`.
    Text(String),
}
