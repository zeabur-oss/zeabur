//! The cluster's list of S3 destinations: buckets that administrators register once, so that
//! backup forms can offer them instead of asking for the endpoint and the keys each time.
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/s3-destinations` | the destinations, without their keys, and what the person may do with them |
//! | `POST /api/v1/cluster/s3-destinations/plan` | what saving or removing a destination writes, and a token; writes nothing |
//! | `POST /api/v1/cluster/s3-destinations/apply` | carries out that plan by its token |
//!
//! A destination is two objects named after it in the namespace [`NAMESPACE`], both labelled
//! [`LABEL`]: a ConfigMap with the endpoint, the bucket, the region, the folder and the CA
//! certificates of a store whose certificate a private CA signs, and a Secret
//! with the keys (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`). Everything is read and written as
//! the person, so RBAC in that namespace decides who may register a destination and who may use
//! its keys. Zeabur's chart lets everyone signed in read the ConfigMaps there, and nobody the
//! Secrets.
//!
//! The list is only a picker. A backup never reads a destination: a plan copies the keys into a
//! Secret of the backup's own namespace (`open` and `keys`), labels that Secret with [`LABEL`] and
//! the destination's name, and names the keys that hold them in the annotation [`KEYS`]. Backups
//! keep running when Zeabur or the list is removed.
//!
//! A plan that changes a destination's keys finds the copies with one list of Secrets in every
//! namespace by that label, and updates each copy in a namespace where the person may patch
//! Secrets. It names the other copies, and says when the person may not list Secrets in every
//! namespace, so copies were not looked for.
//!
//! The plan token is sealed, so the keys a person types travel in it unreadable. It binds the
//! person, the request and the `resourceVersion` of every object the plan reads. Apply reads
//! them again, refuses when one moved, dry-runs every write, then writes. A plan's YAML never
//! holds a key.

use std::collections::BTreeMap;

use axum::extract::State;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::dns::is_dns_label;
use zeabur_core::problem::{Denied, Kind, MEDIA_TYPE as PROBLEM, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, Secret};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{
    Cluster, ClusterExt as _, DynamicObject, ObjectTarget, Preconditions, ResourceRef, WriteBody,
    WriteRequest,
};
use zeabur_model::Origin;
use zeabur_model::kernel::s3::{is_bucket_name, is_ca_bundle};
use zeabur_modules::velero::cluster as v;
use zeabur_plan::{Change, CopyS3KeysChange, DataEdit, DataKind, PlanRequest};

use crate::error::{ApiError, get_read, list_read, read_problem, to_json};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::plan_token::{self as token, TokenError};
use crate::projects::namespace::Permission;
use crate::projects::writes::token_problem;
use crate::views::UnreadableView;

/// The namespace the destinations are kept in.
pub const NAMESPACE: &str = "zeabur-s3-destinations";
/// The label of a destination's objects, and the annotation of a Secret its keys were copied
/// into; the value is the destination's name.
pub const LABEL: &str = "zeabur.com/s3-destination";
/// The annotation of a copy that names the keys holding the access key ID and the secret access
/// key, `ID,SECRET`; one key holds an AWS shared credentials file.
pub const KEYS: &str = "zeabur.com/s3-destination-keys";
const ACCESS_KEY_ID: &str = "AWS_ACCESS_KEY_ID";
const SECRET_ACCESS_KEY: &str = "AWS_SECRET_ACCESS_KEY";
const PREFIX: &str = "s3d1.";
const CA_CERT: &str = "caCert";
const HIDDEN: &str = "(hidden)";

/// The cluster's S3 destinations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct S3Destinations {
    /// The namespace they are kept in.
    pub namespace: String,
    /// The destinations, by name.
    pub items: Vec<S3Destination>,
    /// Whether the person may add, change and remove destinations.
    pub can_change: Permission,
    /// Whether the person may read the keys, which copying them into a project needs.
    pub can_use_keys: Permission,
    /// What could not be read.
    pub unreadable: Vec<UnreadableView>,
}

/// One S3 destination, without its keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct S3Destination {
    /// Its name.
    pub name: String,
    /// The S3-compatible endpoint, `https://…`.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The region; empty when the service takes any.
    pub region: String,
    /// A folder in the bucket that backups go under; empty for the bucket's root.
    pub prefix: String,
    /// The CA certificates, in PEM, that the store's certificate chains to; empty to trust the
    /// system's.
    pub ca_cert: String,
    /// The ConfigMap.
    pub origin: Origin,
}

/// A destination's fields, and its keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct S3DestinationFields {
    /// Its name: lower-case letters, digits and `-`, at most 63.
    #[schema(max_length = 63, pattern = "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$")]
    pub name: String,
    /// The S3-compatible endpoint, `https://…`.
    pub endpoint: String,
    /// The bucket.
    #[schema(pattern = "^[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]$")]
    pub bucket: String,
    /// The region.
    #[serde(default)]
    pub region: String,
    /// A folder in the bucket.
    #[serde(default)]
    pub prefix: String,
    /// The CA certificates in PEM that the store's certificate chains to, such as a self-hosted
    /// `MinIO`'s own CA; empty to trust the system's.
    #[serde(default)]
    #[schema(max_length = 65536)]
    pub ca_cert: String,
    /// The access key ID; empty with the secret to keep the keys the destination has.
    #[serde(default)]
    pub access_key_id: String,
    /// The secret access key.
    #[serde(default)]
    pub secret_access_key: String,
}

/// What to plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum S3DestinationsPlanRequest {
    /// Add a destination, or change one.
    Save(S3DestinationFields),
    /// Remove a destination. Secrets its keys were copied into stay.
    Remove {
        /// The destination.
        name: String,
    },
}

/// What a write does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum S3DestinationWriteAction {
    /// Creates the object.
    Create,
    /// Changes it.
    Patch,
    /// Deletes it.
    Delete,
}

/// One object a plan writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct S3DestinationWrite {
    /// What it does.
    pub action: S3DestinationWriteAction,
    /// The object's kind.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its namespace; empty for a Namespace.
    pub namespace: String,
    /// Whether it is a copy of a destination's keys in another namespace.
    pub copy: bool,
    /// The object as it is, YAML; absent for a creation and for a Secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_yaml: Option<String>,
    /// The object as it will be, YAML, a Secret's values hidden; absent for a deletion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_yaml: Option<String>,
}

/// A plan, and the token that applies it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct S3DestinationsPlan {
    /// Send this to `apply` to carry out exactly this plan.
    pub token: String,
    /// When the token stops working.
    pub expires_at: Timestamp,
    /// The writes, in order; empty when nothing changes.
    pub writes: Vec<S3DestinationWrite>,
    /// Copies of the keys that the plan leaves with the old keys.
    pub kept_copies: Vec<KeptCopy>,
    /// The person may not list Secrets in every namespace, so the plan did not look for copies.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copies_unknown: bool,
}

/// A copy of a destination's keys that a plan does not update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeptCopy {
    /// The Secret's namespace.
    pub namespace: String,
    /// The Secret.
    pub name: String,
    /// Why.
    pub reason: CopyKept,
}

/// Why a plan does not update a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CopyKept {
    /// The person may not patch Secrets in its namespace.
    Denied,
    /// Its annotation [`KEYS`] is missing, so the keys that hold the copy are not known.
    UnknownKeys,
}

/// The token of a plan to apply.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct S3DestinationsApply {
    /// The token `plan` returned.
    pub token: String,
}

/// What an apply wrote.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct S3DestinationsApplied {
    /// The objects written, `Kind/name`.
    pub written: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Claims {
    person: String,
    groups: Vec<String>,
    request: S3DestinationsPlanRequest,
    versions: BTreeMap<String, String>,
    expires_at: i64,
}

fn resource(kind: &str) -> ResourceRef {
    match kind {
        "Secret" => ResourceRef::new("", "v1", "secrets", "Secret"),
        "Namespace" => ResourceRef::new("", "v1", "namespaces", "Namespace"),
        _ => ResourceRef::new("", "v1", "configmaps", "ConfigMap"),
    }
}

fn invalid(detail: &str) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

fn right(verb: &str, plural: &str, name: Option<&str>) -> Denied {
    Denied {
        verb: verb.to_owned(),
        group: String::new(),
        resource: plural.to_owned(),
        name: name.map(str::to_owned),
        namespace: Some(NAMESPACE.to_owned()),
    }
}

async fn permission(cluster: &dyn Cluster, verb: &str, plural: &str) -> Permission {
    match cluster.review_access(&right(verb, plural, None)).await {
        Ok(true) => Permission::Allowed,
        Ok(false) => Permission::Denied,
        Err(_) => Permission::Unknown,
    }
}

fn text(object: &DynamicObject, key: &str) -> String {
    object
        .data
        .pointer(&format!("/data/{key}"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn labelled(meta: &ObjectMeta) -> bool {
    meta.labels.as_ref().is_some_and(|l| l.contains_key(LABEL))
}

fn destination(object: &DynamicObject) -> Option<S3Destination> {
    if !labelled(&object.metadata) {
        return None;
    }
    let name = object.metadata.name.clone()?;
    Some(S3Destination {
        endpoint: text(object, "endpoint"),
        bucket: text(object, "bucket"),
        region: text(object, "region"),
        prefix: text(object, "prefix"),
        ca_cert: text(object, CA_CERT),
        origin: Origin::complete("v1", "ConfigMap", Some(NAMESPACE), &name),
        name,
    })
}

/// The destinations, without their keys, and what the person may do with them. Readable by
/// everyone signed in where Zeabur's chart is installed.
#[utoipa::path(get, path = "/api/v1/cluster/s3-destinations", tag = "cluster",
    operation_id = "getS3Destinations",
    responses((status = 200, body = S3Destinations),
              (status = 401, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn get(Person(cluster): Person) -> Result<Json<S3Destinations>, ApiError> {
    let cluster = cluster.as_ref();
    let mut unreadable = Vec::new();
    let mut items = match cluster
        .list_kind(&resource("ConfigMap"), Some(NAMESPACE))
        .await
    {
        Ok(objects) => objects.iter().filter_map(destination).collect(),
        Err(error) => {
            let refusal = error
                .into_unreadable("configmaps")
                .map_err(|e| ApiError::from(e.into_problem("the S3 destinations")))?;
            unreadable.push(refusal.into());
            Vec::new()
        }
    };
    items.sort_by(|a: &S3Destination, b| a.name.cmp(&b.name));
    let can_change = permission(cluster, "create", "configmaps")
        .await
        .and(permission(cluster, "create", "secrets").await);
    Ok(Json(S3Destinations {
        namespace: NAMESPACE.to_owned(),
        items,
        can_change,
        can_use_keys: permission(cluster, "get", "secrets").await,
        unreadable,
    }))
}

/// The keys of destination `name`, read as the person: the access key ID and the secret access
/// key.
///
/// # Errors
///
/// `403` naming the read when the person may not read the destination's Secret, `404` when it
/// does not exist, `422` when it holds no keys.
pub(crate) async fn keys(cluster: &dyn Cluster, name: &str) -> Result<(String, String), ApiError> {
    let values = cluster.reveal_secret(NAMESPACE, name).await.map_err(|e| {
        read_problem(
            e,
            &format!("the keys of S3 destination {name}"),
            get_read("", "secrets", Some(NAMESPACE), name),
        )
    })?;
    let key = |key: &str| {
        values
            .get(key)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    key(ACCESS_KEY_ID)
        .zip(key(SECRET_ACCESS_KEY))
        .ok_or_else(|| {
            invalid(&format!(
                "S3 destination {name} has no keys. Add them on the cluster's Backups page."
            ))
        })
}

/// The CA certificates of destination `name`, read as the person, empty when it trusts the
/// system's, and the resource version of the ConfigMap that holds them.
///
/// # Errors
///
/// `403` naming the read when the person may not read the destination, `404` when it does not
/// exist.
pub(crate) async fn ca_cert(
    cluster: &dyn Cluster,
    name: &str,
) -> Result<(String, String), ApiError> {
    let found = cluster
        .find_object(&resource("ConfigMap"), Some(NAMESPACE), name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("S3 destination {name}"),
                get_read("", "configmaps", Some(NAMESPACE), name),
            )
        })?;
    let object = found.filter(|o| labelled(&o.metadata)).ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("There is no S3 destination named {name}."),
        ))
    })?;
    let version = object.metadata.resource_version.clone().unwrap_or_default();
    Ok((text(&object, CA_CERT), version))
}

/// The destination a Secret's keys were copied from, by its label.
pub(crate) fn copied_from(meta: &ObjectMeta) -> Option<String> {
    meta.labels.as_ref()?.get(LABEL).cloned()
}

/// Marks `object`, a Secret to create, as a copy of `destination` with the keys in `keys`.
pub(crate) fn mark(object: &mut Value, destination: &str, keys: &str) {
    set(
        object,
        &["metadata", "labels", LABEL],
        destination.to_owned(),
    );
    set(object, &["metadata", "annotations", KEYS], keys.to_owned());
}

/// The JSON Patch operations that mark the Secret `existing` as a copy of `destination` with the
/// keys in `keys`, or remove the marks when `destination` is `None`.
pub(crate) fn mark_ops(existing: &Value, destination: Option<&str>, keys: &str) -> Vec<Value> {
    let mut ops = Vec::new();
    for (field, key, value) in [
        ("labels", LABEL, destination),
        ("annotations", KEYS, destination.map(|_| keys)),
    ] {
        let mut map = existing
            .pointer(&format!("/metadata/{field}"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let before = map.clone();
        match value {
            Some(value) => {
                map.insert(key.to_owned(), Value::String(value.to_owned()));
            }
            None => {
                map.remove(key);
            }
        }
        if map != before {
            ops.push(json!({"op": "add", "path": format!("/metadata/{field}"), "value": map}));
        }
    }
    ops
}

/// `request` with each `copyS3Keys` change opened into the write of its Secret in `namespace`,
/// with the destination's keys read as the person; the request as it is when it has none.
///
/// # Errors
///
/// What [`keys`] refuses, `422` for an object that is not a Secret, and the problem of reading
/// the Secret.
pub(crate) async fn open(
    cluster: &dyn Cluster,
    namespace: &str,
    request: PlanRequest,
) -> Result<PlanRequest, ApiError> {
    let mut changes = Vec::with_capacity(request.changes.len());
    for change in request.changes {
        changes.push(match change {
            Change::CopyS3Keys(copy) => match copy_into(cluster, namespace, copy).await? {
                Some(change) => change,
                None => continue,
            },
            Change::Data {
                kind: DataKind::Secret,
                name,
                changes: edits,
            } => detach(cluster, namespace, name, edits).await?,
            other @ (Change::Env { .. }
            | Change::Data { .. }
            | Change::AddDomain { .. }
            | Change::RenameDomain { .. }
            | Change::RemoveDomain { .. }
            | Change::Redirect(_)
            | Change::BasicAuth(_)
            | Change::ErrorPageHtml(_)
            | Change::PageServer(_)
            | Change::Template(_)
            | Change::ErrorPages(_)
            | Change::IpAllow(_)
            | Change::EgressLimit(_)
            | Change::Maintenance(_)
            | Change::Certificate(_)
            | Change::EnvImport(_)
            | Change::PublicPort(_)
            | Change::Restart { .. }
            | Change::Rollback { .. }
            | Change::ExpandVolume { .. }
            | Change::LabelVolume(_)
            | Change::AddVolume { .. }
            | Change::EditMount { .. }
            | Change::RemoveVolume { .. }
            | Change::SwapClaim { .. }
            | Change::Probe { .. }
            | Change::Port { .. }
            | Change::ConfigReload { .. }
            | Change::Image { .. }
            | Change::Rebuild { .. }
            | Change::UploadToken { .. }
            | Change::ArchiveDigest { .. }
            | Change::BuildOptions(_)
            | Change::AutoUpdate { .. }
            | Change::Group { .. }
            | Change::Scale { .. }
            | Change::Resources { .. }
            | Change::SecurityProfile { .. }
            | Change::Edit { .. }
            | Change::Create { .. }
            | Change::CreateBuiltService(_)
            | Change::SetBuild(_)
            | Change::RemoveBuild { .. }
            | Change::CreateImageService(_)
            | Change::Delete { .. }
            | Change::Adopt
            | Change::Unadopt
            | Change::DeleteProject
            | Change::ForceDeleteProject
            | Change::CreateProject { .. }
            | Change::Details { .. }
            | Change::BuildLimits { .. }
            | Change::ScheduleTask { .. }
            | Change::RunTask { .. }
            | Change::EditTask { .. }
            | Change::DebugContainer { .. }
            | Change::ClusterTools) => other,
        });
    }
    Ok(PlanRequest { changes })
}

/// Sets the string at `path` in `object`, making the maps on the way; a field on the way that is
/// not a map is replaced.
pub(crate) fn set(object: &mut Value, path: &[&str], value: String) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut at = object;
    for key in parents {
        if !at.get(*key).is_some_and(Value::is_object)
            && let Some(map) = at.as_object_mut()
        {
            map.insert((*key).to_owned(), json!({}));
        }
        let Some(next) = at.get_mut(*key) else {
            return;
        };
        at = next;
    }
    if let Some(map) = at.as_object_mut() {
        map.insert((*last).to_owned(), Value::String(value));
    }
}

/// The Secret `name` as read, with its keys' values in `data`; `None` when it does not exist.
async fn read_with_data(
    cluster: &dyn Cluster,
    namespace: &str,
    name: &str,
) -> Result<Option<Value>, ApiError> {
    let denied = |e| {
        read_problem(
            e,
            &format!("Secret {name} in {namespace}"),
            get_read("", "secrets", Some(namespace), name),
        )
    };
    let Some(existing) = cluster
        .find_object(&resource("Secret"), Some(namespace), name)
        .await
        .map_err(denied)?
    else {
        return Ok(None);
    };
    let mut edited = serde_json::to_value(&existing).map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("Zeabur could not read Secret {name}: {e}"),
        ))
    })?;
    let values = cluster
        .reveal_secret(namespace, name)
        .await
        .map_err(denied)?;
    let mut data = serde_json::Map::new();
    data.extend(
        values
            .into_iter()
            .map(|(key, bytes)| (key, Value::String(BASE64.encode(bytes)))),
    );
    if let Some(map) = edited.as_object_mut() {
        map.insert("data".to_owned(), Value::Object(data));
    }
    Ok(Some(edited))
}

fn secret_edit(name: String, edited: &Value) -> Change {
    Change::Edit {
        resource: zeabur_plan::ResourceRef {
            group: String::new(),
            version: "v1".to_owned(),
            resource: "secrets".to_owned(),
        },
        name,
        yaml: edited.to_string(),
        spec_only: false,
    }
}

/// The `create` of the Secret, or, when it exists, an `edit` that sets the copied keys and the
/// marks and keeps its other keys as read. The edit compares the Secret as read, values included,
/// so only the copied keys and the marks are written. `None` when the Secret already is that
/// copy, so the request has nothing to write for it.
async fn copy_into(
    cluster: &dyn Cluster,
    namespace: &str,
    copy: CopyS3KeysChange,
) -> Result<Option<Change>, ApiError> {
    let name = copy
        .object
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let existing = read_with_data(cluster, namespace, &name).await?;
    let object = copied(cluster, copy).await?;
    let Some(mut edited) = existing else {
        return Ok(Some(Change::Create { object, yaml: None }));
    };
    let before = edited.clone();
    for field in ["labels", "annotations"] {
        let marks = object
            .pointer(&format!("/metadata/{field}"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (key, value) in marks {
            if let Some(value) = value.as_str() {
                set(&mut edited, &["metadata", field, &key], value.to_owned());
            }
        }
    }
    if let Some(keys) = object.get("stringData").and_then(Value::as_object) {
        for (key, value) in keys {
            if let Some(value) = value.as_str() {
                set(&mut edited, &["data", key], BASE64.encode(value));
            }
        }
    }
    if edited == before {
        return Ok(None);
    }
    Ok(Some(secret_edit(name, &edited)))
}

/// A change of keys of the Secret `name`. When the Secret is a copy of a destination and the
/// change sets or removes the copied keys, the keys are the person's own from now on: an `edit`
/// that applies the change and drops the marks, so a later rotation leaves them. Any other change
/// stays as it is. The marks come from a metadata-only `list`, so a key change of a Secret the
/// person may not `get` still needs no `get`; only a copied key reads the Secret.
async fn detach(
    cluster: &dyn Cluster,
    namespace: &str,
    name: String,
    edits: Vec<DataEdit>,
) -> Result<Change, ApiError> {
    let unchanged = |name, edits| Change::Data {
        kind: DataKind::Secret,
        name,
        changes: edits,
    };
    let listed = cluster
        .list_metadata(&resource("Secret"), Some(namespace))
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("the Secrets in {namespace}"),
                list_read("", "secrets", Some(namespace)),
            )
        })?
        .unwrap_or_default();
    let Some(found) = listed
        .into_iter()
        .find(|m| m.name.as_deref() == Some(name.as_str()))
    else {
        return Ok(unchanged(name, edits));
    };
    let marked = found.labels.is_some_and(|l| l.contains_key(LABEL));
    let keys = found
        .annotations
        .and_then(|mut a| a.remove(KEYS))
        .unwrap_or_default();
    let copied: Vec<&str> = keys.split(',').collect();
    if !marked || !edits.iter().any(|e| copied.contains(&e.key.as_str())) {
        return Ok(unchanged(name, edits));
    }
    let Some(mut edited) = read_with_data(cluster, namespace, &name).await? else {
        return Ok(unchanged(name, edits));
    };
    for edit in &edits {
        match edit.op.as_str() {
            "set" => set(
                &mut edited,
                &["data", &edit.key],
                BASE64.encode(edit.value.as_deref().unwrap_or_default()),
            ),
            "remove" => {
                if let Some(data) = edited.pointer_mut("/data").and_then(Value::as_object_mut) {
                    data.remove(&edit.key);
                }
            }
            _ => return Ok(unchanged(name, edits)),
        }
    }
    for (field, key) in [("labels", LABEL), ("annotations", KEYS)] {
        if let Some(map) = edited
            .pointer_mut(&format!("/metadata/{field}"))
            .and_then(Value::as_object_mut)
        {
            map.remove(key);
        }
    }
    Ok(secret_edit(name, &edited))
}

async fn copied(cluster: &dyn Cluster, copy: CopyS3KeysChange) -> Result<Value, ApiError> {
    let CopyS3KeysChange {
        destination,
        mut object,
        access_key_id,
        secret_access_key,
    } = copy;
    if object.get("kind").and_then(Value::as_str) != Some("Secret") {
        return Err(invalid("The keys of an S3 destination go into a Secret."));
    }
    let (access, secret) = keys(cluster, &destination).await?;
    mark(
        &mut object,
        &destination,
        &format!("{access_key_id},{secret_access_key}"),
    );
    set(&mut object, &["stringData", &access_key_id], access);
    set(&mut object, &["stringData", &secret_access_key], secret);
    Ok(object)
}

/// What is wrong with `fields`, in words for the person.
fn fields_problem(fields: &S3DestinationFields) -> Option<&'static str> {
    let endpoint = fields.endpoint.trim();
    let host = endpoint
        .strip_prefix("https://")
        .or_else(|| endpoint.strip_prefix("http://"));
    if !is_dns_label(&fields.name) {
        Some(
            "A name has lower-case letters, digits and -, at most 63, and starts with a letter or digit.",
        )
    } else if host.is_none_or(|h| h.is_empty() || h.contains(char::is_whitespace)) {
        Some("The endpoint starts with https:// or http://.")
    } else if !is_bucket_name(fields.bucket.trim()) {
        Some("A bucket name has 3 to 63 lower-case letters, digits, dots and -.")
    } else if fields.prefix.contains("..") || fields.prefix.contains(char::is_whitespace) {
        Some("A folder has no spaces and no ..")
    } else if !fields.ca_cert.trim().is_empty() && !is_ca_bundle(&fields.ca_cert) {
        Some(CA_PROBLEM)
    } else {
        None
    }
}

/// Why a CA bundle is refused, in words for the person.
pub(crate) const CA_PROBLEM: &str = "A CA certificate is one or more PEM blocks that start with \
     -----BEGIN CERTIFICATE-----, 64 KiB at most.";

fn meta(name: &str) -> ObjectMeta {
    ObjectMeta {
        name: Some(name.to_owned()),
        namespace: Some(NAMESPACE.to_owned()),
        labels: Some(BTreeMap::from([(LABEL.to_owned(), name.to_owned())])),
        ..ObjectMeta::default()
    }
}

fn config_map(fields: &S3DestinationFields) -> ConfigMap {
    let mut data = BTreeMap::from([
        ("endpoint", fields.endpoint.trim().trim_end_matches('/')),
        ("bucket", fields.bucket.trim()),
    ]);
    let region = fields.region.trim();
    let prefix = fields.prefix.trim().trim_matches('/');
    let ca_cert = fields.ca_cert.trim();
    if !region.is_empty() {
        data.insert("region", region);
    }
    if !prefix.is_empty() {
        data.insert("prefix", prefix);
    }
    if !ca_cert.is_empty() {
        data.insert(CA_CERT, ca_cert);
    }
    ConfigMap {
        metadata: meta(&fields.name),
        data: Some(
            data.into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        ),
        ..ConfigMap::default()
    }
}

fn secret(name: &str, access: &str, secret: &str) -> Secret {
    Secret {
        metadata: meta(name),
        type_: Some("Opaque".to_owned()),
        string_data: Some(BTreeMap::from([
            (ACCESS_KEY_ID.to_owned(), access.to_owned()),
            (SECRET_ACCESS_KEY.to_owned(), secret.to_owned()),
        ])),
        ..Secret::default()
    }
}

struct Planned {
    target: ObjectTarget,
    body: WriteBody,
    action: S3DestinationWriteAction,
    before: Option<Value>,
    shown: Option<Value>,
}

fn target(kind: &str, namespace: &str, name: &str) -> ObjectTarget {
    ObjectTarget {
        api_version: "v1".to_owned(),
        kind: kind.to_owned(),
        plural: resource(kind).resource,
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    }
}

fn own(kind: &str, name: &str) -> ObjectTarget {
    target(kind, if kind == "Namespace" { "" } else { NAMESPACE }, name)
}

fn version(object: Option<&Value>) -> String {
    object
        .and_then(|o| o.pointer("/metadata/resourceVersion"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn create(kind: &str, name: &str, body: Value, shown: Value) -> Planned {
    Planned {
        target: own(kind, name),
        body: WriteBody::Create(body),
        action: S3DestinationWriteAction::Create,
        before: None,
        shown: Some(shown),
    }
}

fn patch(kind: &str, before: &Value, path: &str, value: &Value, shown: Value) -> Planned {
    let name = before
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Planned {
        target: own(kind, name),
        body: WriteBody::JsonPatch(json!([
            {"op": "test", "path": "/metadata/resourceVersion", "value": version(Some(before))},
            {"op": "add", "path": path, "value": value},
        ])),
        action: S3DestinationWriteAction::Patch,
        before: (kind != "Secret").then(|| before.clone()),
        shown: Some(shown),
    }
}

fn delete(kind: &str, before: &Value) -> Planned {
    let field = |pointer: &str| {
        before
            .pointer(pointer)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    Planned {
        target: own(kind, &field("/metadata/name").unwrap_or_default()),
        body: WriteBody::Delete(Preconditions {
            uid: field("/metadata/uid"),
            resource_version: field("/metadata/resourceVersion"),
            grace_period_seconds: None,
            foreground: false,
        }),
        action: S3DestinationWriteAction::Delete,
        before: (kind != "Secret").then(|| before.clone()),
        shown: None,
    }
}

/// A copy of a destination's keys in another namespace.
struct Copy {
    namespace: String,
    name: String,
    version: String,
    /// The annotation [`KEYS`].
    keys: Option<String>,
    /// The person may patch Secrets in its namespace.
    writable: bool,
}

/// The copies of a destination's keys; `None` when the person may not list Secrets in every
/// namespace.
async fn copies(cluster: &dyn Cluster, name: &str) -> Result<Option<Vec<Copy>>, ApiError> {
    let found = match cluster
        .list_labelled(&resource("Secret"), None, LABEL, name)
        .await
    {
        Ok(found) => found,
        Err(error) if error.is_refused() => return Ok(None),
        Err(error) => {
            return Err(read_problem(
                error,
                &format!("the copies of S3 destination {name}"),
                list_read("", "secrets", None),
            ));
        }
    };
    let mut writable = BTreeMap::new();
    let mut out = Vec::new();
    for meta in found {
        let (Some(namespace), Some(secret)) = (meta.namespace, meta.name) else {
            continue;
        };
        if namespace == NAMESPACE {
            continue;
        }
        if !writable.contains_key(&namespace) {
            let review = Denied {
                verb: "patch".to_owned(),
                group: String::new(),
                resource: "secrets".to_owned(),
                name: None,
                namespace: Some(namespace.clone()),
            };
            let allowed = matches!(cluster.review_access(&review).await, Ok(true));
            writable.insert(namespace.clone(), allowed);
        }
        out.push(Copy {
            writable: writable.get(&namespace).copied().unwrap_or(false),
            keys: meta.annotations.and_then(|mut a| a.remove(KEYS)),
            version: meta.resource_version.unwrap_or_default(),
            namespace,
            name: secret,
        });
    }
    Ok(Some(out))
}

/// The write that puts the keys into `copy`, or why there is none.
fn rotate(copy: &Copy, access: &str, key: &str) -> Result<Planned, CopyKept> {
    if !copy.writable {
        return Err(CopyKept::Denied);
    }
    let names: Vec<&str> = copy
        .keys
        .as_deref()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    let (data, shown) = match names.as_slice() {
        [file] => (
            json!({*file: v::credentials_file(access, key)}),
            BTreeMap::from([((*file).to_owned(), HIDDEN.to_owned())]),
        ),
        [id, secret] => (
            json!({*id: access, *secret: key}),
            BTreeMap::from([
                ((*id).to_owned(), HIDDEN.to_owned()),
                ((*secret).to_owned(), HIDDEN.to_owned()),
            ]),
        ),
        _ => return Err(CopyKept::UnknownKeys),
    };
    Ok(Planned {
        target: target("Secret", &copy.namespace, &copy.name),
        body: WriteBody::JsonPatch(json!([
            {"op": "test", "path": "/metadata/resourceVersion", "value": copy.version},
            {"op": "add", "path": "/stringData", "value": data},
        ])),
        action: S3DestinationWriteAction::Patch,
        before: None,
        shown: serde_json::to_value(Secret {
            metadata: ObjectMeta {
                name: Some(copy.name.clone()),
                namespace: Some(copy.namespace.clone()),
                ..ObjectMeta::default()
            },
            string_data: Some(shown),
            ..Secret::default()
        })
        .ok(),
    })
}

/// What a plan reads: the namespace, and the destination's ConfigMap and Secret.
struct Current {
    namespace: Option<Value>,
    config_map: Option<Value>,
    secret: Option<Value>,
}

impl Current {
    async fn read(cluster: &dyn Cluster, name: &str) -> Result<Self, ApiError> {
        let find = async |kind: &str, namespace: Option<&str>, object: &str| {
            let resource = resource(kind);
            cluster
                .find_object(&resource, namespace, object)
                .await
                .map_err(|e| {
                    read_problem(
                        e,
                        &format!("{kind} {object}"),
                        get_read("", &resource.resource, namespace, object),
                    )
                })?
                .map(|o| serde_json::to_value(o).unwrap_or_default())
                .map_or(Ok(None), |v| Ok::<_, ApiError>(Some(v)))
        };
        Ok(Self {
            namespace: find("Namespace", None, NAMESPACE).await?,
            config_map: find("ConfigMap", Some(NAMESPACE), name).await?,
            secret: find("Secret", Some(NAMESPACE), name).await?,
        })
    }

    fn versions(&self) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("Namespace".to_owned(), version(self.namespace.as_ref())),
            ("ConfigMap".to_owned(), version(self.config_map.as_ref())),
            ("Secret".to_owned(), version(self.secret.as_ref())),
        ])
    }

    fn save(
        &self,
        fields: &S3DestinationFields,
        copies: Option<&[Copy]>,
        kept: &mut Vec<KeptCopy>,
    ) -> Result<Vec<Planned>, ApiError> {
        if let Some(problem) = fields_problem(fields) {
            return Err(invalid(problem));
        }
        let keys = match (fields.access_key_id.trim(), fields.secret_access_key.trim()) {
            ("", "") if self.secret.is_some() => None,
            ("", _) | (_, "") => {
                return Err(invalid(
                    "Enter the access key ID and the secret access key; leave both empty to keep \
                     the keys the destination has.",
                ));
            }
            keys => Some(keys),
        };
        let mut writes = Vec::new();
        if self.namespace.is_none() {
            let namespace = to_json(&Namespace {
                metadata: ObjectMeta {
                    name: Some(NAMESPACE.to_owned()),
                    ..ObjectMeta::default()
                },
                ..Namespace::default()
            })?;
            writes.push(create("Namespace", NAMESPACE, namespace.clone(), namespace));
        }
        let after = to_json(&config_map(fields))?;
        match &self.config_map {
            None => writes.push(create("ConfigMap", &fields.name, after.clone(), after)),
            Some(before) if before.get("data") == after.get("data") => {}
            Some(before) => {
                let data = after.get("data").cloned().unwrap_or_default();
                writes.push(patch("ConfigMap", before, "/data", &data, after));
            }
        }
        if let Some((access, key)) = keys {
            let shown = to_json(&secret(&fields.name, HIDDEN, HIDDEN))?;
            writes.push(match &self.secret {
                None => create(
                    "Secret",
                    &fields.name,
                    to_json(&secret(&fields.name, access, key))?,
                    shown,
                ),
                Some(before) => patch(
                    "Secret",
                    before,
                    "/stringData",
                    &json!({ACCESS_KEY_ID: access, SECRET_ACCESS_KEY: key}),
                    shown,
                ),
            });
            for copy in copies.unwrap_or_default() {
                match rotate(copy, access, key) {
                    Ok(write) => writes.push(write),
                    Err(reason) => kept.push(KeptCopy {
                        namespace: copy.namespace.clone(),
                        name: copy.name.clone(),
                        reason,
                    }),
                }
            }
        }
        Ok(writes)
    }

    fn remove(&self, name: &str) -> Result<Vec<Planned>, ApiError> {
        let config_map = self.config_map.as_ref().ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no S3 destination named {name}."),
            ))
        })?;
        let mut writes = vec![delete("ConfigMap", config_map)];
        writes.extend(self.secret.as_ref().map(|s| delete("Secret", s)));
        Ok(writes)
    }
}

/// What a plan reads and writes.
struct Computed {
    versions: BTreeMap<String, String>,
    writes: Vec<Planned>,
    kept: Vec<KeptCopy>,
    copies_unknown: bool,
}

async fn compute(
    cluster: &dyn Cluster,
    request: &S3DestinationsPlanRequest,
) -> Result<Computed, ApiError> {
    let name = match request {
        S3DestinationsPlanRequest::Save(fields) => &fields.name,
        S3DestinationsPlanRequest::Remove { name } => name,
    };
    let current = Current::read(cluster, name).await?;
    let mut versions = current.versions();
    let mut kept = Vec::new();
    let mut copies_unknown = false;
    let writes = match request {
        S3DestinationsPlanRequest::Save(fields) => {
            let rotates = !fields.access_key_id.trim().is_empty()
                && !fields.secret_access_key.trim().is_empty();
            let found = if rotates {
                copies(cluster, name).await?
            } else {
                Some(Vec::new())
            };
            copies_unknown = found.is_none();
            versions.extend(found.iter().flatten().map(|copy| {
                (
                    format!("Secret/{}/{}", copy.namespace, copy.name),
                    copy.version.clone(),
                )
            }));
            current.save(fields, found.as_deref(), &mut kept)?
        }
        S3DestinationsPlanRequest::Remove { name } => current.remove(name)?,
    };
    Ok(Computed {
        versions,
        writes,
        kept,
        copies_unknown,
    })
}

fn yaml(object: &Value) -> Option<String> {
    zeabur_graph::manifest::to_yaml(&zeabur_graph::manifest::clean(object)).ok()
}

fn plan_key(state: &AppState) -> Result<std::sync::Arc<token::PlanKey>, ApiError> {
    state.plan_key.clone().ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "Zeabur could not make a token key when it started, so it cannot plan changes.",
        ))
    })
}

/// Works out what saving or removing a destination writes, and a token to apply it; writes
/// nothing. The keys never appear in the answer.
#[utoipa::path(post, path = "/api/v1/cluster/s3-destinations/plan", tag = "cluster",
    operation_id = "planS3Destinations", request_body = S3DestinationsPlanRequest,
    responses((status = 200, body = S3DestinationsPlan),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 422, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<S3DestinationsPlanRequest>,
) -> Result<Json<S3DestinationsPlan>, ApiError> {
    let sealing = plan_key(&state)?;
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let Computed {
        versions,
        writes,
        kept,
        copies_unknown,
    } = compute(cluster.as_ref(), &request).await?;
    let expires_at = token::expiry((state.clock)())?;
    let claims = Claims {
        person: identity.username,
        groups: identity.groups,
        request,
        versions,
        expires_at: expires_at.as_second(),
    };
    let token = token::sign_as(&sealing, PREFIX, &claims).map_err(|_random| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "The system random number generator failed, so Zeabur could not seal the plan.",
        ))
    })?;
    Ok(Json(S3DestinationsPlan {
        token,
        expires_at,
        writes: writes
            .iter()
            .map(|w| S3DestinationWrite {
                action: w.action,
                kind: w.target.kind.clone(),
                name: w.target.name.clone(),
                namespace: w.target.namespace.clone(),
                copy: w.target.kind == "Secret" && w.target.namespace != NAMESPACE,
                before_yaml: w.before.as_ref().and_then(yaml),
                after_yaml: w.shown.as_ref().and_then(yaml),
            })
            .collect(),
        kept_copies: kept,
        copies_unknown,
    }))
}

async fn send(cluster: &dyn Cluster, write: &Planned, dry_run: bool) -> Result<(), ApiError> {
    let request = WriteRequest {
        target: write.target.clone(),
        body: write.body.clone(),
        dry_run,
    };
    let verb = match write.action {
        S3DestinationWriteAction::Create => "create",
        S3DestinationWriteAction::Patch => "patch",
        S3DestinationWriteAction::Delete => "delete",
    };
    let target = &write.target;
    let mut denied = right(
        verb,
        &target.plural,
        (write.action != S3DestinationWriteAction::Create).then_some(target.name.as_str()),
    );
    denied.namespace = (!target.namespace.is_empty()).then(|| target.namespace.clone());
    cluster.write(&request).await.map(|_| ()).map_err(|error| {
        read_problem(
            error,
            &format!("{} {} in {}", target.kind, target.name, target.namespace),
            denied,
        )
    })
}

/// Carries out a destinations plan by its token: checks it, dry-runs every write, then writes.
#[utoipa::path(post, path = "/api/v1/cluster/s3-destinations/apply", tag = "cluster",
    operation_id = "applyS3Destinations", request_body = S3DestinationsApply,
    responses((status = 200, body = S3DestinationsApplied),
              (status = 400, body = Problem, content_type = PROBLEM),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 409, body = Problem, content_type = PROBLEM),
              (status = 422, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<S3DestinationsApply>,
) -> Result<Json<S3DestinationsApplied>, ApiError> {
    let sealing = plan_key(&state)?;
    let claims: Claims = token::open_as(&sealing, PREFIX, &request.token).map_err(token_problem)?;
    if (state.clock)().as_second() >= claims.expires_at {
        return Err(token_problem(TokenError::Expired));
    }
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    if (identity.username.as_str(), identity.groups.as_slice())
        != (claims.person.as_str(), claims.groups.as_slice())
    {
        return Err(ApiError::from(Problem::new(
            Kind::Forbidden,
            "Someone else made this plan, or you made it with other group memberships.",
        )));
    }
    let Computed {
        versions, writes, ..
    } = compute(cluster.as_ref(), &claims.request).await?;
    if versions != claims.versions {
        return Err(ApiError::from(Problem::new(
            Kind::Changed,
            "The destination or a copy of its keys changed after the plan was made.",
        )));
    }
    for write in &writes {
        send(cluster.as_ref(), write, true).await?;
    }
    for write in &writes {
        send(cluster.as_ref(), write, false).await?;
    }
    Ok(Json(S3DestinationsApplied {
        written: writes
            .iter()
            .map(|w| format!("{}/{}", w.target.kind, w.target.name))
            .collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destination_names_an_s3_bucket() {
        let fields = |bucket: &str| S3DestinationFields {
            name: "offsite".to_owned(),
            endpoint: "https://s3.example.com".to_owned(),
            bucket: bucket.to_owned(),
            region: String::new(),
            prefix: String::new(),
            ca_cert: String::new(),
            access_key_id: String::new(),
            secret_access_key: String::new(),
        };
        assert_eq!(fields_problem(&fields("my.bucket-1")), None);
        for bad in ["ab", "My", ".ab", "ab-", "a b"] {
            assert!(fields_problem(&fields(bad)).is_some(), "{bad}");
        }
    }
}
