//! A bucket's files: browse, download, preview, upload, make a folder, rename and delete, through
//! the store's S3 gateway (see [`crate::cluster::s3`]).
//!
//! Zeabur reads the store's access key from its Secret as the person for each request, so a
//! person who may not read the Secret cannot browse. A change also needs the right to update the
//! bucket's `Bucket` object, which kube-apiserver answers for the person: the gateway's key may do
//! everything in the bucket, so the person's own right decides. No answer carries the key.
//!
//! S3 has no folders. A folder is a key prefix that ends in `/` [s3-folders]; a listing groups the
//! keys under it (`list`), "make folder" writes the empty object `<prefix>/`, and deleting a
//! folder deletes every key under the prefix, a thousand at a time [s3-delete]. S3 cannot rename
//! either; a rename of one object copies it and deletes the old key [s3-copy]. Folders are not
//! renamed.
//!
//! An upload streams through the server. An object larger than [`PART`] bytes goes to the gateway
//! in parts of that size [s3-multipart], so the server holds at most one part of an upload. An
//! upload that does not end, also when the client goes away, is aborted, so the gateway keeps no
//! parts of it.
//!
//! [s3-folders]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-folders.html
//! [s3-delete]: https://docs.aws.amazon.com/AmazonS3/latest/API/API_DeleteObjects.html
//! [s3-copy]: https://docs.aws.amazon.com/AmazonS3/latest/API/API_CopyObject.html
//! [s3-multipart]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html

#![expect(
    unused_qualifications,
    reason = "utoipa's `path` macro expands `params(…)` to a qualified path"
)]

use axum::body::Body;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use futures_util::{Stream, TryStreamExt as _};
use opendal::options::{ListOptions, WriteOptions};
use opendal::{ErrorKind, Lister, Metadata, Operator, Writer};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use zeabur_core::problem::{Denied, Kind, MEDIA_TYPE as PROBLEM, Problem};
use zeabur_kube::Cluster;
use zeabur_modules::seaweedfs;

use crate::cluster::s3::{Keys, MAX_ANSWER, Said, Unanswered};
use crate::error::{ApiError, get_read, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::pods::files::disposition;
use crate::projects::backups::read_all;

/// The most keys a listing returns at once; the rest follow with `after`.
pub const MAX_KEYS: usize = 1000;
/// The size of each part of an upload sent in parts, in bytes; a smaller object is sent whole.
pub const PART: usize = 16 * 1024 * 1024;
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

/// A rename of one object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketMove {
    /// The object's key.
    pub from: String,
    /// Its new key; no object may have it.
    pub to: String,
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
}

#[derive(Debug, Default)]
struct Query {
    key: Option<String>,
    prefix: String,
    after: Option<String>,
    inline: bool,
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

/// A bucket of a store, and the operator that reaches it.
struct Place {
    operator: Operator,
    bucket: String,
}

impl Place {
    /// The problem of `error` from the gateway, for `what` in the bucket.
    fn refused(&self, what: &str) -> impl Fn(opendal::Error) -> ApiError + use<> {
        let bucket = self.bucket.clone();
        let what = what.to_owned();
        move |error| s3_problem(&error, &bucket, &what)
    }
}

/// Finds `bucket` of `store` in `project` and reads its key as the person; with `change`, also
/// asks kube-apiserver whether the person may update the `Bucket`.
async fn place(
    state: &AppState,
    cluster: &dyn Cluster,
    (project, store, bucket): (&str, &str, &str),
    change: bool,
) -> Result<Place, ApiError> {
    let failed = |e: zeabur_kube::ClusterError| {
        ApiError::from(e.into_problem(&format!("object storage of {project}")))
    };
    let reads = [
        &seaweedfs::SEAWEEDS,
        &seaweedfs::BUCKETS,
        &seaweedfs::CREDENTIALS,
    ];
    let mut unreadable = Vec::new();
    let read = read_all(cluster, reads, Some(project), &mut unreadable)
        .await
        .map_err(failed)?;
    if let Some(refused) = unreadable.into_iter().next() {
        let mut problem = Problem::from_kubernetes(
            refused.kubernetes,
            &format!("{} in project {project}", refused.resource),
        );
        if let Some(read) = reads
            .iter()
            .find(|r| r.resource().key() == refused.resource)
        {
            problem.deny(list_read(read.group, read.resource, Some(project)));
        }
        return Err(problem.into());
    }
    let Ok([stores, buckets, credentials]) = read else {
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
    let found = stores
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(store))
        .map(|s| seaweedfs::object_storage(project, s, &buckets, &credentials, &[]))
        .ok_or_else(not_found)?;
    let object = found
        .buckets
        .iter()
        .find(|b| b.s3_name == bucket)
        .ok_or_else(not_found)?;
    let connection = found.connection.ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Conflict,
            format!("Store {store} has no access key yet, so Zeabur cannot open its buckets."),
        ))
    })?;
    if change {
        may_change(cluster, project, &object.name, bucket).await?;
    }
    let keys = read_keys(cluster, project, store, &connection).await?;
    let endpoint = state.gateways.endpoint(&connection.host, connection.port);
    let operator = state
        .gateways
        .operator(&endpoint, bucket, &keys)
        .map_err(|e| {
            ApiError::from(Problem::new(
                Kind::Unavailable,
                format!("The store's S3 gateway could not be reached: {e}"),
            ))
        })?;
    Ok(Place {
        operator,
        bucket: bucket.to_owned(),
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
    let right = Denied {
        verb: "update".to_owned(),
        group: seaweedfs::BUCKETS.group.to_owned(),
        resource: seaweedfs::BUCKETS.resource.to_owned(),
        name: Some(name.to_owned()),
        namespace: Some(project.to_owned()),
    };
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
        .reveal_secret(project, &connection.secret)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("the access key of store {store}"),
                get_read("", "secrets", Some(project), &connection.secret),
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
                    connection.secret
                ),
            ))
        })
}

/// The problem of the gateway's `error` for `what` in `bucket`: the gateway's code and message
/// only, which name no key [s3-errors].
///
/// [s3-errors]: https://docs.aws.amazon.com/AmazonS3/latest/API/ErrorResponses.html
fn s3_problem(error: &opendal::Error, bucket: &str, what: &str) -> ApiError {
    let (kind, detail) = match Unanswered::of(error) {
        Some(Unanswered::Unreached(e)) => (
            Kind::Unavailable,
            format!("The store's S3 gateway could not be reached: {e}"),
        ),
        Some(Unanswered::BrokeOff(e)) => (
            Kind::Unavailable,
            format!("The S3 gateway's answer to {what} broke off: {e}"),
        ),
        Some(Unanswered::TooLong) => (
            Kind::Unavailable,
            format!("The S3 gateway's answer to {what} was longer than {MAX_ANSWER} bytes."),
        ),
        None => {
            let said = Said::of(error);
            let code = said.code.as_str();
            if error.kind() == ErrorKind::NotFound
                || matches!(code, "NoSuchKey" | "NoSuchBucket" | "NoSuchUpload")
            {
                (
                    Kind::NotFound,
                    format!("Bucket {bucket} has no {what}: {said}"),
                )
            } else if error.kind() == ErrorKind::PermissionDenied || code == "AccessDenied" {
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

/// The `Content-Type` a request gives the object, if it gives a valid one.
fn content_type(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|t| !t.is_empty() && t.len() <= 255)
        .map(str::to_owned)
}

/// The type of `content_type` when it is one of [`IMAGES`].
fn image_of(content_type: Option<&str>) -> Option<&'static str> {
    content_type.and_then(|t| IMAGES.into_iter().find(|i| t.eq_ignore_ascii_case(i)))
}

/// The last segment of `key`.
fn name_of(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// Every key under `prefix`, with no grouping by `/`.
async fn every_key(place: &Place, prefix: &str) -> Result<Lister, ApiError> {
    let options = ListOptions {
        recursive: true,
        ..ListOptions::default()
    };
    place
        .operator
        .lister_options(prefix, options)
        .await
        .map_err(place.refused("the listing"))
}

/// Lists one level of a bucket.
#[utoipa::path(get, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/objects",
    tag = "projects", operation_id = "listBucketObjects",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, body = BucketListing),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 503, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<BucketListing>, ApiError> {
    let query = Query::parse(query.as_deref());
    let prefix = query.prefix()?;
    let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), false).await?;
    let options = ListOptions {
        limit: Some(MAX_KEYS),
        start_after: query.after.clone(),
        ..ListOptions::default()
    };
    let lister = place
        .operator
        .lister_options(prefix, options)
        .await
        .map_err(place.refused("the listing"))?;
    let entries = lister.map_ok(opendal::Entry::into_parts);
    listing(prefix, query.after.as_deref(), entries)
        .await
        .map(Json)
        .map_err(place.refused("the listing"))
}

/// One level of a bucket from one page of the gateway: the `entries` listed under `prefix`
/// after `after`, sorted by key.
///
/// The gateway sends each page's folders before its objects, so the next page can only start
/// after the last key of a whole page. A page holds [`MAX_KEYS`] entries unless it is the last.
async fn listing(
    prefix: &str,
    after: Option<&str>,
    entries: impl Stream<Item = opendal::Result<(String, Metadata)>>,
) -> opendal::Result<BucketListing> {
    let mut entries = std::pin::pin!(entries);
    let mut folders = Vec::new();
    let mut objects = Vec::new();
    let mut last = String::new();
    let mut read = 0;
    while read < MAX_KEYS
        && let Some((path, metadata)) = entries.try_next().await?
    {
        read += 1;
        if path > last {
            last.clone_from(&path);
        }
        // A listing after a folder starts inside it, and the gateway names the folder again.
        if path == prefix || path == "/" || after.is_some_and(|after| path.as_str() <= after) {
            continue;
        }
        if path.ends_with('/') {
            folders.push(path);
        } else {
            objects.push(BucketObject {
                key: path,
                size: metadata.content_length(),
                last_modified: metadata.last_modified().map(|t| t.to_string()),
            });
        }
    }
    let more = read == MAX_KEYS && entries.try_next().await?.is_some();
    folders.sort_unstable();
    objects.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    Ok(BucketListing {
        prefix: prefix.to_owned(),
        folders,
        objects,
        next: more.then_some(last),
        limits: LIMITS,
    })
}

/// Counts what is under a prefix, up to `limits.count` objects.
#[utoipa::path(get, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/objects/count",
    tag = "projects", operation_id = "countBucketObjects",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, body = BucketCount),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 503, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn count(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<BucketCount>, ApiError> {
    let query = Query::parse(query.as_deref());
    let prefix = folder_prefix(&query)?;
    let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), false).await?;
    let mut keys = every_key(&place, prefix).await?;
    let mut count = BucketCount {
        objects: 0,
        bytes: 0,
        more: false,
    };
    while let Some(entry) = keys
        .try_next()
        .await
        .map_err(place.refused("the listing"))?
    {
        if count.objects == MAX_COUNT {
            count.more = true;
            break;
        }
        count.objects += 1;
        count.bytes += entry.metadata().content_length();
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
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 503, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn download(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let query = Query::parse(query.as_deref());
    let key = query.key()?;
    let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), false).await?;
    let refused = place.refused(&format!("object {key}"));
    let reader = place.operator.reader(key).await.map_err(&refused)?;
    let mut bytes = reader.into_bytes_stream(..).await.map_err(&refused)?;
    // The `GET` goes out here, so a missing object is a problem and not an empty download.
    let metadata = bytes.metadata().await.map_err(&refused)?;
    let mut response = Body::from_stream(bytes).into_response();
    let headers = response.headers_mut();
    if let Some(image) = image_of(metadata.content_type()).filter(|_| query.inline) {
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
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from(metadata.content_length()),
    );
    Ok(response)
}

/// An object as text, up to `limits.preview` bytes, or whether it is an image the page may show.
#[utoipa::path(get, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/object/preview",
    tag = "projects", operation_id = "previewBucketObject",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, body = BucketPreview),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 503, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn preview(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<BucketPreview>, ApiError> {
    let query = Query::parse(query.as_deref());
    let key = query.key()?;
    let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), false).await?;
    let refused = place.refused(&format!("object {key}"));
    let head = place.operator.stat(key).await.map_err(&refused)?;
    let size = head.content_length();
    let content_type = head.content_type().map(str::to_owned);
    let too_large = size > MAX_PREVIEW;
    let image = !too_large && image_of(content_type.as_deref()).is_some();
    let text = if too_large || image {
        None
    } else {
        let reader = place.operator.reader(key).await.map_err(&refused)?;
        let mut stream = reader.into_bytes_stream(..).await.map_err(&refused)?;
        let limit = usize::try_from(MAX_PREVIEW).unwrap_or(usize::MAX);
        let mut bytes = Vec::new();
        // The object can grow between the `HEAD` and the `GET`.
        while bytes.len() <= limit
            && let Some(chunk) = stream.try_next().await.map_err(|e| {
                ApiError::from(Problem::new(
                    Kind::Unavailable,
                    format!("The S3 gateway stopped sending object {key}: {e}"),
                ))
            })?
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

/// Uploads an object, replacing one with its key. An object larger than [`PART`] bytes goes to
/// the gateway in parts.
#[utoipa::path(put, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/object",
    tag = "projects", operation_id = "uploadBucketObject",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 204, description = "Written"),
              (status = 400, body = Problem, content_type = PROBLEM),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 503, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn upload(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let query = Query::parse(query.as_deref());
    let key = query.key()?;
    let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), true).await?;
    let refused = place.refused(&format!("the upload of {key}"));
    let options = WriteOptions {
        content_type: content_type(&headers),
        chunk: Some(PART),
        concurrent: 1,
        ..WriteOptions::default()
    };
    let writer = place
        .operator
        .writer_options(key, options)
        .await
        .map_err(&refused)?;
    let mut upload = Upload {
        writer: Some(writer),
        key: key.to_owned(),
    };
    let mut body = body.into_data_stream();
    loop {
        match body.try_next().await {
            Ok(Some(chunk)) => upload.write(chunk).await.map_err(&refused)?,
            Ok(None) => break upload.close().await.map_err(&refused)?,
            Err(e) => {
                return Err(bad(&format!(
                    "The upload of {key} stopped before its end: {e}"
                )));
            }
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The writer of an upload. An upload in parts keeps its parts on the gateway until it is
/// completed or aborted [s3-multipart], so an upload dropped before [`Upload::close`] is aborted.
struct Upload {
    writer: Option<Writer>,
    key: String,
}

impl Upload {
    async fn write(&mut self, chunk: axum::body::Bytes) -> opendal::Result<()> {
        match &mut self.writer {
            Some(writer) => writer.write(chunk).await,
            None => Ok(()),
        }
    }

    /// Completes the upload in its own task, so a dropped request cannot stop it halfway. An
    /// upload the gateway does not complete is aborted.
    async fn close(mut self) -> opendal::Result<()> {
        let Some(mut writer) = self.writer.take() else {
            return Ok(());
        };
        let key = std::mem::take(&mut self.key);
        let closing = tokio::spawn(async move {
            let closed = writer.close().await.map(drop);
            if closed.is_err() {
                abort(writer, &key).await;
            }
            closed
        });
        closing
            .await
            .map_err(|e| opendal::Error::new(ErrorKind::Unexpected, e.to_string()))?
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        let Some(writer) = self.writer.take() else {
            return;
        };
        let key = std::mem::take(&mut self.key);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            drop(runtime.spawn(async move { abort(writer, &key).await }));
        } else {
            tracing::warn!(key, "no runtime to abort an upload that did not end");
        }
    }
}

/// Aborts the upload of `key`; a failure is logged.
async fn abort(mut writer: Writer, key: &str) {
    if let Err(e) = writer.abort().await {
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
              (status = 400, body = Problem, content_type = PROBLEM),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 503, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn make_folder(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    Json(request): Json<BucketNewFolder>,
) -> Result<StatusCode, ApiError> {
    if request.prefix.is_empty() || !prefix_valid(&request.prefix) {
        return Err(bad("`prefix` must name a folder and end in `/`."));
    }
    let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), true).await?;
    place
        .operator
        .create_dir(&request.prefix)
        .await
        .map_err(place.refused(&format!("folder {}", request.prefix)))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Renames one object: copies it to the new key, then deletes the old one.
#[utoipa::path(post, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/moves",
    tag = "projects", operation_id = "renameBucketObject",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path)),
    request_body = BucketMove,
    responses((status = 204, description = "Renamed"),
              (status = 400, body = Problem, content_type = PROBLEM),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 409, body = Problem, content_type = PROBLEM),
              (status = 503, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn rename(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    Json(request): Json<BucketMove>,
) -> Result<StatusCode, ApiError> {
    if !key_valid(&request.from) || !key_valid(&request.to) {
        return Err(bad("`from` and `to` must name objects, not folders."));
    }
    if request.from == request.to {
        return Err(bad("`to` is the object's own key."));
    }
    let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), true).await?;
    match place.operator.stat(&request.to).await {
        Ok(_) => {
            return Err(Problem::new(
                Kind::Conflict,
                format!("Bucket {bucket} already has an object {}.", request.to),
            )
            .into());
        }
        // Only a definite "not found" frees the name; any other answer could hide an object the
        // copy would overwrite.
        Err(e) if e.kind() == ErrorKind::NotFound && Unanswered::of(&e).is_none() => {}
        Err(e) => return Err(place.refused(&format!("object {}", request.to))(e)),
    }
    let refused = place.refused(&format!("object {}", request.from));
    place
        .operator
        .copy(&request.from, &request.to)
        .await
        .map_err(&refused)?;
    place
        .operator
        .delete(&request.from)
        .await
        .map_err(&refused)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes an object (`key`) or a folder and everything under it (`prefix`).
#[utoipa::path(delete, path = "/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/objects",
    tag = "projects", operation_id = "deleteBucketObjects",
    params(("project" = crate::rules::ProjectName, Path), ("store" = String, Path),
           ("bucket" = String, Path), BucketParams),
    responses((status = 200, body = BucketDeleted),
              (status = 400, body = Problem, content_type = PROBLEM),
              (status = 403, body = Problem, content_type = PROBLEM),
              (status = 404, body = Problem, content_type = PROBLEM),
              (status = 503, body = Problem, content_type = PROBLEM)))]
pub(crate) async fn delete(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, store, bucket)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<BucketDeleted>, ApiError> {
    let query = Query::parse(query.as_deref());
    if query.key.is_some() {
        let key = query.key()?;
        let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), true).await?;
        place
            .operator
            .delete(key)
            .await
            .map_err(place.refused(&format!("object {key}")))?;
        return Ok(Json(BucketDeleted { objects: 1 }));
    }
    let prefix = folder_prefix(&query)?;
    let place = place(&state, cluster.as_ref(), (&project, &store, &bucket), true).await?;
    let refused = place.refused("the delete");
    let mut keys = every_key(&place, prefix).await?;
    // The deleter sends a `DeleteObjects` for each thousand keys [s3-delete].
    let mut deleter = place.operator.deleter().await.map_err(&refused)?;
    let mut objects = 0;
    while let Some(entry) = keys
        .try_next()
        .await
        .map_err(place.refused("the listing"))?
    {
        deleter.delete(entry.path()).await.map_err(&refused)?;
        objects += 1;
    }
    deleter.close().await.map_err(&refused)?;
    Ok(Json(BucketDeleted { objects }))
}

#[cfg(test)]
mod tests {
    use opendal::MetadataBuilder;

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

    fn listed(path: &str) -> (String, Metadata) {
        let metadata = if path.ends_with('/') {
            MetadataBuilder::dir().build()
        } else {
            MetadataBuilder::file(12).build()
        };
        (path.to_owned(), metadata)
    }

    #[tokio::test]
    async fn a_listing_has_folders_and_objects_but_not_the_folder_itself() {
        let entries = ["docs/img/", "docs/", "docs/a.txt"].map(listed).map(Ok);
        let page = listing("docs/", None, futures_util::stream::iter(entries))
            .await
            .unwrap();
        assert_eq!(page.folders, ["docs/img/"]);
        assert_eq!(
            page.objects,
            [BucketObject {
                key: "docs/a.txt".to_owned(),
                size: 12,
                last_modified: None,
            }]
        );
        assert_eq!(page.next, None);
    }

    #[tokio::test]
    async fn the_next_page_starts_after_a_whole_page_of_the_gateway() {
        // A page of the gateway with the folder's own marker and 999 objects, then a page that
        // lists its folders before its objects.
        let first = std::iter::once("docs/".to_owned())
            .chain((0..MAX_KEYS - 1).map(|i| format!("docs/a{i:04}")))
            .map(|key| Ok(listed(&key)));
        let second = || {
            ["docs/z1/", "docs/z2/", "docs/b0", "docs/b1"]
                .map(listed)
                .map(Ok)
        };
        let entries = first.chain(second());
        let page = listing("docs/", None, futures_util::stream::iter(entries))
            .await
            .unwrap();
        assert_eq!(page.folders, Vec::<String>::new());
        assert_eq!(page.objects.len(), MAX_KEYS - 1);
        assert_eq!(page.next.as_deref(), Some("docs/a0998"));

        let next = listing(
            "docs/",
            Some("docs/a0998"),
            futures_util::stream::iter(second()),
        )
        .await
        .unwrap();
        assert_eq!(next.folders, ["docs/z1/", "docs/z2/"]);
        let keys: Vec<&str> = next.objects.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, ["docs/b0", "docs/b1"]);
        assert_eq!(next.next, None);
    }

    #[tokio::test]
    async fn a_last_page_that_is_full_has_no_next() {
        let entries: Vec<_> = (0..MAX_KEYS)
            .map(|i| Ok(listed(&format!("k{i:04}"))))
            .collect();
        let page = listing("", None, futures_util::stream::iter(entries))
            .await
            .unwrap();
        assert_eq!(page.objects.len(), MAX_KEYS);
        assert_eq!(page.next, None);
    }
}
