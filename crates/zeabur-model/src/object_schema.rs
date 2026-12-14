//! The OpenAPI shapes of a whole Kubernetes object, its metadata and its owner references.
//!
//! They name the fields clients read and allow every other field. Only the OpenAPI document uses
//! them; the Rust code holds k8s-openapi's types or the object as JSON.
#![expect(
    clippy::disallowed_types,
    reason = "the other fields of an object have no shape that the schema could name"
)]

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

/// A Kubernetes object: its `apiVersion`, `kind`, `metadata` and the other fields of its kind.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KubeObject {
    /// Its `apiVersion` (`v1`, `apps/v1`).
    pub api_version: String,
    /// Its kind (`Secret`).
    pub kind: String,
    /// Its metadata.
    pub metadata: ObjectMeta,
    /// The fields of its kind, such as `spec` or `data`.
    #[serde(flatten)]
    pub fields: BTreeMap<String, Value>,
}

/// An object's `metadata` [k8s-object-meta]. The fields not named here are allowed as they are.
///
/// [k8s-object-meta]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/object-meta/
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectMeta {
    /// `metadata.name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `metadata.namespace`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// `metadata.uid`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// `metadata.creationTimestamp`, RFC 3339.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creation_timestamp: Option<String>,
    /// `metadata.labels`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<BTreeMap<String, String>>,
    /// `metadata.annotations`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<BTreeMap<String, String>>,
    /// `metadata.ownerReferences`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_references: Option<Vec<OwnerReference>>,
    /// The other metadata fields.
    #[serde(flatten)]
    pub fields: BTreeMap<String, Value>,
}

/// One of `metadata.ownerReferences` [k8s-object-meta].
///
/// [k8s-object-meta]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/object-meta/
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OwnerReference {
    /// The owner's `apiVersion`.
    pub api_version: String,
    /// The owner's kind.
    pub kind: String,
    /// The owner's name.
    pub name: String,
    /// The owner's `metadata.uid`.
    pub uid: String,
    /// The owner is the managing controller.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller: Option<bool>,
    /// The owner cannot be deleted from the key-value store until this reference is removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_owner_deletion: Option<bool>,
}
