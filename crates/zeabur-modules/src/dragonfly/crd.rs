//! The Dragonfly Operator's `dragonflydb.io/v1alpha1` kind, with only the fields Zeabur reads
//! [df-api].
//!
//! A field the reading needs is required, so an object without it does not read. The test checks
//! the type against the CRD of the chart release the catalogue installs
//! (`fixtures/crds/dragonfly-operator.yaml`).
//!
//! [df-api]: https://github.com/dragonflydb/dragonfly-operator/blob/v1.7.1/api/v1alpha1/dragonfly_types.go

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::SecretKeySelector;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[expect(
    clippy::disallowed_types,
    reason = "shown as the operator stores them, so a quantity keeps its number or string form"
)]
type StoredResources = serde_json::Value;

/// `Dragonfly`: a Redis-compatible store with its replicas.
#[derive(CustomResource, Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "dragonflydb.io",
    version = "v1alpha1",
    kind = "Dragonfly",
    namespaced,
    status = "DragonflyStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct DragonflySpec {
    /// How many instances it runs, the master included.
    #[serde(default)]
    pub replicas: i64,
    /// The Dragonfly image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// How clients sign in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authentication: Option<Authentication>,
    /// Where it writes its snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
    /// The container's resources, shown as they are.
    ///
    /// Edge: shown as the operator stores them, so a quantity keeps its number or string form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<StoredResources>,
}

/// How clients sign in.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Authentication {
    /// The Secret key with the password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_from_secret: Option<SecretKeySelector>,
}

/// Where Dragonfly writes its snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// The claim the operator makes for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persistent_volume_claim_spec: Option<ClaimSpec>,
}

/// The part of a claim Zeabur shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaimSpec {
    /// Its `StorageClass`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class_name: Option<String>,
    /// How much it asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<ClaimResources>,
}

/// What a claim asks for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct ClaimResources {
    /// By resource, such as `storage`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<BTreeMap<String, IntOrString>>,
}

/// A store's status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct DragonflyStatus {
    /// The operator's word for the store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
}

/// The operator's word for a store. The set may grow.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub enum Phase {
    /// It serves requests.
    Ready,
    /// It had a healthy master and has none.
    NotReady,
    /// The controller is changing its master.
    Configuring,
    /// Its pods are updated to a new version.
    RollingUpdate,
    /// Its resources exist and are not configured yet.
    ResourcesCreated,
    /// Another word, kept as the operator wrote it.
    #[serde(untagged)]
    #[schemars(skip)]
    Other(String),
}
