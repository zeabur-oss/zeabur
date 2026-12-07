//! MongoDB Controllers for Kubernetes' `mongodbcommunity.mongodb.com/v1` kind, with only the
//! fields Zeabur reads [mck-crd].
//!
//! A field the reading needs is required, so an object without it does not read. The test checks
//! the type against the CRD of the release the module follows
//! (`fixtures/crds/mongodb-kubernetes.yaml`).
//!
//! [mck-crd]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/config/crd/bases/mongodbcommunity.mongodb.com_mongodbcommunity.yaml

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[expect(
    clippy::disallowed_types,
    reason = "shown as the operator stores them, so a quantity keeps its number or string form"
)]
type StoredResources = serde_json::Value;

/// `MongoDBCommunity`: a replica set of `mongod` members.
#[derive(CustomResource, Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "mongodbcommunity.mongodb.com",
    version = "v1",
    kind = "MongoDBCommunity",
    plural = "mongodbcommunity",
    namespaced,
    status = "MongoDBCommunityStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct MongoDBCommunitySpec {
    /// How many members the replica set has.
    #[serde(default)]
    pub members: i64,
    /// The MongoDB version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The users the operator makes; Zeabur connects as the first.
    pub users: Vec<User>,
    /// TLS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<Security>,
    /// `mongod`'s own settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additional_mongod_config: Option<MongodConfig>,
    /// What the operator merges into the StatefulSet it makes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stateful_set: Option<StatefulSetOverride>,
}

/// A user.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct User {
    /// Its name.
    pub name: String,
    /// The database it authenticates against; `admin` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db: Option<String>,
    /// The Secret the operator writes its credentials to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_string_secret_name: Option<String>,
}

/// Security settings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct Security {
    /// TLS between clients and members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
}

/// TLS settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Tls {
    /// Whether connections use it.
    pub enabled: bool,
}

/// `mongod`'s settings, as nested maps or dotted keys: the operator reads both.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct MongodConfig {
    /// The `net` section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<Net>,
    /// The port, as a dotted key.
    #[serde(default, rename = "net.port", skip_serializing_if = "Option::is_none")]
    pub net_port: Option<u16>,
}

/// The `net` section of `mongod`'s settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct Net {
    /// The port `mongod` listens on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// `spec.statefulSet`, merged by the operator into the StatefulSet it makes.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct StatefulSetOverride {
    /// The StatefulSet's spec.
    pub spec: StatefulSetSpec,
}

/// The parts of the StatefulSet Zeabur reads.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatefulSetSpec {
    /// The headless Service's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_name: Option<String>,
    /// The claim templates; `data-volume` holds each member's data.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volume_claim_templates: Vec<ClaimTemplate>,
    /// The members' pods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<PodTemplate>,
}

/// A claim template.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
pub struct ClaimTemplate {
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<ClaimMeta>,
    /// The claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<ClaimSpec>,
}

/// A claim template's name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct ClaimMeta {
    /// The name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The part of a claim Zeabur shows.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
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
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
pub struct ClaimResources {
    /// By resource, such as `storage`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<BTreeMap<String, Quantity>>,
}

/// A pod template.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct PodTemplate {
    /// The pod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<PodSpec>,
}

/// The containers of a pod.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
pub struct PodSpec {
    /// The containers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub containers: Vec<Container>,
}

/// A container.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Container {
    /// Its name.
    pub name: String,
    /// Its resources, shown as they are.
    ///
    /// Edge: shown as the operator stores them, so a quantity keeps its number or string form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<StoredResources>,
}

/// A replica set's status.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct MongoDBCommunityStatus {
    /// Where the operator is.
    pub phase: Phase,
    /// The MongoDB version the members run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// What the operator says of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Where the operator is [mck-controller]. The set may grow.
///
/// [mck-controller]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/mongodb-community-operator/controllers/replica_set_controller.go
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub enum Phase {
    /// Every member has reached its goal.
    Running,
    /// The operator works towards the goal.
    Pending,
    /// It cannot.
    Failed,
    /// Another word, kept as the operator wrote it.
    #[serde(untagged)]
    #[schemars(skip)]
    Other(String),
}
