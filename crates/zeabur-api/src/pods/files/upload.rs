//! An upload into a container, over a WebSocket, as the person.
//!
//! A proxy often limits how long the body of a request may take: Traefik's `readTimeout` is 60
//! seconds by default [traefik]. The limit does not apply after the upgrade to a WebSocket. Like a
//! terminal ([`crate::pods::exec`]), an upload takes `create` on `pods/exec` and ends with the
//! person's session.
//!
//! # Protocol
//!
//! The address has the file's path and size. The server checks both, then sends [`UploadFrame`]s
//! as JSON text messages. The browser sends the file's bytes in order, as binary messages.
//!
//! | Direction | Message | Meaning |
//! |---|---|---|
//! | to the browser | `{"type":"received","bytes":0}` | the container took this much; the first one asks for the bytes |
//! | to the server | binary | the next bytes |
//! | to the browser | `{"type":"done"}` | the file is in its place |
//! | to the browser | `{"type":"error","problem":{…}}` | nothing was written (a problem) |
//!
//! The server reads a message only when the container took the one before it. A browser keeps few
//! bytes on their way when it counts from `received`. The server closes with `1000` after `done` or
//! `error`, with `4001` when no bytes come for a minute, and with `4002` when the session ends.
//! An upload that ends before `done` leaves what was at the path.
//!
//! # References
//!
//! - [traefik] Traefik Labs, "`EntryPoints`," Traefik Documentation. <https://doc.traefik.io/traefik/reference/install-configuration/entrypoints/>
//!
//! [traefik]: https://doc.traefik.io/traefik/reference/install-configuration/entrypoints/

use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket};
use axum::http::request::Parts;
use axum::response::Response;
use futures_util::{Stream, stream};
use serde::Serialize;
use tokio::sync::watch;
use utoipa::{IntoParams, ToSchema};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::Cluster;
use zeabur_kube::files::browse::MAX_TRANSFER;
use zeabur_kube::files::{self, EntryKind, Failure, FileError, FilePath};

use super::{Follow, Place, Query, real_places, refuse};
use crate::error::{ApiError, Problems};
use crate::extract::{Path, WebSocketUpgrade};
use crate::handlers::{AppState, Person};
use crate::pods::exec::{
    CLOSE_IDLE, CLOSE_SIGNED_OUT, close, exec_right, review_exec, send_frame, signed_out_signal,
};

/// How long the server waits for the next bytes.
const STALLED: Duration = Duration::from_mins(1);

/// How often an upload takes the session's current token, which is renewed a minute before it
/// expires.
const RENEWAL: Duration = Duration::from_secs(30);

/// The parameters of an upload.
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct UploadParams {
    /// The container; by default the pod's default container.
    container: Option<String>,
    /// Zeabur's debug container to write through (`reader.via`).
    via: Option<String>,
    /// The file's absolute path.
    path: String,
    /// The file's size in bytes.
    size: u64,
    /// Replace a file of the same name.
    replace: Option<bool>,
}

/// A message to the browser during an upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum UploadFrame {
    /// The container took this much of the file.
    Received {
        /// Bytes from the start of the file.
        bytes: u64,
    },
    /// The file is in its place.
    Done,
    /// Nothing was written.
    Error {
        /// What went wrong.
        problem: Box<Problem>,
    },
}

/// Why the bytes stopped before the end of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Cut {
    #[error("the browser is gone")]
    Gone,
    #[error("the browser sent nothing more")]
    Stalled,
    #[error("the session ended")]
    SignedOut,
}

/// Writes a file of up to 100 MB (`limits.transfer`), over a WebSocket.
///
/// The server sends `UploadFrame`s as JSON text messages. After the first `received`, the browser
/// sends the file's `size` bytes as binary messages of up to 64 KiB. `done` says that the file is
/// in its place. A file of that name is replaced only with `replace=true`.
///
/// The handshake answers `101 Switching Protocols`. Every later failure arrives as an `error`
/// frame, for example `files.exists`. A handshake from another origin is refused with `403`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/pods/{pod}/files/upload", tag = "pods",
    operation_id = "uploadFile",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path), UploadParams),
    responses((status = 101, description = "Switched to the upload's WebSocket"),
              Problems<401>,
              Problems<403>))]
pub(crate) async fn upload(
    upgrade: WebSocketUpgrade,
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, pod)): Path<(String, String)>,
    request: Parts,
) -> Response {
    // axum runs this as its own task, so it cleans up when the browser is gone.
    upgrade.0.on_upgrade(async move |mut socket| {
        let mut cut = None;
        let written = write(
            &mut socket,
            &mut cut,
            &state,
            cluster,
            &project,
            &pod,
            &request,
        )
        .await;
        let frame = match (cut, written) {
            (Some(Cut::Gone), _) => return,
            (Some(Cut::Stalled), _) => {
                return close(&mut socket, CLOSE_IDLE, "no bytes came").await;
            }
            (Some(Cut::SignedOut), _) => {
                return close(&mut socket, CLOSE_SIGNED_OUT, "signed out").await;
            }
            (None, Ok(())) => UploadFrame::Done,
            (None, Err(problem)) => UploadFrame::Error { problem: problem.0 },
        };
        if send_frame(&mut socket, &frame).await {
            close(&mut socket, 1000, "").await;
            // A connection that is dropped with bytes unread is reset, and the frame can be lost.
            let rest = async { while let Some(Ok(_)) = socket.recv().await {} };
            let _late = tokio::time::timeout(STALLED, rest).await;
        }
    })
}

/// Checks the upload, then writes the bytes that come over `socket`.
async fn write(
    socket: &mut WebSocket,
    cut: &mut Option<Cut>,
    state: &AppState,
    cluster: Arc<dyn Cluster>,
    project: &str,
    pod: &str,
    request: &Parts,
) -> Result<(), ApiError> {
    let query = Query::parse(request.uri.query());
    let (replace, size) = (query.replace, allowed_size(query.size)?);
    let latest = watch::Sender::new(Arc::clone(&cluster));
    let (place, path, real) = target(cluster, project, pod, query).await?;
    let mut signed_out = state.access.signed_out(request);
    let bytes = received(socket, size, &mut signed_out, cut);
    let later = async { Arc::clone(&latest.borrow()) };
    let written = files::upload(place.target(), &real, size, Box::pin(bytes), replace, later);
    tokio::select! {
        written = written => written.map_err(|e| place.problem(e, &path)),
        never = renew(state, request, &latest) => never,
    }
}

/// Keeps in `latest` a connection whose token is not over. The token of the request can expire
/// while the bytes come, and the end of the session leaves no way to a new one, but the unfinished
/// file must still go.
async fn renew(state: &AppState, request: &Parts, latest: &watch::Sender<Arc<dyn Cluster>>) -> ! {
    loop {
        tokio::time::sleep(RENEWAL).await;
        if let Ok(cluster) = state.access.renewed(request).await {
            latest.send_replace(cluster);
        }
    }
}

fn allowed_size(size: Option<u64>) -> Result<u64, ApiError> {
    let size = size.ok_or_else(|| {
        Problem::new(Kind::BadRequest, "`size` must be the file's size in bytes.")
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
    Ok(size)
}

/// Where the file goes: the path asked for, and where that really is. Refuses a path that the
/// person may not write, and one that is taken.
async fn target(
    cluster: Arc<dyn Cluster>,
    project: &str,
    pod: &str,
    query: Query,
) -> Result<(Place, FilePath, FilePath), ApiError> {
    let mut place = Place::find(cluster, project, pod, query.container, query.via).await?;
    let what = format!("files in pod {pod}");
    review_exec(place.cluster.as_ref(), exec_right(project, pod), &what).await?;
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
    Ok((place, path, real))
}

/// The file's bytes, read from `socket` as they are asked for. Asking for the next ones tells the
/// browser that the last were taken. `cut` says why they stopped early.
fn received(
    socket: &mut WebSocket,
    size: u64,
    signed_out: &mut Option<watch::Receiver<bool>>,
    cut: &mut Option<Cut>,
) -> impl Stream<Item = Result<Vec<u8>, Cut>> + Send {
    stream::try_unfold(
        (socket, signed_out, cut, 0),
        move |(socket, signed_out, cut, bytes)| async move {
            let next = tokio::select! {
                next = tokio::time::timeout(STALLED, next(socket, bytes, size)) => {
                    next.unwrap_or(Err(Cut::Stalled))
                }
                () = signed_out_signal(signed_out) => Err(Cut::SignedOut),
            };
            match next {
                Ok(None) => Ok(None),
                Ok(Some(chunk)) => {
                    let bytes = bytes + chunk.len() as u64;
                    Ok(Some((chunk.into(), (socket, signed_out, cut, bytes))))
                }
                Err(why) => {
                    *cut = Some(why);
                    Err(why)
                }
            }
        },
    )
}

/// Says that the container took `bytes`, then waits for more, if the file has more.
async fn next(socket: &mut WebSocket, bytes: u64, size: u64) -> Result<Option<Bytes>, Cut> {
    if !send_frame(socket, &UploadFrame::Received { bytes }).await {
        return Err(Cut::Gone);
    }
    if bytes >= size {
        return Ok(None);
    }
    loop {
        match socket.recv().await {
            Some(Ok(Message::Binary(chunk))) => return Ok(Some(chunk)),
            Some(Ok(Message::Text(_) | Message::Ping(_) | Message::Pong(_))) => {}
            Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(Cut::Gone),
        }
    }
}
