//! `POST /projects/{p}/builds/{b}/source`: pushes an uploaded folder to the registry for a
//! `Build` that builds one ([`super::oci_push`]), and answers the digest to name in the `Build`.
//!
//! Zeabur acts as the person at every step: it reads the `Build` and the upload Secret the
//! controller wrote with the person's own rights, so whoever may not read that Secret cannot
//! upload. The push trusts the CA that the catalog component providing the registry names in
//! `provides.registry.ca` (`crate::images::published_ca`), also read as the person. The body goes
//! to the registry as it arrives; Zeabur keeps none of it, and the token goes into no answer and no
//! log. Naming the digest in the `Build` is a plan like any other write (`archiveDigest`).

use axum::body::Body;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, header};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, ResourceRef};
use zeabur_model::ObjectReference;
use zeabur_registry::reference::registry_name;

use super::oci_push::{BuildRegistry, MAX_LAYER, PushError, Target};
use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// The folder as pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UploadedSource {
    /// The `Build`.
    pub origin: ObjectReference,
    /// The artifact's manifest digest, for the `archiveDigest` change.
    pub digest: String,
    /// The tag it was pushed under.
    pub tag: String,
    /// The compressed size.
    pub size: u64,
}

/// Pushes the request's body, a gzip tar of the folder, as the `Build`'s next source.
///
/// `Content-Length` is the size, at most 256 MiB. `request` is the value of the `uploadToken`
/// change the controller has answered. The upload goes to the build registry that an administrator
/// set (`builds.registry`), which must be the one the token is for.
#[utoipa::path(post, path = "/api/v1/projects/{project}/builds/{build}/source", tag = "projects",
    operation_id = "uploadBuildSource",
    params(("project" = crate::rules::ProjectName, Path), ("build" = String, Path),
           ("request" = String, Query, description = "The upload token request the Build has answered")),
    request_body(content = Vec<u8>, content_type = "application/gzip"),
    responses((status = 200, body = UploadedSource),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<503>))]
pub(crate) async fn upload(
    Person(cluster): Person,
    State(state): State<AppState>,
    Path((project, build)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<UploadedSource>, ApiError> {
    let length = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|size| *size > 0)
        .ok_or_else(|| bad("An upload needs `Content-Length`."))?;
    if length > MAX_LAYER {
        return Err(bad(&format!(
            "The folder is {length} bytes packed, more than the {MAX_LAYER} a build takes."
        )));
    }
    let request = query
        .as_deref()
        .and_then(|q| {
            form_urlencoded::parse(q.as_bytes())
                .find_map(|(k, v)| (k == "request").then(|| v.into_owned()))
        })
        .filter(|r| !r.is_empty())
        .ok_or_else(|| bad("Name the upload `request` the Build has answered."))?;

    let target = issued_target(cluster.as_ref(), &state, &project, &build, &request).await?;
    let now = (state.clock)();
    let tag = format!("upload-{}", now.as_second());
    let pushed = state
        .pusher
        .push(&target, &tag, body, length)
        .await
        .map_err(|e| push_problem(&e))?;
    Ok(Json(UploadedSource {
        origin: ObjectReference::complete(
            "builder.zeabur.com/v1alpha1",
            "Build",
            Some(&project),
            &build,
        ),
        digest: pushed.digest,
        tag: pushed.tag,
        size: length,
    }))
}

/// The fields of a `Build` that decide an upload.
#[derive(Default, Deserialize)]
struct BuildView {
    #[serde(default)]
    spec: BuildSpecView,
    #[serde(default)]
    status: BuildStatusView,
}

#[derive(Default, Deserialize)]
struct BuildSpecView {
    #[serde(default)]
    source: BuildSourceView,
}

#[derive(Default, Deserialize)]
struct BuildSourceView {
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Default, Deserialize)]
struct BuildStatusView {
    #[serde(default, rename = "uploadToken")]
    upload_token: UploadTokenView,
}

/// `status.uploadToken` of a `Build`: the request it answers, when it ends and its Secret.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadTokenView {
    request: Option<String>,
    expires_at: Option<String>,
    secret_name: Option<String>,
}

/// A `.dockerconfigjson`: only the registry hosts it has credentials for.
#[derive(Deserialize)]
struct DockerConfig {
    #[serde(default)]
    auths: std::collections::BTreeMap<String, RegistryAuth>,
}

/// The credentials of one registry in a `.dockerconfigjson`.
#[derive(Deserialize)]
struct RegistryAuth {
    #[serde(default, rename = "auth")]
    _auth: Option<String>,
}

/// The build registry, and the token it takes the folder of `build` with: read as the person, from
/// the `Build` and the upload Secret the controller wrote for `request`.
///
/// Who can write to the project can write that Secret, so it does not say where to connect.
async fn issued_target(
    cluster: &dyn Cluster,
    state: &AppState,
    project: &str,
    build: &str,
    request: &str,
) -> Result<Target, ApiError> {
    let registry = BuildRegistry::of(&state.settings, state.pusher.reach())
        .ok_or_else(|| {
            // Zeabur on the person's computer keeps no settings of its own.
            let detail = if state.settings.namespace.is_none() {
                "Zeabur found no build registry in the ConfigMap zeabur-info in the namespace kube-public. Ask an administrator to set builds.registry, and check that you can read that ConfigMap."
            } else {
                "Zeabur has no registry to upload to. Ask an administrator to set builds.registry."
            };
            ApiError::from(Problem::new(Kind::Conflict, detail))
        })?
        .map_err(|error| {
            ApiError::from(Problem::new(
                Kind::Conflict,
                format!("Zeabur cannot upload to the registry in builds.registry: {error}."),
            ))
        })?;
    let builds = ResourceRef::new("builder.zeabur.com", "v1alpha1", "builds", "Build");
    let object = cluster
        .find_object(&builds, Some(project), build)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("build {build}"),
                get_read("builder.zeabur.com", "builds", Some(project), build),
            )
        })?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no Build named {build}."),
            ))
        })?;
    let view = BuildView::deserialize(&object.data).unwrap_or_default();
    if view.spec.source.kind.as_deref() != Some("archive") {
        return Err(bad(&format!(
            "Build {build} does not build an uploaded folder."
        )));
    }
    let token = view.status.upload_token;
    let expires = token
        .expires_at
        .as_deref()
        .and_then(|t| t.parse::<Timestamp>().ok());
    let now = (state.clock)();
    if token.request.as_deref() != Some(request) || expires.is_none_or(|expires| expires <= now) {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            "The upload token is not ready or has expired. Ask for a new one.",
        )));
    }
    let secret_name = token
        .secret_name
        .as_deref()
        .ok_or_else(|| bad("The Build names no upload Secret."))?;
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
    let other = values
        .get(".dockerconfigjson")
        .and_then(|c| serde_json::from_slice::<DockerConfig>(c).ok())
        .and_then(|c| {
            let name = registry_name(registry.name());
            c.auths.into_keys().find(|host| registry_name(host) != name)
        });
    if let Some(other) = other {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "The upload token is for the registry {other}, but Zeabur uploads only to {}, which is set in builds.registry. Ask an administrator to set the same registry in Zeabur and in Zeabur Builder.",
                registry.name()
            ),
        )));
    }
    let ca = crate::images::published_ca(cluster, state, registry.name()).await;

    Ok(Target {
        registry,
        repository: format!("{project}/{build}/source"),
        token,
        ca,
    })
}

fn bad(detail: &str) -> ApiError {
    ApiError::from(Problem::new(Kind::BadRequest, detail))
}

fn push_problem(error: &PushError) -> ApiError {
    ApiError::from(match error {
        PushError::Refused => Problem::new(
            Kind::Conflict,
            "The registry did not accept the upload token. Ask for a new one.",
        ),
        PushError::Length => Problem::new(
            Kind::BadRequest,
            "The upload ended before `Content-Length` bytes arrived, or went on past it.",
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
