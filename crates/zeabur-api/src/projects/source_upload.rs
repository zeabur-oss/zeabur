//! `/projects/{p}/build-runs/{r}/source`: uploads a folder to the registry for the `BuildRun` that
//! waits for it ([`zeabur_registry::push`]), in chunks.
//!
//! No request carries more than one chunk, so none takes long and no proxy cuts it off. The client
//! starts an upload, sends the chunks in order and ends it with the folder's digest. Zeabur keeps
//! nothing between two requests.
//!
//! Zeabur acts as the person in every request: it reads the `BuildRun` and the upload Secret the
//! controller wrote with the person's own rights, so whoever may not read that Secret cannot
//! upload. The push trusts the CA that the catalog component providing the registry names in
//! `provides.registry.ca` (`crate::images::published_ca`), also read as the person. The token goes
//! into no answer and no log. The build starts once the controller finds the folder in the
//! registry.

use axum::body::Body;
use axum::extract::{RawQuery, State};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_model::ObjectReference;
use zeabur_model::image::{Reference, registry_name};
use zeabur_modules::zeabur_builder::BUILD_RUNS;
use zeabur_modules::zeabur_builder::phases::BuildRun;
use zeabur_registry::push::{
    BuildRegistry, MAX_CHUNK, MAX_LAYER, PushError, Session, Target, artifact,
};

use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// An upload of a folder under way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceUpload {
    /// Pass it to the next request. Each answer gives a new one.
    pub upload: String,
}

/// An upload of a folder that was started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceUploadStart {
    /// Pass it to the next request.
    pub upload: String,
    /// The size of each chunk but the last, in bytes.
    pub chunk_size: usize,
}

/// A folder whose chunks are all sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceCompletion {
    /// The `upload` of the last chunk's answer.
    pub upload: String,
    /// The packed folder's digest: `sha256:` and 64 hexadecimal digits.
    pub digest: String,
    /// The packed folder's size in bytes.
    pub size: u64,
}

/// The folder as pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UploadedSource {
    /// The `BuildRun` that builds it.
    pub origin: ObjectReference,
    /// The artifact's manifest digest, the revision of the `BuildRun`.
    pub digest: String,
    /// The compressed size.
    pub size: u64,
}

/// The parameters of an upload's requests.
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ChunkParams {
    /// The `upload` of the answer before.
    upload: String,
    /// Where the chunk begins in the packed folder, in bytes.
    start: u64,
}

fn parameter(query: Option<&str>, name: &str) -> Option<String> {
    form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find_map(|(k, v)| (k == name).then(|| v.into_owned()))
        .filter(|value| !value.is_empty())
}

fn session(upload: &str) -> Result<Session, ApiError> {
    Session::parse(upload).ok_or_else(|| bad("`upload` is not one that Zeabur answered."))
}

/// Starts the upload of a folder, a gzip tar of at most 256 MiB.
///
/// Send the folder in chunks of `chunkSize` bytes, one after the other (`uploadBuildSourceChunk`),
/// then end the upload (`completeBuildSource`). The `BuildRun` must have `takesUpload`. The upload
/// goes to the build registry that an administrator set (`builds.registry`), which must be the one
/// the token is for. The registry removes an upload that is not ended.
#[utoipa::path(post, path = "/api/v1/projects/{project}/build-runs/{run}/source/uploads", tag = "projects",
    operation_id = "startBuildSource",
    params(("project" = crate::rules::ProjectName, Path), ("run" = String, Path)),
    responses((status = 200, body = SourceUploadStart),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<503>))]
pub(crate) async fn start(
    Person(cluster): Person,
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
) -> Result<Json<SourceUploadStart>, ApiError> {
    let waiting = read_run(cluster.as_ref(), &project, &run).await?;
    let (target, _) = issued_target(cluster.as_ref(), &state, &project, &waiting).await?;
    let started = state
        .pusher
        .start(&target)
        .await
        .map_err(|e| push_problem(&e))?;
    Ok(Json(SourceUploadStart {
        upload: started.session.into_text(),
        chunk_size: started.chunk,
    }))
}

/// Sends the next chunk of a folder. A chunk whose answer was lost can be sent again.
#[utoipa::path(put, path = "/api/v1/projects/{project}/build-runs/{run}/source/uploads/chunk", tag = "projects",
    operation_id = "uploadBuildSourceChunk",
    params(("project" = crate::rules::ProjectName, Path), ("run" = String, Path), ChunkParams),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 200, body = SourceUpload),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<503>))]
pub(crate) async fn chunk(
    Person(cluster): Person,
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    body: Body,
) -> Result<Json<SourceUpload>, ApiError> {
    let query = query.as_deref();
    let upload = session(&parameter(query, "upload").unwrap_or_default())?;
    let start = parameter(query, "start")
        .and_then(|start| start.parse::<u64>().ok())
        .filter(|start| *start < MAX_LAYER)
        .ok_or_else(|| bad("`start` must be where the chunk begins in the folder."))?;
    let waiting = read_run(cluster.as_ref(), &project, &run).await?;
    let (target, _) = issued_target(cluster.as_ref(), &state, &project, &waiting).await?;
    let bytes = axum::body::to_bytes(body, MAX_CHUNK)
        .await
        .map_err(|e| bad(&format!("The chunk did not arrive whole: {e}.")))?;
    if bytes.is_empty() {
        return Err(bad("The chunk is empty."));
    }
    small_enough(start + bytes.len() as u64)?;
    let next = state
        .pusher
        .chunk(&target, &upload, start, bytes)
        .await
        .map_err(|e| push_problem(&e))?;
    Ok(Json(SourceUpload {
        upload: next.into_text(),
    }))
}

/// Ends the upload of a folder, which the `BuildRun` then builds. The registry checks the folder
/// against `digest`.
#[utoipa::path(post, path = "/api/v1/projects/{project}/build-runs/{run}/source", tag = "projects",
    operation_id = "completeBuildSource",
    params(("project" = crate::rules::ProjectName, Path), ("run" = String, Path)),
    request_body = SourceCompletion,
    responses((status = 200, body = UploadedSource),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<503>))]
pub(crate) async fn complete(
    Person(cluster): Person,
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
    Json(completion): Json<SourceCompletion>,
) -> Result<Json<UploadedSource>, ApiError> {
    let SourceCompletion {
        upload,
        digest,
        size,
    } = completion;
    let upload = session(&upload)?;
    if !zeabur_plan::builds::archive_digest_valid(&digest) {
        return Err(bad("`digest` must be `sha256:` and 64 hexadecimal digits."));
    }
    small_enough(size)?;
    let waiting = read_run(cluster.as_ref(), &project, &run).await?;
    let (_, revision) = artifact(&digest, size);
    // The run has the folder already when the answer to an earlier request was lost.
    if waiting.revision() != Some(revision.as_str()) {
        let (target, tag) = issued_target(cluster.as_ref(), &state, &project, &waiting).await?;
        state
            .pusher
            .finish(&target, &upload, &digest, size, &tag)
            .await
            .map_err(|e| push_problem(&e))?;
    }
    Ok(Json(UploadedSource {
        origin: ObjectReference::complete(
            "builder.zeabur.com/v1alpha1",
            "BuildRun",
            Some(&project),
            &run,
        ),
        digest: revision,
        size,
    }))
}

fn small_enough(size: u64) -> Result<(), ApiError> {
    if size > MAX_LAYER {
        return Err(bad(&format!(
            "The folder is larger than the {MAX_LAYER} bytes a build takes, packed."
        )));
    }
    Ok(())
}

/// The `BuildRun` `run`, read as the person.
async fn read_run(cluster: &dyn Cluster, project: &str, run: &str) -> Result<BuildRun, ApiError> {
    let what = format!("build run {run}");
    let object = cluster
        .find_object(&BUILD_RUNS.resource(), Some(project), run)
        .await
        .map_err(|e| {
            let read = get_read(BUILD_RUNS.group, BUILD_RUNS.resource, Some(project), run);
            read_problem(e, &what, read)
        })?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no BuildRun named {run}."),
            ))
        })?;
    zeabur_modules::try_parsed(&object)
        .map_err(|e| ApiError::from(ClusterError::from(e).into_problem(&what)))
}

/// Where the folder of `run` goes, with the token that pushes it, and its tag: read as the person,
/// from the `BuildRun` and the upload Secret the controller wrote.
///
/// Where to connect is the administrator's setting only. A `BuildRun` that names another registry
/// is refused.
async fn issued_target(
    cluster: &dyn Cluster,
    state: &AppState,
    project: &str,
    run: &BuildRun,
) -> Result<(Target, String), ApiError> {
    let name = state
        .settings
        .builds
        .registry
        .as_deref()
        .ok_or_else(|| {
            // Zeabur on the person's computer keeps no settings of its own.
            let detail = if state.settings.namespace.is_none() {
                "Zeabur found no build registry in the ConfigMap zeabur-info in the namespace kube-public. Ask an administrator to set builds.registry, and check that you can read that ConfigMap."
            } else {
                "Zeabur has no registry to upload to. Ask an administrator to set builds.registry."
            };
            ApiError::from(Problem::new(Kind::Conflict, detail))
        })?;
    let address = state.settings.upload_address.as_deref();
    let registry = BuildRegistry::of(name, address, state.pusher.reach()).map_err(|error| {
        ApiError::from(Problem::new(
            Kind::Conflict,
            format!("Zeabur cannot upload to the registry in builds.registry: {error}."),
        ))
    })?;
    let now = (state.clock)();
    let upload = run
        .status
        .as_ref()
        .filter(|_| run.revision().is_none())
        .and_then(|status| status.upload.as_ref())
        .filter(|upload| upload.expiration_time > now)
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::Conflict,
                "The build is not ready for its folder, or waits for it no longer. Upload the folder again.",
            ))
        })?;
    let place = Reference::parse(&upload.image)
        .ok_or_else(|| bad("The BuildRun names no place to upload to."))?;
    if registry_name(&place.registry) != registry_name(registry.name()) {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "Zeabur Builder takes the folder at the registry {}, but Zeabur uploads only to {}, which is set in builds.registry. Ask an administrator to set the same registry in Zeabur and in Zeabur Builder.",
                place.registry,
                registry.name()
            ),
        )));
    }
    let secret_name = upload.secret_name.as_str();
    let values = cluster
        .reveal_secret(project, secret_name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("secret {secret_name}"),
                get_read("", "secrets", Some(project), secret_name),
            )
        })?;
    let token = values
        .get("token")
        .and_then(|t| String::from_utf8(t.clone()).ok())
        .map(SecretString::from)
        .ok_or_else(|| bad("The upload Secret holds no token."))?;
    let ca = crate::images::published_ca(cluster, state, registry.name()).await;

    let tag = place.manifest().to_owned();
    let target = Target {
        registry,
        repository: place.repository,
        token,
        ca,
    };
    Ok((target, tag))
}

fn bad(detail: &str) -> ApiError {
    ApiError::from(Problem::new(Kind::BadRequest, detail))
}

fn push_problem(error: &PushError) -> ApiError {
    ApiError::from(match error {
        PushError::Refused => Problem::new(
            Kind::Conflict,
            "The registry did not accept the upload token. Upload the folder again.",
        ),
        PushError::Lost => Problem::new(
            Kind::Conflict,
            "The registry does not have the whole folder. Upload it again.",
        ),
        PushError::Unreachable(why) => Problem::new(
            Kind::Unavailable,
            format!("Zeabur cannot reach the registry: {why}."),
        ),
        PushError::Unexpected(why) => Problem::new(
            Kind::Unavailable,
            format!("The registry did not take the folder: {why}."),
        ),
    })
}
