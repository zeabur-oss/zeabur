//! A bucket's files: browse, download, preview, upload, make a folder, move, copy and delete,
//! through the store's S3 gateway (see [`crate::cluster::s3`]).
//!
//! Zeabur reads the store's access key from its Secret as the person for each request, so a
//! person who may not read the Secret cannot browse. The person also needs the right to forward a
//! port to the gateway's pod, which is how Zeabur reaches it. A change also needs the right to
//! update the bucket's `Bucket` object, which kube-apiserver answers for the person: the gateway's
//! key may do everything in the bucket, so the person's own right decides. No answer carries the
//! key.
//!
//! What S3 does for each of them is in `cluster::s3::objects`. A folder is a key prefix
//! that ends in `/`. Folders are neither moved nor copied.
//!
//! An upload streams through the server, which keeps none of it. The client sends a large object in
//! parts [s3-multipart], one request for each: it starts an upload, sends the parts, then completes
//! or aborts it. The client holds the upload's ID and the parts' tags, so any replica of the server
//! takes any request.
//!
//! [s3-multipart]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html

use std::sync::Arc;

use axum::body::Body;
use axum::extract::RawQuery;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use rusty_s3::actions::ListObjectsV2Response;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::Cluster;
use zeabur_kube::forward::{NoPod, ready_pod};
use zeabur_modules::seaweedfs;

use crate::cluster::s3::objects::{
    Count, Head, MAX_KEYS, MAX_PARTS, Objects, Stopped, content_type,
};
use crate::cluster::s3::{Failed, Forward, Gateway, Keys, MAX_ANSWER};
use crate::error::{ApiError, Problems, get_read, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::pods::files::{disposition, refuse};
use crate::projects::backups::read_all;
use crate::settings::ServiceAddress;

/// The largest object shown as text or as an image, in bytes.
pub const MAX_PREVIEW: u64 = 1_000_000;
/// The most objects counted before a folder is deleted.
pub const MAX_COUNT: u64 = 10_000;
/// Image types shown in the page; any other object is downloaded as bytes, so the gateway's
/// `Content-Type` cannot make the page run what a bucket holds. SVG can carry scripts and is not
/// one.
const IMAGES: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
];

/// One level of a bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketListing {
    /// The prefix listed: empty for the bucket's top, else ending in `/`.
    pub prefix: String,
    /// The folders in it, as full prefixes ending in `/`.
    pub folders: Vec<String>,
    /// The objects in it, by key. The folder's own empty object is left out.
    pub objects: Vec<BucketObject>,
    /// Pass as `after` for the next page; absent on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// The limits the server keeps.
    pub limits: BucketLimits,
}

/// One object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketObject {
    /// Its key.
    pub key: String,
    /// Its size in bytes.
    pub size: u64,
    /// When it was last written, as RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
}

/// The limits of a bucket's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketLimits {
    /// The most keys a page lists.
    pub keys: usize,
    /// The largest object previewed.
    pub preview: u64,
    /// The most objects counted before a folder is deleted.
    pub count: u64,
}

const LIMITS: BucketLimits = BucketLimits {
    keys: MAX_KEYS,
    preview: MAX_PREVIEW,
    count: MAX_COUNT,
};

/// An object's preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketPreview {
    /// Its key.
    pub key: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its `Content-Type`, as it was uploaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Its text; absent when it is not UTF-8 text or larger than `limits.preview`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// An image the page may show from `…/object?inline=true`.
    pub image: bool,
    /// Larger than `limits.preview`.
    pub too_large: bool,
}

/// What is under a prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketCount {
    /// The objects, up to `limits.count`.
    pub objects: u64,
    /// Their bytes.
    pub bytes: u64,
    /// There are more than `limits.count`.
    pub more: bool,
}

/// What a delete removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketDeleted {
    /// The objects deleted.
    pub objects: u64,
}

/// A folder to make.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketNewFolder {
    /// Its prefix, ending in `/`.
    pub prefix: String,
}

/// A move, a rename or a copy of one object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketTransfer {
    /// The object's key.
    pub from: String,
    /// Its new key.
    pub to: String,
    /// Replace the object that has the key `to`.
    #[serde(default)]
    pub replace: bool,
}

/// An upload in parts to start.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketNewUpload {
    /// The object's key.
    pub key: String,
    /// The object's `Content-Type`.
    #[serde(default)]
    pub content_type: Option<String>,
    /// Replace the object that has the key.
    #[serde(default)]
    pub replace: bool,
}

/// An upload in parts that was started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketUpload {
    /// Its ID, for the parts, the completion and the abort.
    pub upload: String,
}

/// A part the gateway holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketPart {
    /// Its tag, for the completion.
    pub etag: String,
}

/// An upload in parts to complete.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketCompletion {
    /// The object's key.
    pub key: String,
    /// The upload's ID.
    pub upload: String,
    /// The tag of each part, from part 1 on.
    pub etags: Vec<String>,
    /// Replace the object that has the key.
    #[serde(default)]
    pub replace: bool,
}

/// The parameters that name a bucket's keys.
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct BucketParams {
    /// An object's key.
    key: Option<String>,
    /// A prefix, empty or ending in `/`.
    prefix: Option<String>,
    /// A listing's `next`.
    after: Option<String>,
    /// Shows an image in the page instead of downloading it.
    inline: Option<bool>,
    /// An upload replaces the object that has the key.
    replace: Option<bool>,
    /// The ID of an upload in parts.
    upload: Option<String>,
    /// The number of a part, from 1 to 10,000.
    part: Option<u16>,
}

#[derive(Debug, Default)]
struct Query {
    key: Option<String>,
    prefix: String,
    after: Option<String>,
    inline: bool,
    replace: bool,
    upload: Option<String>,
    part: Option<u16>,
}

impl Query {
    fn parse(query: Option<&str>) -> Self {
        let mut parsed = Self::default();
        for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            match name.as_ref() {
                "key" if !value.is_empty() => parsed.key = Some(value.into_owned()),
                "prefix" => parsed.prefix = value.into_owned(),
                "after" if !value.is_empty() => parsed.after = Some(value.into_owned()),
                "inline" => parsed.inline = value == "true",
                "replace" => parsed.replace = value == "true",
                "upload" if !value.is_empty() => parsed.upload = Some(value.into_owned()),
                "part" => parsed.part = value.parse().ok(),
                _ => {}
            }
        }
        parsed
    }

    fn key(&self) -> Result<&str, ApiError> {
        named(self.key.as_deref().unwrap_or_default())
    }

    fn upload(&self) -> Result<&str, ApiError> {
        self.upload
            .as_deref()
            .ok_or_else(|| bad("`upload` must be the ID of an upload in parts."))
    }

    fn part(&self) -> Result<u16, ApiError> {
        self.part
            .filter(|part| (1..=MAX_PARTS).contains(part))
            .ok_or_else(|| bad("`part` must be a number from 1 to 10,000."))
    }

    fn prefix(&self) -> Result<&str, ApiError> {
        prefix_valid(&self.prefix)
            .then_some(self.prefix.as_str())
            .ok_or_else(|| bad("`prefix` must be empty or end in `/`."))
    }
}

/// An object's key: S3 takes up to 1024 bytes of UTF-8 [s3-keys]; Zeabur also refuses control
/// characters, a key ending in `/` (a folder) and a key with an empty or `.`/`..` segment.
///
/// [s3-keys]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/object-keys.html
fn key_valid(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 1024
        && !key.ends_with('/')
        && !key.chars().any(char::is_control)
        && key
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn prefix_valid(prefix: &str) -> bool {
    prefix.is_empty() || prefix.strip_suffix('/').is_some_and(key_valid)
}

fn bad(detail: &str) -> ApiError {
    ApiError::from(Problem::new(Kind::BadRequest, detail))
}

fn named(key: &str) -> Result<&str, ApiError> {
    if key_valid(key) {
        Ok(key)
    } else {
        Err(bad(
            "`key` must name an object: not empty, not ending in `/`.",
        ))
    }
}

/// Finds `bucket` of `store` in `project` and reads its key as the person; with `change`, also
/// asks kube-apiserver whether the person may update the `Bucket`.
async fn open(
    person: &Arc<dyn Cluster>,
    (project, store, bucket): (&str, &str, &str),
    change: bool,
) -> Result<Objects, ApiError> {
    let cluster = person.as_ref();
    let failed = |e: zeabur_kube::ClusterError| {
        ApiError::from(e.into_problem(&format!("object storage of {project}")))
    };
    let reads = [
        &seaweedfs::SEAWEEDS,
        &seaweedfs::BUCKETS,
        &seaweedfs::CREDENTIALS,
        &seaweedfs::BINDINGS,
    ];
    let mut unreadable = Vec::new();
    let read = read_all(cluster, reads, Some(project), &mut unreadable)
        .await
        .map_err(failed)?;
    if let Some(refused) = unreadable.into_iter().next() {
        let resource = refused.resource();
        let mut problem =
            Problem::from_kubernetes(refused, &format!("{resource} in project {project}"));
        if let Some(read) = reads.iter().find(|r| r.resource().key() == resource) {
            problem.deny(list_read(read.group, read.resource, Some(project)));
        }
        return Err(problem.into());
    }
    let Ok([stores, buckets, credentials, bindings]) = read else {
        return Err(Problem::new(
            Kind::NotFound,
            format!("Project {project} has no object storage Zeabur can read."),
        )
        .into());
    };
    let not_found = || {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("Store {store} has no bucket {bucket}."),
        ))
    };
    let iam = seaweedfs::Iam {
        identities: &[],
        policies: &[],
        bindings: &bindings,
    };
    let found = stores
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(store))
        .ok_or_else(not_found)?;
    let found = seaweedfs::object_storage(project, found, &buckets, &credentials, iam)
        .map_err(|e| failed(e.into()))?;
    let object = found
        .buckets
        .iter()
        .find(|b| b.s3_name == bucket)
        .ok_or_else(not_found)?;
    let connection = found.connection.ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Conflict,
            if found.https_only {
                "Zeabur can't open files on an HTTPS-only gateway.".into()
            } else {
                format!("Store {store} has no access key yet, so Zeabur can't open its buckets.")
            },
        ))
    })?;
    if change {
        may_change(cluster, project, &object.name, bucket).await?;
    }
    let keys = read_keys(cluster, project, store, &connection).await?;
    let forward = forward_to(person, &connection).await?;
    Gateway::new(&connection.host, connection.port, bucket, keys, forward)
        .map(Objects)
        .map_err(|e| {
            ApiError::from(Problem::new(
                Kind::Unavailable,
                format!("The store's S3 gateway could not be reached: {e}"),
            ))
        })
}

/// A port-forward, as the person, to a ready pod of the gateway Service `connection` names.
async fn forward_to(
    person: &Arc<dyn Cluster>,
    connection: &zeabur_modules::databases::Connection,
) -> Result<Forward, ApiError> {
    let address = format!("{}:{}", connection.host, connection.port);
    let service = ServiceAddress::parse(&address).ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Unavailable,
            format!("The store's S3 gateway {address} is not a Service of the cluster, so Zeabur cannot forward a port to it."),
        ))
    })?;
    let (namespace, name) = (service.namespace.as_str(), service.name.as_str());
    let what = format!("the S3 gateway {name}");
    let target = ready_pod(person.as_ref(), namespace, name, service.port)
        .await
        .map_err(|e| match e {
            NoPod::Service(e) => {
                read_problem(e, &what, get_read("", "services", Some(namespace), name))
            }
            NoPod::Slices(e) => read_problem(
                e,
                &what,
                list_read("discovery.k8s.io", "endpointslices", Some(namespace)),
            ),
            other @ (NoPod::NoPort(_) | NoPod::NotTcp(_) | NoPod::NotReady) => {
                ApiError::from(Problem::new(
                    Kind::Unavailable,
                    format!("The store's S3 gateway {name} cannot be reached: {other}."),
                ))
            }
        })?;
    for right in target.rights() {
        match person.review_access(&right).await {
            Ok(true) => {}
            Ok(false) => {
                let mut problem = Problem::new(
                    Kind::Forbidden,
                    format!(
                        "The cluster does not let you forward a port to the S3 gateway {name}, which Zeabur needs to open the store's files."
                    ),
                );
                problem.deny(right);
                return Err(problem.into());
            }
            Err(error) => {
                return Err(read_problem(
                    error,
                    &format!("whether you may forward a port to the S3 gateway {name}"),
                    right,
                ));
            }
        }
    }
    Ok(Forward {
        cluster: Arc::clone(person),
        target,
    })
}

/// Refused unless kube-apiserver says the person may update the `Bucket` object `name`, which
/// holds S3 bucket `bucket`.
async fn may_change(
    cluster: &dyn Cluster,
    project: &str,
    name: &str,
    bucket: &str,
) -> Result<(), ApiError> {
    let right = Denied::new(
        "update",
        seaweedfs::BUCKETS.group,
        seaweedfs::BUCKETS.resource,
        Some(project),
        Some(name),
    );
    match cluster.review_access(&right).await {
        Ok(true) => Ok(()),
        Ok(false) => {
            let mut problem = Problem::new(
                Kind::Forbidden,
                format!("The cluster does not let you change bucket {bucket}."),
            );
            problem.deny(right);
            Err(problem.into())
        }
        Err(error) => Err(read_problem(
            error,
            &format!("whether you may change bucket {bucket}"),
            right,
        )),
    }
}

/// The access key of `store` from its Secret, read as the person.
async fn read_keys(
    cluster: &dyn Cluster,
    project: &str,
    store: &str,
    connection: &zeabur_modules::databases::Connection,
) -> Result<Keys, ApiError> {
    let values = cluster
        .reveal_secret(project, &connection.secret_name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("the access key of store {store}"),
                get_read("", "secrets", Some(project), &connection.secret_name),
            )
        })?;
    let value = |key: &str| {
        values
            .get(key)
            .and_then(|v| String::from_utf8(v.clone()).ok())
            .filter(|v| !v.is_empty())
    };
    connection
        .username_key
        .as_deref()
        .and_then(value)
        .zip(value(&connection.password_key))
        .map(|(id, secret)| Keys { id, secret })
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::Conflict,
                format!(
                    "Secret {} has no access key for store {store} yet.",
                    connection.secret_name
                ),
            ))
        })
}

/// The problem that says why an operation on `bucket` stopped.
fn stopped(bucket: &str, stopped: &Stopped) -> ApiError {
    match stopped {
        Stopped::Failed { what, why } => s3_problem(why, bucket, what).into(),
        Stopped::Exists { key } => refuse(
            Kind::Conflict,
            &format!("Bucket {bucket} already has an object {key}."),
            "exists",
            &[("path", key)],
        ),
        Stopped::Changed { from, to } => refuse(
            Kind::Conflict,
            &format!(
                "{from} changed during the move, so it was not deleted. The version that was moved is at {to}."
            ),
            "changed",
            &[("path", from), ("to", to)],
        ),
        Stopped::NotCompleted { key, why } => {
            let problem = s3_problem(why, bucket, &format!("the upload of {key}"));
            refuse(
                problem.kind,
                &problem.detail,
                "uploadFailed",
                &[("path", key)],
            )
        }
        Stopped::CopyRefused { from, why } => {
            let problem = s3_problem(why, bucket, &format!("object {from}"));
            refuse(problem.kind, &problem.detail, "copyRefused", &[])
        }
        Stopped::CopyUnknown { from, to, why } => refuse(
            Kind::Unavailable,
            &format!(
                "The gateway didn't confirm the copy. The original was kept. Compare {to} with {from} before retrying. {}",
                s3_problem(why, bucket, &format!("object {from}")).detail
            ),
            "copyUnknown",
            &[("from", from), ("to", to)],
        ),
    }
}

/// The problem of the gateway's `error` for `what` in `bucket`: the gateway's code and message
/// only, which name no key [s3-errors].
///
/// [s3-errors]: https://docs.aws.amazon.com/AmazonS3/latest/API/ErrorResponses.html
fn s3_problem(error: &Failed, bucket: &str, what: &str) -> Problem {
    let (kind, detail) = match error {
        Failed::Unreached(e) => (
            Kind::Unavailable,
            format!("The store's S3 gateway could not be reached: {e}"),
        ),
        Failed::BrokeOff(e) => (
            Kind::Unavailable,
            format!("The S3 gateway's answer to {what} broke off: {e}"),
        ),
        Failed::TooLong => (
            Kind::Unavailable,
            format!("The S3 gateway's answer to {what} was longer than {MAX_ANSWER} bytes."),
        ),
        Failed::Garbled(e) => (
            Kind::Unavailable,
            format!("The S3 gateway's answer to {what} is not one S3 sends: {e}"),
        ),
        Failed::Refused { status, said } => {
            let code = said.code.as_str();
            if code == "NoSuchBucket" {
                (
                    Kind::NotFound,
                    format!("The store has no bucket {bucket}: {said}"),
                )
            } else if *status == StatusCode::NOT_FOUND
                || matches!(code, "NoSuchKey" | "NoSuchUpload")
            {
                (
                    Kind::NotFound,
                    format!("The S3 gateway did not find {what} in bucket {bucket}: {said}"),
                )
            } else if *status == StatusCode::FORBIDDEN || code == "AccessDenied" {
                (
                    Kind::Unavailable,
                    format!("The store's access key may not use {what} in bucket {bucket}: {said}"),
                )
            } else if matches!(code, "EntityTooLarge" | "InvalidPart" | "InvalidPartOrder") {
                (
                    Kind::BadRequest,
                    format!("The S3 gateway refused {what}: {said}"),
                )
            } else {
                (
                    Kind::Unavailable,
                    format!("The S3 gateway refused {what}: {said}"),
                )
            }
        }
    };
    Problem::new(kind, detail.trim_end_matches([' ', ':']).to_owned())
}

/// The type of `content_type` when it is one of [`IMAGES`].
fn image_of(content_type: Option<&str>) -> Option<&'static str> {
    content_type.and_then(|t| IMAGES.into_iter().find(|i| t.eq_ignore_ascii_case(i)))
}

/// The last segment of `key`.
fn name_of(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// Lists one level of a bucket.
#[utoipa::path(get, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/objects",
    tag = "projects", operation_id = "listBucketObjects",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, body = BucketListing),
              Problems<403>, Problems<404>, Problems<503>))]
pub(crate) async fn list(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<BucketListing>, ApiError> {
    let query = Query::parse(query.as_deref());
    let prefix = query.prefix()?;
    let objects = open(&cluster, (&project, &store, &bucket), false).await?;
    let page = objects
        .list(prefix, query.after.as_deref())
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(Json(listing(prefix, page)))
}

/// One level of a bucket from one page of the gateway, sorted by key. The gateway groups the keys
/// by `/` and gives the token of the next page.
fn listing(prefix: &str, page: ListObjectsV2Response) -> BucketListing {
    let mut folders: Vec<String> = page.common_prefixes.into_iter().map(|f| f.prefix).collect();
    let mut objects: Vec<BucketObject> = page
        .contents
        .into_iter()
        .filter(|o| o.key != prefix)
        .map(|o| BucketObject {
            key: o.key,
            size: o.size.unwrap_or_default(),
            last_modified: o.last_modified,
        })
        .collect();
    folders.sort_unstable();
    objects.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    BucketListing {
        prefix: prefix.to_owned(),
        folders,
        objects,
        next: page.next_continuation_token,
        limits: LIMITS,
    }
}

/// Counts what is under a prefix, up to `limits.count` objects.
#[utoipa::path(get, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/objects/count",
    tag = "projects", operation_id = "countBucketObjects",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, body = BucketCount),
              Problems<403>, Problems<404>, Problems<503>))]
pub(crate) async fn count(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<BucketCount>, ApiError> {
    let query = Query::parse(query.as_deref());
    let prefix = folder_prefix(&query)?;
    let objects = open(&cluster, (&project, &store, &bucket), false).await?;
    let Count {
        objects,
        bytes,
        more,
    } = objects
        .count(prefix, MAX_COUNT)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(Json(BucketCount {
        objects,
        bytes,
        more,
    }))
}

/// A non-empty prefix ending in `/`: a folder.
fn folder_prefix(query: &Query) -> Result<&str, ApiError> {
    let prefix = query.prefix()?;
    if prefix.is_empty() {
        return Err(bad(
            "`prefix` must name a folder. To empty the bucket, delete the bucket.",
        ));
    }
    Ok(prefix)
}

/// Downloads an object, or shows an image in the page with `inline`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/object",
    tag = "projects", operation_id = "downloadBucketObject",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, description = "The object's bytes", content_type = "application/octet-stream"),
              Problems<403>, Problems<404>, Problems<503>))]
pub(crate) async fn download(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let query = Query::parse(query.as_deref());
    let key = query.key()?;
    let objects = open(&cluster, (&project, &store, &bucket), false).await?;
    let object = objects.get(key).await.map_err(|e| stopped(&bucket, &e))?;
    let mut response = Body::from_stream(object.bytes).into_response();
    let headers = response.headers_mut();
    if let Some(image) = image_of(object.content_type.as_deref()).filter(|_| query.inline) {
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(image));
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("inline"),
        );
    } else {
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
        headers.insert(header::CONTENT_DISPOSITION, disposition(name_of(key)));
    }
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    if let Some(length) = object.size {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    }
    Ok(response)
}

/// An object as text, up to `limits.preview` bytes, or whether it is an image the page may show.
#[utoipa::path(get, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/object/preview",
    tag = "projects", operation_id = "previewBucketObject",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, body = BucketPreview),
              Problems<403>, Problems<404>, Problems<503>))]
pub(crate) async fn preview(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<BucketPreview>, ApiError> {
    let query = Query::parse(query.as_deref());
    let key = query.key()?;
    let objects = open(&cluster, (&project, &store, &bucket), false).await?;
    let Head {
        size, content_type, ..
    } = objects.head(key).await.map_err(|e| stopped(&bucket, &e))?;
    let too_large = size > MAX_PREVIEW;
    let image = !too_large && image_of(content_type.as_deref()).is_some();
    let text = if too_large || image {
        None
    } else {
        // The object can grow between the `HEAD` and the `GET`.
        let limit = usize::try_from(MAX_PREVIEW).unwrap_or(usize::MAX);
        objects
            .get_small(key, limit)
            .await
            .map_err(|e| stopped(&bucket, &e))?
            .filter(|bytes| !bytes.contains(&0))
            .and_then(|bytes| String::from_utf8(bytes).ok())
    };
    Ok(Json(BucketPreview {
        key: key.to_owned(),
        size,
        content_type,
        text,
        image,
        too_large,
    }))
}

/// Uploads an object in one request. One that has its key is a `409` (`files.exists`), or is
/// replaced with `replace=true`.
///
/// `Content-Length` is the size. A proxy can limit the time or the size of a request, so send a
/// large object in parts (`startBucketUpload`).
#[utoipa::path(put, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/object",
    tag = "projects", operation_id = "uploadBucketObject",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 204, description = "Written"),
              Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<503>))]
pub(crate) async fn upload(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let query = Query::parse(query.as_deref());
    let key = query.key()?;
    sized(&body)?;
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    objects
        .put(key, content_type(&headers), query.replace, body)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Refused unless the length of `body` is known.
fn sized(body: &Body) -> Result<(), ApiError> {
    http_body::Body::size_hint(body)
        .exact()
        .map(drop)
        .ok_or_else(|| bad("An upload needs `Content-Length`."))
}

/// Starts an upload in parts [s3-multipart]. An object that has the key is a `409`
/// (`files.exists`), unless the upload is to `replace` it.
///
/// Send each part (`uploadBucketPart`), then complete the upload (`completeBucketUpload`). The
/// gateway keeps the parts until then, so abort an upload that you do not complete
/// (`abortBucketUpload`).
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/uploads",
    tag = "projects", operation_id = "startBucketUpload",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path)),
    request_body = BucketNewUpload,
    responses((status = 200, body = BucketUpload),
              Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<503>))]
pub(crate) async fn start_upload(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    Json(request): Json<BucketNewUpload>,
) -> Result<Json<BucketUpload>, ApiError> {
    let key = named(&request.key)?;
    let kind = request.content_type.filter(|kind| !kind.is_empty());
    if kind
        .as_deref()
        .is_some_and(|kind| kind.len() > 255 || HeaderValue::from_str(kind).is_err())
    {
        return Err(bad("`contentType` is not a content type."));
    }
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    let upload = objects
        .start_upload(key, kind, request.replace)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(Json(BucketUpload { upload }))
}

/// Sends one part of an upload. A part sent again replaces the one that has its number.
///
/// `Content-Length` is the size. Every part but the last needs at least 5 MiB [s3-multipart].
#[utoipa::path(put, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/uploads/part",
    tag = "projects", operation_id = "uploadBucketPart",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 200, body = BucketPart),
              Problems<400>, Problems<403>, Problems<404>, Problems<503>))]
pub(crate) async fn upload_part(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
    body: Body,
) -> Result<Json<BucketPart>, ApiError> {
    let query = Query::parse(query.as_deref());
    let (key, id, number) = (query.key()?, query.upload()?, query.part()?);
    sized(&body)?;
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    let etag = objects
        .put_part(key, id, number, body)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(Json(BucketPart { etag }))
}

/// Makes the object of an upload's parts. An object that has the key by now is a `409`
/// (`files.exists`), unless the upload is to `replace` it.
///
/// The same completion can be sent again when its answer was lost.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/uploads/completion",
    tag = "projects", operation_id = "completeBucketUpload",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path)),
    request_body = BucketCompletion,
    responses((status = 204, description = "Written"),
              Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<503>))]
pub(crate) async fn complete_upload(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    Json(request): Json<BucketCompletion>,
) -> Result<StatusCode, ApiError> {
    let key = named(&request.key)?;
    if request.etags.is_empty() || request.etags.len() > usize::from(MAX_PARTS) {
        return Err(bad("`etags` must have the tags of 1 to 10,000 parts."));
    }
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    objects
        .complete_upload(key, &request.upload, &request.etags, request.replace)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Ends an upload without an object. The gateway deletes its parts. An upload that is over already
/// is no error.
#[utoipa::path(delete, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/uploads",
    tag = "projects", operation_id = "abortBucketUpload",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 204, description = "Aborted"),
              Problems<400>, Problems<403>, Problems<404>, Problems<503>))]
pub(crate) async fn abort_upload(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<StatusCode, ApiError> {
    let query = Query::parse(query.as_deref());
    let (key, id) = (query.key()?, query.upload()?);
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    objects
        .abort_upload(key, id)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Makes a folder: the empty object `<prefix>`.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/folders",
    tag = "projects", operation_id = "makeBucketFolder",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path)),
    request_body = BucketNewFolder,
    responses((status = 204, description = "Made"),
              Problems<400>, Problems<403>, Problems<404>, Problems<503>))]
pub(crate) async fn make_folder(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    Json(request): Json<BucketNewFolder>,
) -> Result<StatusCode, ApiError> {
    if request.prefix.is_empty() || !prefix_valid(&request.prefix) {
        return Err(bad("`prefix` must name a folder and end in `/`."));
    }
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    objects
        .make_folder(&request.prefix)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moves or renames one object: copies it to the new key, then deletes the old one. An object that
/// has the key `to` is a `409` (`files.exists`), or is replaced with `replace`. One that changes
/// during the move stays, and is a `409` (`files.changed`).
///
/// It answers when both are done.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/moves",
    tag = "projects", operation_id = "moveBucketObject",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path)),
    request_body = BucketTransfer,
    responses((status = 204, description = "Moved"),
              Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<503>))]
pub(crate) async fn move_object(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    Json(request): Json<BucketTransfer>,
) -> Result<StatusCode, ApiError> {
    transfer_valid(&request)?;
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    objects
        .rename(&request.from, &request.to, request.replace)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Copies one object inside its bucket. An object that has the key `to` is a `409`
/// (`files.exists`), or is replaced with `replace`.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/copies",
    tag = "projects", operation_id = "copyBucketObject",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path)),
    request_body = BucketTransfer,
    responses((status = 204, description = "Copied"),
              Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<503>))]
pub(crate) async fn copy_object(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    Json(request): Json<BucketTransfer>,
) -> Result<StatusCode, ApiError> {
    transfer_valid(&request)?;
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    objects
        .copy(&request.from, &request.to, request.replace)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

fn transfer_valid(request: &BucketTransfer) -> Result<(), ApiError> {
    if !key_valid(&request.from) || !key_valid(&request.to) {
        return Err(bad("`from` and `to` must name objects, not folders."));
    }
    if request.from == request.to {
        return Err(bad("`to` is the object's own key."));
    }
    Ok(())
}

/// Deletes an object (`key`) or a folder and everything under it (`prefix`).
#[utoipa::path(delete, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/objects",
    tag = "projects", operation_id = "deleteBucketObjects",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, body = BucketDeleted),
              Problems<400>, Problems<403>, Problems<404>, Problems<503>))]
pub(crate) async fn delete(
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<BucketDeleted>, ApiError> {
    let query = Query::parse(query.as_deref());
    if query.key.is_some() {
        let key = query.key()?;
        let objects = open(&cluster, (&project, &store, &bucket), true).await?;
        objects
            .delete(key)
            .await
            .map_err(|e| stopped(&bucket, &e))?;
        return Ok(Json(BucketDeleted { objects: 1 }));
    }
    let prefix = folder_prefix(&query)?;
    let objects = open(&cluster, (&project, &store, &bucket), true).await?;
    let deleted = objects
        .delete_folder(prefix)
        .await
        .map_err(|e| stopped(&bucket, &e))?;
    Ok(Json(BucketDeleted { objects: deleted }))
}

#[cfg(test)]
mod tests {
    use rusty_s3::actions::ListObjectsV2;

    use super::*;

    #[test]
    fn keys_name_objects_and_prefixes_name_folders() {
        assert!(key_valid("a/b.txt"));
        for bad in ["", "a/", "a//b", "./a", "a/../b", "a\nb"] {
            assert!(!key_valid(bad), "{bad:?}");
        }
        assert!(key_valid(&"x".repeat(1024)));
        assert!(!key_valid(&"x".repeat(1025)));
        assert!(prefix_valid(""));
        assert!(prefix_valid("a/b/"));
        assert!(!prefix_valid("a"));
        assert!(!prefix_valid("/"));
    }

    fn page(xml: &str) -> ListObjectsV2Response {
        ListObjectsV2::parse_response(&format!(
            r#"<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">{xml}</ListBucketResult>"#
        ))
        .unwrap()
    }

    #[test]
    fn a_listing_has_folders_and_objects_but_not_the_folder_itself() {
        let listed = listing(
            "docs/",
            page(
                "<Contents><Key>docs/</Key><Size>0</Size></Contents>\
                 <Contents><Key>docs/a.txt</Key><Size>12</Size></Contents>\
                 <CommonPrefixes><Prefix>docs/img/</Prefix></CommonPrefixes>\
                 <IsTruncated>false</IsTruncated>",
            ),
        );
        assert_eq!(listed.folders, ["docs/img/"]);
        assert_eq!(
            listed.objects,
            [BucketObject {
                key: "docs/a.txt".to_owned(),
                size: 12,
                last_modified: None,
            }]
        );
        assert_eq!(listed.next, None);
    }

    #[test]
    fn the_next_page_is_the_gateway_s_token() {
        let listed = listing(
            "",
            page(
                "<Contents><Key>a</Key><Size>1</Size></Contents>\
                 <IsTruncated>true</IsTruncated><NextContinuationToken>t2</NextContinuationToken>",
            ),
        );
        assert_eq!(listed.next.as_deref(), Some("t2"));
    }
}
