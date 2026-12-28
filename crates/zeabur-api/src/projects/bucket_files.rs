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
//! S3 has no folders. A folder is a key prefix that ends in `/` [s3-folders]; a listing groups the
//! keys under it (`list`), "make folder" writes the empty object `<prefix>/`, and deleting a
//! folder deletes every key under the prefix, a thousand at a time [s3-delete]. S3 cannot move
//! either; a move of one object copies it and deletes the old key [s3-copy]. Folders are neither
//! moved nor copied.
//!
//! A write that is not to replace an object carries `If-None-Match: *`, and the delete that ends a
//! move carries `If-Match` with the version that was there before the copy [s3-conditional], so
//! neither takes what another client writes meanwhile. `SeaweedFS` checks an upload's condition
//! from 3.97 on, and those of a copy and a delete from 4.18 on. An older one ignores them, so
//! Zeabur also looks for the object before it writes.
//!
//! An upload streams through the server. An object larger than [`PART`] bytes goes to the gateway
//! in parts of that size [s3-multipart], so the server holds at most one part of an upload. An
//! upload that does not end is aborted, so the gateway keeps no parts of it. As the AWS CLI and
//! rclone do, a completion without an answer is sent again before that. A gateway that assembled
//! the parts already answers the abort with `NoSuchUpload` and keeps the object.
//!
//! [s3-folders]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-folders.html
//! [s3-delete]: https://docs.aws.amazon.com/AmazonS3/latest/API/API_DeleteObjects.html
//! [s3-copy]: https://docs.aws.amazon.com/AmazonS3/latest/API/API_CopyObject.html
//! [s3-conditional]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-requests.html
//! [s3-multipart]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::RawQuery;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use futures_util::TryStreamExt as _;
use rusty_s3::S3Action;
use rusty_s3::actions::{
    AbortMultipartUpload, CompleteMultipartUpload, CreateMultipartUpload, DeleteObject,
    DeleteObjects, DeleteObjectsResponse, GetObject, HeadObject, ListObjectsV2,
    ListObjectsV2Response, ObjectIdentifier, PutObject, UploadPart,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::Cluster;
use zeabur_kube::forward::{NoPod, ready_pod};
use zeabur_modules::seaweedfs;

use crate::cluster::s3::{Failed, Forward, Gateway, Keys, MAX_ANSWER, Said, Signed, WriteResult};
use crate::error::{ApiError, Problems, get_read, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::pods::files::{disposition, refuse};
use crate::projects::backups::read_all;
use crate::settings::ServiceAddress;

/// The most keys a listing returns at once; the rest follow with `after`.
pub const MAX_KEYS: usize = 1000;
/// The size of each part of an upload sent in parts, in bytes; a smaller object is sent whole.
pub const PART: usize = 16 * 1024 * 1024;
/// The largest object shown as text or as an image, in bytes.
pub const MAX_PREVIEW: u64 = 1_000_000;
/// How long the gateway may take for a copy, which reads and writes the whole object.
const COPY_TIME: Duration = Duration::from_mins(10);
/// How often the completion of an upload is sent, as botocore does by default.
const COMPLETE_TRIES: u32 = 3;
/// The wait before the second try; the one before the third is twice as long.
const COMPLETE_WAIT: Duration = Duration::from_millis(200);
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
}

#[derive(Debug, Default)]
struct Query {
    key: Option<String>,
    prefix: String,
    after: Option<String>,
    inline: bool,
    replace: bool,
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
                _ => {}
            }
        }
        parsed
    }

    fn key(&self) -> Result<&str, ApiError> {
        self.key
            .as_deref()
            .filter(|key| key_valid(key))
            .ok_or_else(|| bad("`key` must name an object: not empty, not ending in `/`."))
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

/// What `HeadObject` says of an object.
struct Head {
    size: u64,
    content_type: Option<String>,
    /// Its version, as `If-Match` takes it.
    etag: Option<String>,
}

/// A bucket of a store, at its gateway.
struct Place {
    gateway: Gateway,
    bucket: String,
}

impl Place {
    /// The problem of `error` from the gateway, for `what` in the bucket.
    fn refused(&self, what: &str) -> impl Fn(Failed) -> ApiError + use<> {
        let bucket = self.bucket.clone();
        let what = what.to_owned();
        move |error| s3_problem(&error, &bucket, &what)
    }

    /// One page of the keys under `prefix`, after `token`: grouped by `/` with `folders`, else
    /// every key under it.
    async fn page(
        &self,
        prefix: &str,
        token: Option<&str>,
        folders: bool,
    ) -> Result<ListObjectsV2Response, Failed> {
        let mut list = ListObjectsV2::new(&self.gateway.bucket, Some(&self.gateway.keys));
        list.with_prefix(prefix);
        list.with_max_keys(MAX_KEYS);
        if folders {
            list.with_delimiter("/");
        }
        if let Some(token) = token {
            list.with_continuation_token(token);
        }
        self.gateway
            .parse(Signed::new(list), Vec::new(), ListObjectsV2::parse_response)
            .await
    }

    async fn head(&self, key: &str) -> Result<Head, Failed> {
        let head = HeadObject::new(&self.gateway.bucket, Some(&self.gateway.keys), key);
        let (headers, _) = self.gateway.read(Signed::new(head), Vec::new()).await?;
        let size = length_of(&headers)
            .ok_or_else(|| Failed::Garbled("the answer has no Content-Length".to_owned()))?;
        Ok(Head {
            size,
            content_type: content_type(&headers),
            etag: etag(&headers),
        })
    }

    /// Refused when the bucket has an object `key`.
    async fn free(&self, key: &str) -> Result<(), ApiError> {
        match self.head(key).await {
            Ok(_) => Err(self.taken(key)),
            // Only a definite "not found" frees the name; any other answer could hide an object
            // the write would replace.
            Err(Failed::Refused { status, .. }) if status == StatusCode::NOT_FOUND => Ok(()),
            Err(e) => Err(self.refused(&format!("object {key}"))(e)),
        }
    }

    fn taken(&self, key: &str) -> ApiError {
        refuse(
            Kind::Conflict,
            &format!("Bucket {} already has an object {key}.", self.bucket),
            "exists",
            &[("path", key)],
        )
    }
}

/// Finds `bucket` of `store` in `project` and reads its key as the person; with `change`, also
/// asks kube-apiserver whether the person may update the `Bucket`.
async fn place(
    person: &Arc<dyn Cluster>,
    (project, store, bucket): (&str, &str, &str),
    change: bool,
) -> Result<Place, ApiError> {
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
    let gateway =
        Gateway::new(&connection.host, connection.port, bucket, keys, forward).map_err(|e| {
            ApiError::from(Problem::new(
                Kind::Unavailable,
                format!("The store's S3 gateway could not be reached: {e}"),
            ))
        })?;
    Ok(Place {
        gateway,
        bucket: bucket.to_owned(),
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

/// The problem of the gateway's `error` for `what` in `bucket`: the gateway's code and message
/// only, which name no key [s3-errors].
///
/// [s3-errors]: https://docs.aws.amazon.com/AmazonS3/latest/API/ErrorResponses.html
fn s3_problem(error: &Failed, bucket: &str, what: &str) -> ApiError {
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
            if *status == StatusCode::NOT_FOUND
                || matches!(code, "NoSuchKey" | "NoSuchBucket" | "NoSuchUpload")
            {
                (
                    Kind::NotFound,
                    format!("Bucket {bucket} has no {what}: {said}"),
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
    Problem::new(kind, detail.trim_end_matches([' ', ':']).to_owned()).into()
}

/// Whether the gateway refused a request because its `If-Match` or `If-None-Match` did not hold.
fn unmet(error: &Failed) -> bool {
    matches!(error, Failed::Refused { status, said }
        if *status == StatusCode::PRECONDITION_FAILED || said.code == "PreconditionFailed")
}

/// The `Content-Type` a request or an answer gives the object, if it gives a valid one.
fn content_type(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|t| !t.is_empty() && t.len() <= 255)
        .map(str::to_owned)
}

/// The `ETag` of an answer.
fn etag(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// The `Content-Length` of an answer.
fn length_of(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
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
    let place = place(&cluster, (&project, &store, &bucket), false).await?;
    let page = place
        .page(prefix, query.after.as_deref(), true)
        .await
        .map_err(place.refused("the listing"))?;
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
    let place = place(&cluster, (&project, &store, &bucket), false).await?;
    let mut count = BucketCount {
        objects: 0,
        bytes: 0,
        more: false,
    };
    let mut token = None;
    'pages: loop {
        let page = place
            .page(prefix, token.as_deref(), false)
            .await
            .map_err(place.refused("the listing"))?;
        for object in page.contents {
            if count.objects == MAX_COUNT {
                count.more = true;
                break 'pages;
            }
            count.objects += 1;
            count.bytes += object.size.unwrap_or_default();
        }
        match page.next_continuation_token {
            Some(next) => token = Some(next),
            None => break,
        }
    }
    Ok(Json(count))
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
    let place = place(&cluster, (&project, &store, &bucket), false).await?;
    let get = GetObject::new(&place.gateway.bucket, Some(&place.gateway.keys), key);
    let (parts, bytes) = place
        .gateway
        .send(Signed::new(get), Vec::new())
        .await
        .map_err(place.refused(&format!("object {key}")))?
        .into_parts();
    let mut response = Body::from_stream(bytes).into_response();
    let headers = response.headers_mut();
    if let Some(image) = image_of(content_type(&parts.headers).as_deref()).filter(|_| query.inline)
    {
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
    if let Some(length) = length_of(&parts.headers) {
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
    let place = place(&cluster, (&project, &store, &bucket), false).await?;
    let refused = place.refused(&format!("object {key}"));
    let Head {
        size, content_type, ..
    } = place.head(key).await.map_err(&refused)?;
    let too_large = size > MAX_PREVIEW;
    let image = !too_large && image_of(content_type.as_deref()).is_some();
    let text = if too_large || image {
        None
    } else {
        let get = GetObject::new(&place.gateway.bucket, Some(&place.gateway.keys), key);
        let mut stream = place
            .gateway
            .send(Signed::new(get), Vec::new())
            .await
            .map_err(&refused)?
            .into_body();
        let limit = usize::try_from(MAX_PREVIEW).unwrap_or(usize::MAX);
        let mut bytes = Vec::new();
        // The object can grow between the `HEAD` and the `GET`.
        while bytes.len() <= limit
            && let Some(chunk) = stream.try_next().await.map_err(&refused)?
        {
            bytes.extend_from_slice(&chunk);
        }
        (bytes.len() <= limit && !bytes.contains(&0))
            .then(|| String::from_utf8(bytes).ok())
            .flatten()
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

/// Uploads an object. One that has its key is a `409` (`files.exists`), or is replaced with
/// `replace=true`.
///
/// An object larger than [`PART`] bytes goes to the gateway in parts.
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
    let place = place(&cluster, (&project, &store, &bucket), true).await?;
    if !query.replace {
        place.free(key).await?;
    }
    let refused = place.refused(&format!("the upload of {key}"));
    let mut upload = Upload {
        gateway: place.gateway.clone(),
        key: key.to_owned(),
        content_type: content_type(&headers),
        replace: query.replace,
        held: Held::default(),
        started: None,
    };
    let mut body = body.into_data_stream();
    loop {
        match body.try_next().await {
            Ok(Some(chunk)) => upload.write(chunk).await.map_err(&refused)?,
            Ok(None) => break,
            Err(e) => {
                return Err(bad(&format!(
                    "The upload of {key} stopped before its end: {e}"
                )));
            }
        }
    }
    upload.close().await.map_err(|e| {
        if unmet(&e) {
            return place.taken(key);
        }
        if matches!(&e, Failed::Refused { status, .. } if *status != StatusCode::OK) {
            return refused(e);
        }
        let problem = refused(e).0;
        refuse(
            problem.kind,
            &problem.detail,
            "uploadFailed",
            &[("path", key)],
        )
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets `action` write only a key that has no object, unless it is to `replace` one.
fn only_new<'a>(action: &mut impl S3Action<'a>, replace: bool) {
    if !replace {
        action.headers_mut().insert("if-none-match", "*");
    }
}

/// The bytes of an upload not yet sent.
#[derive(Default)]
struct Held {
    chunks: std::collections::VecDeque<Bytes>,
    len: usize,
}

impl Held {
    fn push(&mut self, chunk: Bytes) {
        self.len += chunk.len();
        self.chunks.push_back(chunk);
    }

    /// The first `n` bytes, or all when fewer are held.
    fn take(&mut self, n: usize) -> Vec<Bytes> {
        let mut taken = Vec::new();
        let mut left = n;
        while left > 0
            && let Some(mut chunk) = self.chunks.pop_front()
        {
            if chunk.len() > left {
                self.chunks.push_front(chunk.split_off(left));
            }
            left -= chunk.len();
            self.len -= chunk.len();
            taken.push(chunk);
        }
        taken
    }
}

/// An upload in parts: its ID and the tag of each part sent [s3-multipart].
struct Started {
    id: String,
    tags: Vec<String>,
}

/// An upload. One in parts keeps its parts on the gateway until it is completed or aborted
/// [s3-multipart], so an upload dropped before [`Upload::close`] is aborted.
struct Upload {
    gateway: Gateway,
    key: String,
    content_type: Option<String>,
    replace: bool,
    held: Held,
    started: Option<Started>,
}

impl Upload {
    /// Holds `chunk`, and sends each whole part once more than [`PART`] bytes are held.
    async fn write(&mut self, chunk: Bytes) -> Result<(), Failed> {
        self.held.push(chunk);
        while self.held.len > PART {
            if self.started.is_none() {
                let mut create = CreateMultipartUpload::new(
                    &self.gateway.bucket,
                    Some(&self.gateway.keys),
                    &self.key,
                );
                if let Some(kind) = &self.content_type {
                    create.headers_mut().insert("content-type", kind.clone());
                }
                let created = self
                    .gateway
                    .parse(
                        Signed::new(create),
                        Vec::new(),
                        CreateMultipartUpload::parse_response,
                    )
                    .await?;
                self.started = Some(Started {
                    id: created.upload_id().to_owned(),
                    tags: Vec::new(),
                });
            }
            let part = self.held.take(PART);
            if let Some(started) = &mut self.started {
                started
                    .tags
                    .push(send_part(&self.gateway, &self.key, started, part).await?);
            }
        }
        Ok(())
    }

    /// Sends the object whole, or completes the upload in its own task, so a dropped request
    /// cannot stop it halfway. An upload the gateway does not complete is aborted.
    async fn close(mut self) -> Result<(), Failed> {
        let rest = self.held.take(self.held.len);
        let Some(mut started) = self.started.take() else {
            let mut put = PutObject::new(&self.gateway.bucket, Some(&self.gateway.keys), &self.key);
            if let Some(kind) = &self.content_type {
                put.headers_mut().insert("content-type", kind.clone());
            }
            only_new(&mut put, self.replace);
            return self.gateway.read(Signed::new(put), rest).await.map(drop);
        };
        let gateway = self.gateway.clone();
        let key = std::mem::take(&mut self.key);
        let replace = self.replace;
        let closing = tokio::spawn(async move {
            let completed = complete(&gateway, &key, &mut started, rest, replace).await;
            if completed.is_err() {
                abort(&gateway, &key, &started.id).await;
            }
            completed
        });
        closing
            .await
            .map_err(|e| Failed::Unreached(e.to_string()))?
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        let Some(started) = self.started.take() else {
            return;
        };
        let gateway = self.gateway.clone();
        let key = std::mem::take(&mut self.key);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            drop(runtime.spawn(async move { abort(&gateway, &key, &started.id).await }));
        } else {
            tracing::warn!(key, "no runtime to abort an upload that did not end");
        }
    }
}

/// Sends the next part of `started` and returns its tag.
async fn send_part(
    gateway: &Gateway,
    key: &str,
    started: &Started,
    part: Vec<Bytes>,
) -> Result<String, Failed> {
    let number = u16::try_from(started.tags.len() + 1)
        .map_err(|e| Failed::Garbled(format!("an upload has at most 10,000 parts: {e}")))?;
    let send = UploadPart::new(
        &gateway.bucket,
        Some(&gateway.keys),
        key,
        number,
        &started.id,
    );
    let (headers, _) = gateway.read(Signed::new(send), part).await?;
    etag(&headers).ok_or_else(|| Failed::Garbled("the answer to a part has no ETag".to_owned()))
}

/// Sends the last part of `started`, then completes it, in up to [`COMPLETE_TRIES`] tries.
async fn complete(
    gateway: &Gateway,
    key: &str,
    started: &mut Started,
    rest: Vec<Bytes>,
    replace: bool,
) -> Result<(), Failed> {
    if !rest.is_empty() {
        let tag = send_part(gateway, key, started, rest).await?;
        started.tags.push(tag);
    }
    let mut complete = CompleteMultipartUpload::new(
        &gateway.bucket,
        Some(&gateway.keys),
        key,
        &started.id,
        started.tags.iter().map(String::as_str),
    );
    only_new(&mut complete, replace);
    let mut tries = 1;
    loop {
        let error = match completed(gateway, complete.clone()).await {
            Err(e) if tries < COMPLETE_TRIES && may_pass(&e) => e,
            done => return done,
        };
        tracing::info!(key, %error, "completing an upload again");
        tokio::time::sleep(COMPLETE_WAIT * tries).await;
        tries += 1;
    }
}

/// Sends `complete` once. S3 can answer a completion that fails with 200 and an `<Error>`
/// [s3-complete].
///
/// [s3-complete]: https://docs.aws.amazon.com/AmazonS3/latest/API/API_CompleteMultipartUpload.html
async fn completed<'a, E>(
    gateway: &Gateway,
    complete: CompleteMultipartUpload<'a, E>,
) -> Result<(), Failed>
where
    E: Iterator<Item = &'a str> + Clone,
{
    let signed = Signed::new(complete.clone());
    let (_, answer) = gateway.read(signed, vec![complete.body().into()]).await?;
    match WriteResult::read(&answer) {
        Some(WriteResult::Completed) => Ok(()),
        Some(WriteResult::Error(said)) => Err(Failed::Refused {
            status: StatusCode::OK,
            said,
        }),
        Some(WriteResult::Copied) | None => Err(Failed::Garbled(
            "missing or invalid upload result".to_owned(),
        )),
    }
}

/// Whether the same request may pass later: no whole answer came, or one that botocore retries
/// [botocore-retries]. It also retries an `<Error>` with 200.
///
/// [botocore-retries]: https://github.com/boto/botocore/blob/develop/botocore/retries/standard.py
const fn may_pass(error: &Failed) -> bool {
    match error {
        Failed::Refused { status, .. } => {
            matches!(status.as_u16(), 200 | 429 | 500 | 502 | 503 | 504)
        }
        Failed::Unreached(_) | Failed::BrokeOff(_) | Failed::TooLong | Failed::Garbled(_) => true,
    }
}

/// Aborts the upload `id` of `key`; a failure is logged.
async fn abort(gateway: &Gateway, key: &str, id: &str) {
    let abort = AbortMultipartUpload::new(&gateway.bucket, Some(&gateway.keys), key, id);
    if let Err(e) = gateway.read(Signed::new(abort), Vec::new()).await {
        tracing::warn!(key, error = %e, "the gateway kept the parts of a failed upload");
    }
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
    let place = place(&cluster, (&project, &store, &bucket), true).await?;
    let put = PutObject::new(
        &place.gateway.bucket,
        Some(&place.gateway.keys),
        &request.prefix,
    );
    place
        .gateway
        .read(Signed::new(put), Vec::new())
        .await
        .map_err(place.refused(&format!("folder {}", request.prefix)))?;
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
    let place = place(&cluster, (&project, &store, &bucket), true).await?;
    let BucketTransfer { from, to, .. } = &request;
    let refused = place.refused(&format!("object {from}"));
    let version = place
        .head(from)
        .await
        .and_then(|head| {
            head.etag
                .ok_or_else(|| Failed::Garbled("the answer has no ETag".to_owned()))
        })
        .map_err(&refused)?;
    copy(&place, &request).await?;
    let mut delete = DeleteObject::new(&place.gateway.bucket, Some(&place.gateway.keys), from);
    delete.headers_mut().insert("if-match", version);
    place
        .gateway
        .read(Signed::new(delete), Vec::new())
        .await
        .map_err(|e| {
            if unmet(&e) {
                refuse(
                    Kind::Conflict,
                    &format!("{from} changed during the move, so it was not deleted. The version that was moved is at {to}."),
                    "changed",
                    &[("path", from), ("to", to)],
                )
            } else {
                refused(e)
            }
        })?;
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
    let place = place(&cluster, (&project, &store, &bucket), true).await?;
    copy(&place, &request).await?;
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

async fn copy(place: &Place, request: &BucketTransfer) -> Result<(), ApiError> {
    if !request.replace {
        place.free(&request.to).await?;
    }
    // `x-amz-copy-source` is `/<bucket>/<key>`, URL-encoded [s3-copy]: the path of the source's
    // path-style address.
    let source = place.gateway.bucket.object_url(&request.from);
    let mut copy = PutObject::new(
        &place.gateway.bucket,
        Some(&place.gateway.keys),
        &request.to,
    );
    copy.headers_mut()
        .insert("x-amz-copy-source", source.path().to_owned());
    only_new(&mut copy, request.replace);
    let reply = place
        .gateway
        .read(Signed::new(copy).wait(COPY_TIME), Vec::new())
        .await;
    let error = match reply {
        Ok((_, answer)) => match WriteResult::read(&answer) {
            Some(WriteResult::Copied) => return Ok(()),
            Some(WriteResult::Error(said)) => Failed::Refused {
                status: StatusCode::OK,
                said,
            },
            Some(WriteResult::Completed) | None => {
                Failed::Garbled("missing or invalid copy result".to_owned())
            }
        },
        Err(e) => e,
    };
    if unmet(&error) {
        return Err(place.taken(&request.to));
    }
    let problem = s3_problem(&error, &place.bucket, &format!("object {}", request.from));
    let to = &request.to;
    if let Failed::Refused { status, .. } = error {
        if status != StatusCode::OK {
            return Err(problem);
        }
        return Err(refuse(
            problem.0.kind,
            &problem.0.detail,
            "copyRefused",
            &[],
        ));
    }
    Err(refuse(
        Kind::Unavailable,
        &format!(
            "The gateway didn't confirm the copy. The original was kept. Compare {to} with {} before retrying. {}",
            request.from, problem.0.detail
        ),
        "copyUnknown",
        &[("from", &request.from), ("to", to)],
    ))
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
        let place = place(&cluster, (&project, &store, &bucket), true).await?;
        let delete = DeleteObject::new(&place.gateway.bucket, Some(&place.gateway.keys), key);
        place
            .gateway
            .read(Signed::new(delete), Vec::new())
            .await
            .map_err(place.refused(&format!("object {key}")))?;
        return Ok(Json(BucketDeleted { objects: 1 }));
    }
    let prefix = folder_prefix(&query)?;
    let place = place(&cluster, (&project, &store, &bucket), true).await?;
    let mut objects = 0;
    let mut token = None;
    loop {
        let page = place
            .page(prefix, token.as_deref(), false)
            .await
            .map_err(place.refused("the listing"))?;
        let keys: Vec<ObjectIdentifier> = page
            .contents
            .into_iter()
            .map(|o| ObjectIdentifier::new(o.key))
            .collect();
        if !keys.is_empty() {
            delete_keys(&place, &keys)
                .await
                .map_err(place.refused("the delete"))?;
            objects += keys.len() as u64;
        }
        match page.next_continuation_token {
            Some(next) => token = Some(next),
            None => break,
        }
    }
    Ok(Json(BucketDeleted { objects }))
}

/// Deletes up to [`MAX_KEYS`] `keys` in one `DeleteObjects` [s3-delete], which needs the body's
/// `Content-MD5`.
async fn delete_keys(place: &Place, keys: &[ObjectIdentifier]) -> Result<(), Failed> {
    let mut delete = DeleteObjects::new(
        &place.gateway.bucket,
        Some(&place.gateway.keys),
        keys.iter(),
    );
    delete.set_quiet(true);
    let signed = Signed::new(delete.clone());
    let (body, md5) = delete.body_with_md5();
    let deleted = place
        .gateway
        .parse(
            signed.header("content-md5", md5),
            vec![body.into()],
            DeleteObjectsResponse::parse,
        )
        .await?;
    deleted.errors.into_iter().next().map_or(Ok(()), |e| {
        Err(Failed::Refused {
            status: StatusCode::OK,
            said: Said {
                code: e.code,
                message: format!("{}: {}", e.key, e.message),
            },
        })
    })
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn held_bytes_come_out_in_parts_of_the_size_asked() {
        let mut held = Held::default();
        held.push(Bytes::from_static(b"abc"));
        held.push(Bytes::from_static(b"de"));
        let part: Vec<u8> = held.take(4).concat();
        assert_eq!(part, b"abcd");
        assert_eq!(held.len, 1);
        assert_eq!(held.take(4).concat(), b"e");
        assert_eq!(held.len, 0);
    }
}
