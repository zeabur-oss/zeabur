//! A container's files and volumes: browse, search, download, preview, upload, make a folder, move,
//! copy and delete, through `pods/exec` as the person (see `zeabur_kube::files`).
//!
//! What a mount shows and refuses, and the limits, are in `zeabur_kube::files::browse`; this
//! reads the request, calls them and writes the response. `via` names Zeabur's debug container
//! that reads a container without `tar`, `find` or `stat`.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::RawQuery;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use futures_util::StreamExt as _;
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use zeabur_core::message::Message;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::Cluster;
use zeabur_kube::files::browse::{
    FileList, FileMatches, FileMountKind, FilePreview, FileReader, FileReaderKind, Files, LIMITS,
    MAX_COPY, MAX_ENTRIES, MAX_MATCHES, MAX_PREVIEW, MAX_TRANSFER, Scope, file_list, file_matches,
    file_preview, is_kubelets, mark_files, mount_of, mounts_of, working_dir_of,
};
use zeabur_kube::files::{self, EntryKind, Failure, FileError, FilePath, Target, Transfer};
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_plan::terminal::{self, ContainerState};

use crate::error::{ApiError, Problems, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::pods::exec::{not_running, pick_container};
use crate::projects::writes::terminal::read_pod;

/// How long a request waits for a move or a copy, which goes on after it.
const ANSWER_TIME: std::time::Duration = std::time::Duration::from_mins(2);

/// The parameters that name a container's files.
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct FileParams {
    /// The container; by default the pod's default container.
    container: Option<String>,
    /// Zeabur's debug container to read through (`reader.via`).
    via: Option<String>,
    /// The absolute path.
    path: Option<String>,
    /// Only names that contain this, ignoring case (a listing; a search needs it).
    filter: Option<String>,
    /// Replace a file of the same name (an upload).
    replace: Option<bool>,
}

/// A folder to make.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileNewFolder {
    /// The container.
    #[serde(default)]
    pub container: Option<String>,
    /// Zeabur's debug container to write through.
    #[serde(default)]
    pub via: Option<String>,
    /// The folder's absolute path.
    pub path: String,
}

/// A move, a rename or a copy.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileTransfer {
    /// The container.
    #[serde(default)]
    pub container: Option<String>,
    /// Zeabur's debug container to write through.
    #[serde(default)]
    pub via: Option<String>,
    /// The entry's absolute path.
    pub path: String,
    /// Its new absolute path, with its name.
    pub to: String,
    /// Replace what is at `to`.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Debug, Default)]
struct Query {
    container: Option<String>,
    via: Option<String>,
    path: Option<String>,
    filter: Option<String>,
    replace: bool,
}

impl Query {
    fn parse(query: Option<&str>) -> Self {
        let mut parsed = Self::default();
        for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            let value = (!value.is_empty()).then(|| value.into_owned());
            match name.as_ref() {
                "container" => parsed.container = value,
                "via" => parsed.via = value,
                "path" => parsed.path = value,
                "filter" => parsed.filter = value,
                "replace" => parsed.replace = value.as_deref() == Some("true"),
                _ => {}
            }
        }
        parsed
    }
}

pub(crate) fn refuse(kind: Kind, detail: &str, key: &str, params: &[(&str, &str)]) -> ApiError {
    ApiError::from(files::browse::refuse(kind, detail, key, params))
}

/// A pod's container and how its files are reached, for one request.
struct Place {
    cluster: Arc<dyn Cluster>,
    project: String,
    pod: String,
    /// The container commands run in: the one asked for, or `via`.
    runs_in: String,
    scope: Scope,
}

impl Place {
    async fn find(
        cluster: Arc<dyn Cluster>,
        project: &str,
        pod: &str,
        container: Option<String>,
        via: Option<String>,
    ) -> Result<Self, ApiError> {
        let object = read_pod(cluster.as_ref(), project, pod).await?;
        let container = terminal::target_container(&object, container.as_deref())
            .map_err(crate::projects::writes::plan_problem)?;
        let mounts = mounts_of(&object, &container);
        let (runs_in, reachable) = match via {
            None => (pick_container(&object, pod, Some(container))?, None),
            Some(via) => {
                let debug = terminal::debug_containers(&object)
                    .into_iter()
                    .find(|c| c.name == via && c.target.as_deref() == Some(container.as_str()))
                    .ok_or_else(|| {
                        Problem::new(
                            Kind::NotFound,
                            format!("Pod {pod} has no debug container {via} for {container}."),
                        )
                    })?;
                pick_container(&object, pod, Some(debug.name.clone()))?;
                (debug.name, Some(debug.mounts))
            }
        };
        Ok(Self {
            cluster,
            project: project.to_owned(),
            pod: pod.to_owned(),
            runs_in,
            scope: Scope {
                mounts,
                reachable,
                unknown: None,
            },
        })
    }
    fn target(&self) -> Target<'_> {
        Target {
            cluster: self.cluster.as_ref(),
            namespace: &self.project,
            pod: &self.pod,
            container: &self.runs_in,
        }
    }

    fn path(&self, path: Option<&str>) -> Result<FilePath, ApiError> {
        self.scope.path(path).map_err(|p| ApiError::from(*p))
    }

    async fn folder(&mut self, path: Option<&str>) -> Result<FilePath, ApiError> {
        let folder = self.path(path)?;
        if self.scope.reachable.is_none() {
            return Ok(folder);
        }
        let [real] = real_places(self, Follow::Read, [&folder]).await?;
        Ok(real)
    }

    fn readable(&self, path: &FilePath, real: &FilePath) -> Result<(), ApiError> {
        self.scope
            .readable(path, real)
            .map_err(|p| ApiError::from(*p))
    }

    fn writable(&self, path: &FilePath) -> Result<(), ApiError> {
        self.scope.writable(path).map_err(|p| ApiError::from(*p))
    }

    fn movable(&self, path: &FilePath) -> Result<(), ApiError> {
        self.scope.movable(path).map_err(|p| ApiError::from(*p))
    }

    fn certain(&self) -> Result<(), ApiError> {
        self.scope.certain().map_err(|p| ApiError::from(*p))
    }

    fn problem(&self, error: FileError, path: &FilePath) -> ApiError {
        file_problem(error, &self.pod, &self.project, &self.runs_in, path)
    }
}

/// The problem for a file operation that failed.
fn file_problem(
    error: FileError,
    pod: &str,
    project: &str,
    container: &str,
    path: &FilePath,
) -> ApiError {
    let at = path.as_str();
    match error {
        FileError::Cluster(e) => {
            let mut refusal = read_problem(
                e,
                &format!("files in pod {pod}"),
                // As a terminal: the upgrade is a WebSocket handshake, a GET.
                Denied::new("get", "", "pods/exec", Some(project), Some(pod)),
            );
            if refusal.0.kind == Kind::Forbidden {
                refusal.0.fix_for_occasion(
                    "Ask a cluster administrator for `get` and `create` on `pods/exec` in this \
                     project; it grants only that, in this project only.",
                    Message::new("problem.forbidden.fix.sendGrant"),
                );
            }
            refusal
        }
        FileError::CommandNotFound(command) => refuse(
            Kind::Conflict,
            &format!(
                "Container {container} has no {command}, which reading its files takes; a debug \
                 container can read its volumes."
            ),
            "noTools",
            &[("container", container), ("command", &command)],
        ),
        FileError::Failed { failure, message } => {
            let (kind, key) = match failure {
                Failure::NotFound => (Kind::NotFound, "notFound"),
                Failure::PermissionDenied => (Kind::Conflict, "permissionDenied"),
                Failure::ReadOnly => (Kind::Conflict, "readOnlyFileSystem"),
                Failure::Exists => (Kind::Conflict, "exists"),
                Failure::NotADirectory => (Kind::Conflict, "notADirectory"),
                Failure::IsADirectory => (Kind::Conflict, "isADirectory"),
                Failure::NoSpace => (Kind::Conflict, "noSpace"),
                Failure::Other => (Kind::Conflict, "failed"),
            };
            refuse(
                kind,
                &format!("{at}: {message}"),
                key,
                &[("path", at), ("message", &message)],
            )
        }
        FileError::NotAFile(_) => refuse(
            Kind::Conflict,
            &format!("{at} is not a file."),
            "notAFile",
            &[("path", at)],
        ),
        FileError::TooLarge { size, limit } => refuse(
            Kind::Conflict,
            &format!("{at} is {size} bytes, more than the {limit} Zeabur moves at once."),
            "tooLarge",
            &[
                ("path", at),
                ("size", &size.to_string()),
                ("limit", &limit.to_string()),
            ],
        ),
        FileError::TooLong(waited) => refuse(
            Kind::Conflict,
            &format!(
                "{at}: the container still works on it after {} seconds, and goes on.",
                waited.as_secs()
            ),
            "tooLong",
            &[("path", at)],
        ),
        FileError::Changed => refuse(
            Kind::Conflict,
            &format!("{at} changed while it was copied, so it was not moved."),
            "sourceChanged",
            &[("path", at)],
        ),
        FileError::Left { error, at: left } => {
            let left: Vec<&str> = left.iter().map(FilePath::as_str).collect();
            let left = left.join(", ");
            let message = error.to_string();
            refuse(
                Kind::Conflict,
                &format!("The replacement of {at} did not end ({message}). See what is at {left}."),
                "left",
                &[("path", at), ("left", &left), ("message", &message)],
            )
        }
        FileError::Protocol(message) => ApiError::from(Problem::new(
            Kind::Internal,
            format!("The container answered something unexpected: {message}"),
        )),
    }
}

/// How the person's files are reached: the container, else a running debug container of
/// Zeabur's that mounts its volumes.
async fn reader(
    cluster: &dyn Cluster,
    pod: &Pod,
    project: &str,
    name: &str,
    container: &str,
) -> Result<FileReader, ApiError> {
    let target = Target {
        cluster,
        namespace: project,
        pod: name,
        container,
    };
    match files::probe(target).await {
        Ok(()) => {
            return Ok(FileReader {
                kind: FileReaderKind::Container,
                via: None,
                can_add_debug_container: None,
                reason: None,
            });
        }
        Err(FileError::CommandNotFound(_)) => {}
        Err(error) => {
            return Err(file_problem(
                error,
                name,
                project,
                container,
                &FilePath::root(),
            ));
        }
    }
    let shared: Vec<String> = mounts_of(pod, container)
        .into_iter()
        .filter(|m| m.kind != FileMountKind::Image && m.sub_path.is_none())
        .map(|m| m.path)
        .collect();
    let via = terminal::debug_containers(pod)
        .into_iter()
        .rev()
        .find(|c| {
            c.target.as_deref() == Some(container)
                && matches!(c.state, ContainerState::Running)
                && shared.iter().all(|p| c.mounts.contains(p))
        })
        .map(|c| c.name);
    if via.is_some() {
        return Ok(FileReader {
            kind: FileReaderKind::DebugContainer,
            via,
            can_add_debug_container: None,
            reason: None,
        });
    }
    let right = Denied::new(
        "patch",
        "",
        "pods/ephemeralcontainers",
        Some(project),
        Some(name),
    );
    Ok(FileReader {
        kind: FileReaderKind::None,
        via: None,
        can_add_debug_container: cluster.review_access(&right).await.ok(),
        reason: None,
    })
}
/// A container's mounts and how its files are reached.
///
/// A container that is not running is no error: its mounts come from the pod's spec, so the
/// ConfigMap or Secret that keeps it from starting can still be found and edited.
///
/// Probes the container for `tar`. Without it, `reader` names a running debug container of
/// Zeabur's that mounts the container's volumes, or says none does yet (`none`), and whether the
/// person may add one with the `debugContainer` change.
#[utoipa::path(get, path = "/api/v1/projects/{project}/pods/{pod}/files", tag = "pods",
    operation_id = "getFiles",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), FileParams),
    responses((status = 200, body = Files),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<Files>, ApiError> {
    let query = Query::parse(query.as_deref());
    let object = read_pod(cluster.as_ref(), &project, &pod).await?;
    let container = terminal::target_container(&object, query.container.as_deref())
        .map_err(crate::projects::writes::plan_problem)?;
    let reader = match not_running(&object, &container) {
        None => reader(cluster.as_ref(), &object, &project, &pod, &container).await?,
        Some(stopped) => FileReader {
            kind: FileReaderKind::NotRunning,
            via: None,
            can_add_debug_container: None,
            reason: stopped.reason,
        },
    };
    let mut mounts = mounts_of(&object, &container);
    let mut working_dir = working_dir_of(&object, &container);
    let runs_in = match reader.kind {
        FileReaderKind::Container => Some(container.as_str()),
        FileReaderKind::DebugContainer => reader.via.as_deref(),
        FileReaderKind::None | FileReaderKind::NotRunning => None,
    };
    if let Some(runs_in) = runs_in {
        let target = Target {
            cluster: cluster.as_ref(),
            namespace: &project,
            pod: &pod,
            container: runs_in,
        };
        // A debug container starts in a folder of its own image.
        let own = matches!(reader.kind, FileReaderKind::Container);
        let (marked, started) = tokio::join!(mark_files(target, &mut mounts), async {
            if own {
                files::working_dir(target).await.ok()
            } else {
                None
            }
        });
        marked.map_err(|e| file_problem(e, &pod, &project, runs_in, &FilePath::root()))?;
        working_dir = started.or(working_dir);
    }
    Ok(Json(Files {
        mounts,
        pod,
        container,
        working_dir: working_dir.map(|p| p.as_str().to_owned()),
        reader,
        limits: LIMITS,
    }))
}
/// A folder's entries: the first [`MAX_ENTRIES`] by name, folders first.
///
/// In a Secret's volume the sizes are left out. The kubelet's own entries in a ConfigMap, Secret
/// or projected volume (`..data` and the timestamped folder it points to) are left out too: the
/// keys are what the volume holds.
#[utoipa::path(get, path = "/api/v1/projects/{project}/pods/{pod}/files/entries", tag = "pods",
    operation_id = "listFiles",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), FileParams),
    responses((status = 200, body = FileList),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn list(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<FileList>, ApiError> {
    let query = Query::parse(query.as_deref());
    let mut place = Place::find(cluster, &project, &pod, query.container, query.via).await?;
    let folder = place.folder(query.path.as_deref()).await?;
    let listing = files::list(
        place.target(),
        &folder,
        query.filter.as_deref(),
        MAX_ENTRIES,
    )
    .await
    .map_err(|e| place.problem(e, &folder))?;
    Ok(Json(file_list(&folder, listing, &place.scope.mounts)))
}

/// The entries below a folder whose name contains `filter`.
///
/// At most [`MAX_MATCHES`], and those found within a few seconds. The kernel's folders and folders
/// behind links are not searched. A Secret's files are named without sizes.
#[utoipa::path(get, path = "/api/v1/projects/{project}/pods/{pod}/files/matches", tag = "pods",
    operation_id = "searchFiles",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), FileParams),
    responses((status = 200, body = FileMatches),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn search(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<FileMatches>, ApiError> {
    let query = Query::parse(query.as_deref());
    let text = query
        .filter
        .filter(|text| files::valid_name(text))
        .ok_or_else(|| {
            Problem::new(
                Kind::BadRequest,
                "`filter` must be a part of a name, without `/`.",
            )
        })?;
    let mut place = Place::find(cluster, &project, &pod, query.container, query.via).await?;
    let folder = place.folder(query.path.as_deref()).await?;
    let mounts = &place.scope.mounts;
    let hidden = |path: &FilePath| !place.scope.reaches(path) || is_kubelets(mounts, path);
    let found = files::search(place.target(), &folder, &text, MAX_MATCHES, hidden)
        .await
        .map_err(|e| place.problem(e, &folder))?;
    Ok(Json(file_matches(&folder, found, mounts)))
}

/// What an action does with the path it is given, which says how its links are followed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Follow {
    /// Reads the file or folder the path leads to: every link is followed.
    Read,
    /// Moves or copies the entry itself: a link at the end of the path is not followed.
    Transfer,
    /// Writes or deletes the entry itself, as `Transfer`. An image without `find` or `readlink`
    /// can still do it, and is checked by the path as asked for.
    Write,
}

/// Where `paths` really are. The mounts of `place` are where they really are from then on, so what
/// is checked next compares real paths.
///
/// Without `find`, only `paths` are followed.
async fn real_places<const N: usize>(
    place: &mut Place,
    follow: Follow,
    paths: [&FilePath; N],
) -> Result<[FilePath; N], ApiError> {
    let mut real = paths.map(|path| match follow {
        Follow::Read => path.clone(),
        Follow::Transfer | Follow::Write => path.parent().unwrap_or_else(FilePath::root),
    });
    let found = match place.scope.locate(place.target(), &real).await {
        Ok((found, scope)) => {
            place.scope = scope;
            found
        }
        Err(FileError::CommandNotFound(_))
            if follow == Follow::Write && place.scope.reachable.is_none() =>
        {
            return Ok(paths.map(Clone::clone));
        }
        Err(FileError::CommandNotFound(_)) => [const { None }; N],
        Err(error) => {
            let first = paths.first().map_or_else(FilePath::root, |p| (*p).clone());
            return Err(place.problem(error, &first));
        }
    };
    for ((real, found), path) in real.iter_mut().zip(found).zip(paths) {
        *real = match found {
            Some(found) => found,
            None => files::resolve(place.target(), real)
                .await
                .map_err(|e| place.problem(e, path))?,
        };
        if follow == Follow::Read {
            place.path(Some(real.as_str()))?;
        } else if let Some(name) = path.name() {
            let entry = real.join(name);
            *real = place.path(entry.as_ref().map(FilePath::as_str))?;
        }
    }
    Ok(real)
}

/// Resolves `path` and checks it may be read: a file, outside a Secret's volume, also through
/// links.
async fn readable_file(place: &mut Place, path: &FilePath) -> Result<FilePath, ApiError> {
    place.readable(path, path)?;
    let [real] = real_places(place, Follow::Read, [path]).await?;
    place.readable(path, &real)?;
    Ok(real)
}

/// RFC 6266 `Content-Disposition` for `name`: an ASCII fallback and the UTF-8 name (RFC 8187).
pub(crate) fn disposition(name: &str) -> HeaderValue {
    let fallback: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    HeaderValue::from_str(&format!(
        "attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

/// A file's contents, streamed as the container reads it, up to [`MAX_TRANSFER`] bytes.
///
/// A file in a Secret's volume, also through a link, is refused; a folder is not downloaded.
#[utoipa::path(get, path = "/api/v1/projects/{project}/pods/{pod}/files/content", tag = "pods",
    operation_id = "downloadFile",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), FileParams),
    responses((status = 200, description = "The file's bytes", content_type = "application/octet-stream"),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn download(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let query = Query::parse(query.as_deref());
    let mut place = Place::find(cluster, &project, &pod, query.container, query.via).await?;
    let path = place.path(query.path.as_deref())?;
    let real = readable_file(&mut place, &path).await?;
    let file = files::download(place.target(), &real, MAX_TRANSFER)
        .await
        .map_err(|e| place.problem(e, &path))?;
    let mut response = Body::from_stream(file.body).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(file.size));
    headers.insert(
        header::CONTENT_DISPOSITION,
        disposition(path.name().unwrap_or("file")),
    );
    Ok(response)
}

/// A folder as a tar archive, streamed as the container packs it, up to [`MAX_TRANSFER`] bytes of
/// files. Links are kept as links.
///
/// `/`, a folder in a Secret's volume and a folder that holds a mount point are refused.
#[utoipa::path(get, path = "/api/v1/projects/{project}/pods/{pod}/files/archive", tag = "pods",
    operation_id = "downloadFolder",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), FileParams),
    responses((status = 200, description = "The archive's bytes", content_type = "application/x-tar"),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn archive(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let query = Query::parse(query.as_deref());
    let mut place = Place::find(cluster, &project, &pod, query.container, query.via).await?;
    let path = place.path(query.path.as_deref())?;
    let real = readable_file(&mut place, &path).await?;
    place
        .scope
        .packable(&path, &real)
        .map_err(|p| ApiError::from(*p))?;
    let problem = |e| place.problem(e, &path);
    let stat = files::stat(place.target(), &real).await.map_err(problem)?;
    if stat.is_none_or(|s| s.kind != EntryKind::Directory) {
        return Err(problem(FileError::Failed {
            failure: Failure::NotADirectory,
            message: "Not a directory".to_owned(),
        }));
    }
    files::within(place.target(), &real, MAX_TRANSFER)
        .await
        .map_err(problem)?;
    // The headers of many small files take more than the files.
    let body = files::archive(place.target(), &real, 2 * MAX_TRANSFER)
        .await
        .map_err(problem)?;
    let mut response = Body::from_stream(body).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-tar"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        disposition(&format!("{}.tar", path.name().unwrap_or("files"))),
    );
    Ok(response)
}

/// A file as text, up to [`MAX_PREVIEW`] bytes; `text` is absent when it is not UTF-8 text.
#[utoipa::path(get, path = "/api/v1/projects/{project}/pods/{pod}/files/preview", tag = "pods",
    operation_id = "previewFile",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), FileParams),
    responses((status = 200, body = FilePreview),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn preview(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<FilePreview>, ApiError> {
    let query = Query::parse(query.as_deref());
    let mut place = Place::find(cluster, &project, &pod, query.container, query.via).await?;
    let path = place.path(query.path.as_deref())?;
    let real = readable_file(&mut place, &path).await?;
    let answer = files::read(place.target(), &real, MAX_PREVIEW).await;
    file_preview(&real, answer)
        .map(Json)
        .map_err(|e| place.problem(e, &path))
}

/// Runs `work` as its own task, so it ends and cleans up when its request is gone.
async fn finish(
    work: impl Future<Output = Result<(), ApiError>> + Send + 'static,
) -> Result<(), ApiError> {
    tokio::spawn(work).await.map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("The file operation stopped: {e}"),
        ))
    })?
}

/// Writes the request's body as the file `path`, up to [`MAX_TRANSFER`] bytes.
///
/// The body is the file's bytes and `Content-Length` its size. A file of that name is replaced
/// only with `replace=true`; otherwise it is a `409` (`files.exists`).
#[utoipa::path(put, path = "/api/v1/projects/{project}/pods/{pod}/files/content", tag = "pods",
    operation_id = "uploadFile",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), FileParams),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 204, description = "Written"),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn upload(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let query = Query::parse(query.as_deref());
    let size = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::BadRequest,
                "An upload needs `Content-Length`.",
            ))
        })?;
    if size > MAX_TRANSFER {
        return Err(refuse(
            Kind::BadRequest,
            &format!(
                "The file is {size} bytes, more than the {MAX_TRANSFER} Zeabur moves at once."
            ),
            "tooLarge",
            &[
                ("size", &size.to_string()),
                ("limit", &MAX_TRANSFER.to_string()),
            ],
        ));
    }
    let mut place = Place::find(cluster, &project, &pod, query.container, query.via).await?;
    let path = place.path(query.path.as_deref())?;
    if path.name().is_none_or(|n| !files::valid_name(n)) {
        return Err(Problem::new(Kind::BadRequest, "`path` must name a file.").into());
    }
    place.writable(&path)?;
    place.movable(&path)?;
    let [real] = real_places(&mut place, Follow::Write, [&path]).await?;
    place.writable(&real)?;
    place.movable(&real)?;
    match files::stat(place.target(), &real)
        .await
        .map_err(|e| place.problem(e, &path))?
    {
        Some(stat) if stat.kind == EntryKind::File && query.replace => {}
        Some(stat) if stat.kind == EntryKind::File => {
            return Err(place.problem(
                FileError::Failed {
                    failure: Failure::Exists,
                    message: "File exists".to_owned(),
                },
                &path,
            ));
        }
        Some(stat) => return Err(place.problem(FileError::NotAFile(stat.kind), &path)),
        None => {}
    }
    let stream = body
        .into_data_stream()
        .map(|chunk| chunk.map(|b| b.to_vec()));
    finish(async move {
        files::upload(place.target(), &real, size, Box::pin(stream), query.replace)
            .await
            .map_err(|e| place.problem(e, &path))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Makes a folder.
#[utoipa::path(post, path = "/api/v1/projects/{project}/pods/{pod}/files/folders", tag = "pods",
    operation_id = "makeFolder",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path)),
    request_body = FileNewFolder,
    responses((status = 204, description = "Made"),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn make_folder(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    Json(request): Json<FileNewFolder>,
) -> Result<StatusCode, ApiError> {
    let mut place = Place::find(cluster, &project, &pod, request.container, request.via).await?;
    let path = place.path(Some(&request.path))?;
    if path.name().is_none_or(|n| !files::valid_name(n)) {
        return Err(Problem::new(Kind::BadRequest, "`path` must name a folder.").into());
    }
    place.writable(&path)?;
    let [real] = real_places(&mut place, Follow::Write, [&path]).await?;
    place.writable(&real)?;
    files::make_dir(place.target(), &real)
        .await
        .map_err(|e| place.problem(e, &path))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moves or renames a file or folder. Something at `to` is a `409` (`files.exists`), or is replaced
/// with `replace`.
///
/// A move to another mount copies the bytes, up to [`MAX_COPY`].
#[utoipa::path(post, path = "/api/v1/projects/{project}/pods/{pod}/files/moves", tag = "pods",
    operation_id = "moveFile",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path)),
    request_body = FileTransfer,
    responses((status = 204, description = "Moved"),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn transfer_move(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    Json(request): Json<FileTransfer>,
) -> Result<StatusCode, ApiError> {
    transfer(cluster, &project, &pod, Transfer::Move, request).await
}

/// Copies a file or folder, up to [`MAX_COPY`] bytes. Something at `to` is a `409`
/// (`files.exists`), or is replaced with `replace`.
///
/// Links are copied as links, but a file of a ConfigMap is copied as a file. A Secret's files are
/// not copied.
#[utoipa::path(post, path = "/api/v1/projects/{project}/pods/{pod}/files/copies", tag = "pods",
    operation_id = "copyFile",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path)),
    request_body = FileTransfer,
    responses((status = 204, description = "Copied"),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn transfer_copy(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    Json(request): Json<FileTransfer>,
) -> Result<StatusCode, ApiError> {
    transfer(cluster, &project, &pod, Transfer::Copy, request).await
}

async fn transfer(
    cluster: Arc<dyn Cluster>,
    project: &str,
    pod: &str,
    how: Transfer,
    request: FileTransfer,
) -> Result<StatusCode, ApiError> {
    let mut place = Place::find(cluster, project, pod, request.container, request.via).await?;
    let from = place.path(Some(&request.path))?;
    let to = place.path(Some(&request.to))?;
    let check = |place: &Place, from: &FilePath, to: &FilePath| -> Result<(), ApiError> {
        match how {
            Transfer::Move | Transfer::Rename => place.movable(from)?,
            Transfer::Copy => {
                place.scope.whole(from).map_err(|p| ApiError::from(*p))?;
                place.readable(from, from)?;
            }
        }
        place.movable(to)
    };
    check(&place, &from, &to)?;
    let [real_from, real_to] = real_places(&mut place, Follow::Transfer, [&from, &to]).await?;
    check(&place, &real_from, &real_to)?;
    if how == Transfer::Move {
        place.certain()?;
    }
    if real_to.is_within(&real_from) || real_from.is_within(&real_to) {
        return Err(refuse(
            Kind::Conflict,
            &format!("{from} cannot be put at {to}: one is the other, or holds it."),
            "intoItself",
            &[("path", from.as_str())],
        ));
    }
    // The kubelet's files are links into a folder of its own, which would not come along.
    let source = match mount_of(&place.scope.mounts, &real_from).map(|m| m.kind) {
        Some(FileMountKind::ConfigMap) => {
            let resolved = files::resolve(place.target(), &real_from)
                .await
                .map_err(|e| place.problem(e, &from))?;
            place.path(Some(resolved.as_str()))?;
            place.readable(&real_from, &resolved)?;
            resolved
        }
        Some(
            FileMountKind::Claim
            | FileMountKind::Secret
            | FileMountKind::EmptyDir
            | FileMountKind::Image
            | FileMountKind::Other,
        )
        | None => real_from,
    };
    let how = if how == Transfer::Move && place.scope.same_mount(&source, &real_to) {
        Transfer::Rename
    } else {
        how
    };
    if how != Transfer::Rename {
        files::within(place.target(), &source, MAX_COPY)
            .await
            .map_err(|e| place.problem(e, &from))?;
    }
    let slow = place.problem(FileError::TooLong(ANSWER_TIME), &to);
    let transfer = async move {
        let done = files::transfer(place.target(), how, &source, &real_to, request.replace).await;
        done.map_err(|error| {
            tracing::info!(%error, "a move or copy failed");
            let at = if matches!(error, FileError::Changed) {
                &from
            } else {
                &to
            };
            place.problem(error, at)
        })
    };
    tokio::time::timeout(ANSWER_TIME, finish(transfer))
        .await
        .unwrap_or(Err(slow))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a file, or a folder with everything in it. One that is already gone counts as deleted.
#[utoipa::path(delete, path = "/api/v1/projects/{project}/pods/{pod}/files/entries", tag = "pods",
    operation_id = "deleteFile",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), FileParams),
    responses((status = 204, description = "Deleted"),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn delete(
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Result<StatusCode, ApiError> {
    let query = Query::parse(query.as_deref());
    let mut place = Place::find(cluster, &project, &pod, query.container, query.via).await?;
    let path = place.path(query.path.as_deref())?;
    place.movable(&path)?;
    let [real] = real_places(&mut place, Follow::Write, [&path]).await?;
    place.movable(&real)?;
    place.certain()?;
    files::remove(place.target(), &real)
        .await
        .map_err(|e| place.problem(e, &path))?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_is_named_in_ascii_and_in_utf8() {
        assert_eq!(
            disposition("報告 \"final\".txt"),
            "attachment; filename=\"__ _final_.txt\"; filename*=UTF-8''%E5%A0%B1%E5%91%8A%20%22final%22.txt"
        );
        assert_eq!(
            disposition("a\nb"),
            "attachment; filename=\"a_b\"; filename*=UTF-8''a%0Ab"
        );
    }
}
