//! The cluster's list of S3 destinations: buckets that administrators register once, so that
//! backup forms can offer them instead of asking for the endpoint and the keys each time.
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/s3-destinations` | the destinations, without their keys, and what the person may do with them |
//! | `POST /api/v1/cluster/s3-destinations/plan` | what saving or removing a destination writes; writes nothing |
//! | `POST /api/v1/cluster/s3-destinations/apply` | writes those writes, as the plan returned them |
//!
//! A destination is two objects named after it in the namespace [`NAMESPACE`], both labelled
//! [`LABEL`]: a ConfigMap with the endpoint, the bucket, the region, the folder and the CA
//! certificates of a store whose certificate a private CA signs, and a Secret with the keys
//! (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`). Everything is read and written as the person, so
//! RBAC in that namespace decides who may register a destination and who may use its keys. Zeabur's
//! chart lets everyone signed in read the ConfigMaps there, and nobody the Secrets.
//!
//! The list is only a picker. A backup never reads a destination: a plan writes a copy of the keys
//! into a Secret of the backup's own namespace ([`zeabur_plan::Change::CopyS3Keys`]), labels that
//! Secret with [`LABEL`] and the destination's name, and names the keys that hold them in the
//! annotation [`KEYS`]; the apply reads the keys as the person (`keys`) and writes them. Backups
//! keep running when Zeabur or the list is removed.
//!
//! A plan that changes a destination's keys finds the copies with one list of Secrets in every
//! namespace by that label, and updates each copy in a namespace where the person may patch
//! Secrets. It names the other copies, and says when the person may not list Secrets in every
//! namespace, so copies were not looked for.
//!
//! The plan returns its writes and the apply sends them back (see [`crate::writes`]): each patch
//! tests the `resourceVersion` the plan read, so kube-apiserver refuses a write to an object that
//! changed since, and the apply refuses a write outside the destinations and their copies. A
//! plan's YAML never holds a key.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::dns::is_dns_label;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, Secret};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterExt as _, DynamicObject, ResourceRef};
use zeabur_model::kernel::s3::{is_bucket_name, is_ca_bundle};
use zeabur_model::{AccessReview, Listed, ObjectReference};
use zeabur_modules::velero::cluster as v;
use zeabur_plan::{Change, PlanRequest, Write};

use crate::error::{ApiError, Problems, get_read, list_read, read_problem, to_json};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::writes::{ClusterWrite, WriteTarget};

/// The namespace the destinations are kept in.
pub const NAMESPACE: &str = zeabur_core::names::S3_DESTINATIONS_NAMESPACE;
pub use zeabur_model::kernel::s3::{KEYS, LABEL};
const ACCESS_KEY_ID: &str = "AWS_ACCESS_KEY_ID";
const SECRET_ACCESS_KEY: &str = "AWS_SECRET_ACCESS_KEY";
const CA_CERT: &str = "caCert";
const HIDDEN: &str = "(hidden)";

/// The cluster's S3 destinations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct S3Destinations {
    /// The namespace they are kept in.
    pub namespace: String,
    /// The destinations, by name.
    pub destinations: Listed<S3Destination>,
    /// Whether the person may add, change and remove destinations.
    pub can_change: AccessReview,
    /// Whether the person may read the keys, which copying them into a project needs.
    pub can_use_keys: AccessReview,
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
    pub origin: ObjectReference,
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

/// A plan.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct S3DestinationsPlan {
    /// The writes, in order; empty when nothing changes. Send them to `apply` unchanged. A
    /// Secret outside [`NAMESPACE`] is a copy of the keys.
    pub writes: Vec<ClusterWrite>,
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

/// A plan to carry out.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct S3DestinationsApply {
    /// The request the plan was made from.
    pub request: S3DestinationsPlanRequest,
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// What an apply wrote.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct S3DestinationsApplied {
    /// The objects written, `Kind/name`.
    pub written: Vec<String>,
}

fn namespaces() -> ResourceRef {
    ResourceRef::of::<Namespace>()
}

fn config_maps() -> ResourceRef {
    ResourceRef::of::<ConfigMap>()
}

fn secrets() -> ResourceRef {
    ResourceRef::of::<Secret>()
}

fn invalid(detail: &str) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

async fn permission(cluster: &dyn Cluster, verb: &str, plural: &str) -> AccessReview {
    AccessReview::from(
        cluster
            .review_access(&Denied::new(verb, "", plural, Some(NAMESPACE), None))
            .await,
    )
}

/// The `data` of a ConfigMap or a Secret, as the object holds it.
#[derive(Deserialize)]
struct DataView {
    #[serde(default)]
    data: BTreeMap<String, String>,
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the ConfigMap and Secret as objects"
)]
fn data_of(object: &DynamicObject) -> BTreeMap<String, String> {
    DataView::deserialize(&object.data).map_or_default(|view| view.data)
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the ConfigMap and Secret as objects"
)]
fn text(object: &DynamicObject, key: &str) -> String {
    data_of(object).remove(key).unwrap_or_default()
}

fn labelled(meta: &ObjectMeta) -> bool {
    meta.labels.as_ref().is_some_and(|l| l.contains_key(LABEL))
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the ConfigMap and Secret as objects"
)]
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
        origin: ObjectReference::complete("v1", "ConfigMap", Some(NAMESPACE), &name),
        name,
    })
}

/// The destinations, without their keys, and what the person may do with them. Readable by
/// everyone signed in where Zeabur's chart is installed.
#[utoipa::path(get, path = "/api/v1/cluster/s3-destinations", tag = "cluster",
    operation_id = "getS3Destinations",
    responses((status = 200, body = S3Destinations),
              Problems<401>))]
pub(crate) async fn get(Person(cluster): Person) -> Result<Json<S3Destinations>, ApiError> {
    let cluster = cluster.as_ref();
    let destinations = match cluster.list_kind(&config_maps(), Some(NAMESPACE)).await {
        Ok(objects) => {
            let mut items: Vec<S3Destination> = objects.iter().filter_map(destination).collect();
            items.sort_by(|a, b| a.name.cmp(&b.name));
            Listed::Items(items)
        }
        Err(error) => Listed::Error(
            error
                .into_unreadable(config_maps().listed_in(Some(NAMESPACE)))
                .map_err(|e| ApiError::from(e.into_problem("the S3 destinations")))?
                .into(),
        ),
    };
    let can_change = permission(cluster, "create", "configmaps")
        .await
        .and(permission(cluster, "create", "secrets").await);
    Ok(Json(S3Destinations {
        namespace: NAMESPACE.to_owned(),
        destinations,
        can_change,
        can_use_keys: permission(cluster, "get", "secrets").await,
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
        .find_object(&config_maps(), Some(NAMESPACE), name)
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

/// Marks `secret`, a Secret to create, as a copy of `destination` with the keys in `keys`.
pub(crate) fn mark(secret: &mut Secret, destination: &str, keys: &str) {
    let meta = &mut secret.metadata;
    meta.labels
        .get_or_insert_default()
        .insert(LABEL.to_owned(), destination.to_owned());
    meta.annotations
        .get_or_insert_default()
        .insert(KEYS.to_owned(), keys.to_owned());
}

/// The JSON Patch operations that mark the Secret with the metadata `existing` as a copy of
/// `destination` with the keys in `keys`, or remove the marks when `destination` is `None`. The
/// operations are the patch body, so they are `Value`s: an edge of this module.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
pub(crate) fn mark_ops(existing: &ObjectMeta, destination: Option<&str>, keys: &str) -> Vec<Value> {
    let mut ops = Vec::new();
    for (field, key, value, current) in [
        ("labels", LABEL, destination, &existing.labels),
        (
            "annotations",
            KEYS,
            destination.map(|_| keys),
            &existing.annotations,
        ),
    ] {
        let mut map = current.clone().unwrap_or_default();
        let before = map.clone();
        match value {
            Some(value) => {
                map.insert(key.to_owned(), value.to_owned());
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

/// Refuses `request` when the person may not read the keys of a destination it copies, so a
/// plan the apply cannot carry out is not offered. The keys read are dropped; the apply reads them
/// again.
///
/// # Errors
///
/// What [`keys`] refuses.
pub(crate) async fn check_copies(
    cluster: &dyn Cluster,
    request: &PlanRequest,
) -> Result<(), ApiError> {
    for change in &request.changes {
        if let Change::CopyS3Keys(copy) = change {
            keys(cluster, &copy.destination).await?;
        }
    }
    Ok(())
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

fn own(resource: &ResourceRef, name: &str) -> WriteTarget {
    let namespace = if *resource == namespaces() {
        ""
    } else {
        NAMESPACE
    };
    WriteTarget::of(resource, namespace, name)
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the ConfigMap and Secret as objects"
)]
fn version(object: Option<&DynamicObject>) -> String {
    object
        .and_then(|o| o.metadata.resource_version.clone())
        .unwrap_or_default()
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn create(resource: &ResourceRef, name: &str, body: Value, shown: &Value) -> ClusterWrite {
    ClusterWrite::create(own(resource, name), body, shown)
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn patch(
    resource: &ResourceRef,
    before: &DynamicObject,
    path: &str,
    value: &Value,
    shown: &Value,
) -> Result<ClusterWrite, ApiError> {
    let name = before.metadata.name.as_deref().unwrap_or_default();
    let operations = vec![
        json!({"op": "test", "path": "/metadata/resourceVersion", "value": version(Some(before))}),
        json!({"op": "add", "path": path, "value": value}),
    ];
    let uid = before.metadata.uid.clone();
    let before = (!resource.is_secret())
        .then(|| to_json(before))
        .transpose()?;
    Ok(ClusterWrite::new(
        own(resource, name),
        Write::patch(uid.as_deref(), operations),
        before.as_ref(),
        Some(shown),
    ))
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn delete(resource: &ResourceRef, before: &DynamicObject) -> Result<ClusterWrite, ApiError> {
    let metadata = &before.metadata;
    let mut write = ClusterWrite::delete(
        own(resource, metadata.name.as_deref().unwrap_or_default()),
        metadata.uid.clone(),
        metadata.resource_version.clone(),
    );
    if !resource.is_secret() {
        write.before_yaml = crate::writes::yaml(&to_json(before)?);
    }
    Ok(write)
}

/// A copy of a destination's keys in another namespace.
struct Copy {
    namespace: String,
    name: String,
    version: String,
    uid: Option<String>,
    /// The annotation [`KEYS`].
    keys: Option<String>,
    /// The person may patch Secrets in its namespace.
    writable: bool,
}

/// The copies of a destination's keys; `None` when the person may not list Secrets in every
/// namespace.
async fn copies(cluster: &dyn Cluster, name: &str) -> Result<Option<Vec<Copy>>, ApiError> {
    let found = match cluster.list_labelled(&secrets(), None, LABEL, name).await {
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
            let review = Denied::new("patch", "", "secrets", Some(&namespace), None);
            let allowed = matches!(cluster.review_access(&review).await, Ok(true));
            writable.insert(namespace.clone(), allowed);
        }
        out.push(Copy {
            writable: writable.get(&namespace).copied().unwrap_or(false),
            keys: meta.annotations.and_then(|mut a| a.remove(KEYS)),
            version: meta.resource_version.unwrap_or_default(),
            uid: meta.uid,
            namespace,
            name: secret,
        });
    }
    Ok(Some(out))
}

/// The write that puts the keys into `copy`, or why there is none.
fn rotate(copy: &Copy, access: &str, key: &str) -> Result<ClusterWrite, CopyKept> {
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
    let shown = serde_json::to_value(Secret {
        metadata: ObjectMeta {
            name: Some(copy.name.clone()),
            namespace: Some(copy.namespace.clone()),
            ..ObjectMeta::default()
        },
        string_data: Some(shown),
        ..Secret::default()
    })
    .ok();
    Ok(ClusterWrite::new(
        WriteTarget::of(&secrets(), &copy.namespace, &copy.name),
        Write::patch(
            copy.uid.as_deref(),
            vec![
                json!({"op": "test", "path": "/metadata/resourceVersion", "value": copy.version}),
                json!({"op": "add", "path": "/stringData", "value": data}),
            ],
        ),
        None,
        shown.as_ref(),
    ))
}

/// `found` when it is `ours`, else whether another object has the name.
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the ConfigMap and Secret as objects"
)]
fn split(
    found: Option<DynamicObject>,
    ours: impl Fn(&ObjectMeta) -> bool,
) -> (Option<DynamicObject>, bool) {
    let another = found.as_ref().is_some_and(|o| !ours(&o.metadata));
    (found.filter(|_| !another), another)
}

/// What a plan reads: the namespace, and the destination's ConfigMap and Secret.
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the ConfigMap and Secret as objects"
)]
struct Current {
    namespace: Option<DynamicObject>,
    config_map: Option<DynamicObject>,
    secret: Option<DynamicObject>,
    /// The kind of an object that has the destination's name and is not part of a destination. A
    /// plan neither changes nor deletes it.
    taken: Option<&'static str>,
}

impl Current {
    async fn read(cluster: &dyn Cluster, name: &str) -> Result<Self, ApiError> {
        let find = async |resource: ResourceRef, namespace: Option<&str>, object: &str| {
            cluster
                .find_object(&resource, namespace, object)
                .await
                .map_err(|e| {
                    read_problem(
                        e,
                        &format!("{} {object}", resource.kind),
                        get_read("", &resource.resource, namespace, object),
                    )
                })
        };
        let namespace = find(namespaces(), None, NAMESPACE).await?;
        let found = find(config_maps(), Some(NAMESPACE), name).await?;
        let (config_map, other_map) = split(found, labelled);
        let found = find(secrets(), Some(NAMESPACE), name).await?;
        let (secret, other_secret) = split(found, |meta| {
            zeabur_plan::made_for(meta, None, Some((LABEL, name)))
        });
        Ok(Self {
            namespace,
            config_map,
            secret,
            taken: if other_map {
                Some("ConfigMap")
            } else {
                other_secret.then_some("Secret")
            },
        })
    }

    fn save(
        &self,
        fields: &S3DestinationFields,
        copies: Option<&[Copy]>,
        kept: &mut Vec<KeptCopy>,
    ) -> Result<Vec<ClusterWrite>, ApiError> {
        if let Some(problem) = fields_problem(fields) {
            return Err(invalid(problem));
        }
        if let Some(kind) = self.taken {
            return Err(ApiError::from(Problem::new(
                Kind::Conflict,
                format!(
                    "Namespace {NAMESPACE} has a {kind} named {} that is not part of an S3 \
                     destination. Choose another name.",
                    fields.name
                ),
            )));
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
            writes.push(create(
                &namespaces(),
                NAMESPACE,
                namespace.clone(),
                &namespace,
            ));
        }
        let wanted = config_map(fields);
        let after = to_json(&wanted)?;
        match &self.config_map {
            None => writes.push(create(&config_maps(), &fields.name, after.clone(), &after)),
            Some(before) if Some(data_of(before)) == wanted.data => {}
            Some(before) => {
                let data = to_json(&wanted.data)?;
                writes.push(patch(&config_maps(), before, "/data", &data, &after)?);
            }
        }
        if let Some((access, key)) = keys {
            let shown = to_json(&secret(&fields.name, HIDDEN, HIDDEN))?;
            writes.push(match &self.secret {
                None => create(
                    &secrets(),
                    &fields.name,
                    to_json(&secret(&fields.name, access, key))?,
                    &shown,
                ),
                Some(before) => patch(
                    &secrets(),
                    before,
                    "/stringData",
                    &json!({ACCESS_KEY_ID: access, SECRET_ACCESS_KEY: key}),
                    &shown,
                )?,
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

    fn remove(&self, name: &str) -> Result<Vec<ClusterWrite>, ApiError> {
        let config_map = self.config_map.as_ref().ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no S3 destination named {name}."),
            ))
        })?;
        let mut writes = vec![delete(&config_maps(), config_map)?];
        writes.extend(
            self.secret
                .as_ref()
                .map(|s| delete(&secrets(), s))
                .transpose()?,
        );
        Ok(writes)
    }
}

/// What a plan reads and writes.
struct Computed {
    writes: Vec<ClusterWrite>,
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
            current.save(fields, found.as_deref(), &mut kept)?
        }
        S3DestinationsPlanRequest::Remove { name } => current.remove(name)?,
    };
    Ok(Computed {
        writes,
        kept,
        copies_unknown,
    })
}

/// Works out what saving or removing a destination writes; writes nothing. The keys never appear
/// in its YAML.
#[utoipa::path(post, path = "/api/v1/cluster/s3-destinations/plan", tag = "cluster",
    operation_id = "planS3Destinations", request_body = S3DestinationsPlanRequest,
    responses((status = 200, body = S3DestinationsPlan),
              Problems<403>,
              Problems<404>,
              Problems<422>))]
pub(crate) async fn plan(
    Person(cluster): Person,
    Json(request): Json<S3DestinationsPlanRequest>,
) -> Result<Json<S3DestinationsPlan>, ApiError> {
    let Computed {
        writes,
        kept,
        copies_unknown,
    } = compute(cluster.as_ref(), &request).await?;
    Ok(Json(S3DestinationsPlan {
        writes,
        kept_copies: kept,
        copies_unknown,
    }))
}

/// Why `write` is not one a destinations plan makes, if it is not: a Namespace other than
/// [`NAMESPACE`], an object outside it other than the patch of a copy of the keys, or a kind a
/// destination is not made of.
fn out_of_scope(write: &ClusterWrite) -> Option<&'static str> {
    let target = &write.target;
    let fits = if target.is("", "namespaces") {
        target.name == NAMESPACE && matches!(write.write, Write::Create { .. })
    } else if target.namespace == NAMESPACE {
        (target.is("", "configmaps") || target.is("", "secrets"))
            && matches!(
                write.write,
                Write::Create { .. } | Write::Patch { .. } | Write::Delete { .. }
            )
    } else {
        target.is("", "secrets") && matches!(write.write, Write::Patch { .. })
    };
    (!fits).then_some("a destinations plan does not make that write")
}

/// Carries out a destinations plan: checks each write is one a destination is made of, dry-runs
/// every write, then writes.
#[utoipa::path(post, path = "/api/v1/cluster/s3-destinations/apply", tag = "cluster",
    operation_id = "applyS3Destinations", request_body = S3DestinationsApply,
    responses((status = 200, body = S3DestinationsApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(apply): Json<S3DestinationsApply>,
) -> Result<Json<S3DestinationsApplied>, ApiError> {
    crate::writes::in_scope(&apply.writes, out_of_scope)?;
    let written = crate::writes::apply(&state, &cluster, apply.writes).await?;
    Ok(Json(S3DestinationsApplied { written }))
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
