//! A terminal in a container, over a WebSocket, as the person.
//!
//! `GET /api/v1/projects/{project}/pods/{pod}/exec?container=…&command=…` upgrades to a
//! WebSocket [rfc6455] and runs the command in the container through `pods/exec` with the
//! person's credential, with standard input and a TTY, as `kubectl exec -it` does
//! [k8s-exec]. Opening it takes `create` on `pods/exec`, which Zeabur asks kube-apiserver about
//! first (a `SelfSubjectAccessReview`): the WebSocket handshake is a GET, which RBAC checks as
//! `get` [k8s-verbs], and only from Kubernetes 1.31 does kube-apiserver also require `create`, as
//! it always has for `kubectl exec` over SPDY [kep-4006]. Like every request, the terminal goes
//! with the person's credential
//! ([`ClusterAccess::for_request`](crate::access::ClusterAccess::for_request)). `command` may
//! repeat, one argument each, as in the Kubernetes API; it defaults to `/bin/sh`. Images without a
//! shell (distroless images [distroless]) end the session at once with `command-not-found`, which
//! the interface explains; a `debugContainer` plan adds an ephemeral container with a shell to the
//! pod, and `container` names it to open a terminal there ([`super::debug`]).
//!
//! # Protocol
//!
//! Binary messages carry terminal bytes: from the browser, standard input; to it, what the
//! terminal shows (standard output and standard error, which the TTY merges). Text messages are
//! JSON control frames, tagged by `type` ([`ClientFrame`], [`ServerFrame`]):
//!
//! | Direction | Frame | Meaning |
//! |---|---|---|
//! | to the server | `{"type":"resize","cols":80,"rows":24}` | the terminal's new size |
//! | to the browser | `{"type":"ready","container":"web"}` | the process runs; bytes may flow |
//! | to the browser | `{"type":"exit","code":0}` | the process ended; `reason` `command-not-found` or `failed` (with `message`) instead of a code |
//! | to the browser | `{"type":"error","problem":{…}}` | the terminal could not be opened (a problem) |
//!
//! Unknown frames are ignored, so either side may add some. After `exit` or `error` the server
//! closes with `1000`. It also closes on its own with **`4001` "idle, reconnect"** after [`IDLE`]
//! without a byte either way. The kubelet has the same kind of limit
//! (`--streaming-connection-idle-timeout`, four hours by default [kubelet]); a browser tab is left
//! open more easily than a shell, so Zeabur's is shorter. When the person's session ends (sign-out,
//! its idle or absolute limit, a refused renewal), the server closes their terminals at once with
//! **`4002` "signed out"**.
//!
//! Codes 4000–4999 are for private use [rfc6455] (§7.4.2).
//!
//! # Privacy
//!
//! Nothing a terminal carries is logged or kept: bytes are copied from one side to the other.
//!
//! # References
//!
//! - [rfc6455] I. Fette and A. Melnikov, "The WebSocket Protocol," RFC 6455, IETF, Dec. 2011. <https://www.rfc-editor.org/rfc/rfc6455>
//! - [k8s-exec] The Kubernetes Authors, "Get a Shell to a Running Container," Kubernetes
//!   Documentation. <https://kubernetes.io/docs/tasks/debug/debug-application/get-shell-running-container/>
//! - [distroless] Google, "Distroless container images." <https://github.com/GoogleContainerTools/distroless>
//! - [kubelet] The Kubernetes Authors, "kubelet," Kubernetes Documentation. <https://kubernetes.io/docs/reference/command-line-tools-reference/kubelet/>
//!
//! [rfc6455]: https://www.rfc-editor.org/rfc/rfc6455
//! [k8s-exec]: https://kubernetes.io/docs/tasks/debug/debug-application/get-shell-running-container/
//! [k8s-verbs]: https://kubernetes.io/docs/reference/access-authn-authz/authorization/#determine-the-request-verb
//! [kep-4006]: https://github.com/kubernetes/enhancements/tree/master/keps/sig-api-machinery/4006-transition-spdy-to-websockets
//! [distroless]: https://github.com/GoogleContainerTools/distroless
//! [kubelet]: https://kubernetes.io/docs/reference/command-line-tools-reference/kubelet/

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use axum::extract::{FromRef, FromRequestParts, RawQuery};
use axum::http::request::Parts;
use axum::response::Response;
use futures_util::{Sink, SinkExt as _, StreamExt as _};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_kube::{
    Cluster, ClusterExt as _, ExecRequest, ExecSession, ExitStatus, ResourceRef, TerminalSize,
};

use crate::error::{ApiError, Problems, get_read, read_problem, review_refusal};
use crate::extract::{Path, WebSocketUpgrade};
use crate::handlers::AppState;

/// How long a terminal may stay without a byte either way before the server closes it.
pub const IDLE: Duration = Duration::from_mins(15);

/// The command run when the request names none.
const DEFAULT_COMMAND: &str = "/bin/sh";

/// Standard input waiting for the process: once this much is pending, the server stops reading
/// from the browser until the process takes it.
const MAX_PENDING_INPUT: usize = 256 * 1024;

/// How long the output may take to end after the process has exited.
const DRAIN: Duration = Duration::from_secs(2);

/// How long the browser may take to accept the close message.
const CLOSING: Duration = Duration::from_secs(1);

/// The close code after [`IDLE`], and of an upload whose browser sends nothing more.
pub const CLOSE_IDLE: u16 = 4001;

/// The close code when the person's session ends.
pub const CLOSE_SIGNED_OUT: u16 = 4002;

/// A control frame from the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ClientFrame {
    /// The terminal's new size, in character cells.
    Resize {
        /// Columns.
        cols: u16,
        /// Rows.
        rows: u16,
    },
}

/// How a terminal's process ended, when it gave no exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ExitReason {
    /// The command is not in the image: a distroless image has no shell.
    CommandNotFound,
    /// The container runtime or the connection ended it; see `message`.
    Failed,
}

/// A control frame to the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ServerFrame {
    /// The process runs; terminal bytes may flow.
    Ready {
        /// The container it runs in.
        container: String,
    },
    /// The process ended.
    Exit {
        /// Its exit code, when it exited on its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        /// Why it ended, when there is no code.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<ExitReason>,
        /// The container runtime's message, for `failed`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// The terminal could not be opened.
    Error {
        /// What went wrong.
        problem: Box<Problem>,
    },
}

impl From<ExitStatus> for ServerFrame {
    fn from(status: ExitStatus) -> Self {
        let (code, reason, message) = match status {
            ExitStatus::Exited(code) => (Some(code), None, None),
            ExitStatus::CommandNotFound => (None, Some(ExitReason::CommandNotFound), None),
            ExitStatus::Failed(message) => (None, Some(ExitReason::Failed), Some(message)),
        };
        Self::Exit {
            code,
            reason,
            message,
        }
    }
}

/// A terminal's query string.
#[derive(Debug, Default)]
struct ExecQuery {
    container: Option<String>,
    command: Vec<String>,
}

impl ExecQuery {
    fn parse(query: Option<&str>) -> Self {
        let mut parsed = Self::default();
        for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            match &*name {
                "container" if !value.is_empty() => parsed.container = Some(value.into_owned()),
                "command" => parsed.command.push(value.into_owned()),
                _ => {}
            }
        }
        if parsed.command.is_empty() {
            parsed.command.push(DEFAULT_COMMAND.to_owned());
        }
        parsed
    }
}

/// The person opening a terminal: their cluster and how long a terminal may idle.
pub(crate) struct Terminal {
    pub(crate) cluster: Arc<dyn Cluster>,
    pub(crate) idle: Duration,
    /// The person's token, for a tools pod (see the `tools` module).
    pub(crate) handoff: Option<crate::access::Handoff>,
    /// Turns `true` or closes when the person's session ends.
    pub(crate) signed_out: Option<tokio::sync::watch::Receiver<bool>>,
    /// Receives [`Feature::TerminalOpened`](zeabur_telemetry::Feature) once a session is ready.
    pub(crate) used: Option<crate::used::Used>,
}

impl<S> FromRequestParts<S> for Terminal
where
    S: Send + Sync,
    AppState: FromRef<S>,
{
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let state = AppState::from_ref(state);
        let terminal = state
            .access
            .for_request(parts)
            .map_err(ApiError)
            .map(|cluster| Self {
                cluster,
                idle: state.terminal_idle,
                handoff: state.access.handoff(parts),
                signed_out: state.access.signed_out(parts),
                used: state.used.clone(),
            });
        std::future::ready(terminal)
    }
}

/// A terminal in a container, over a WebSocket.
///
/// Binary messages carry terminal bytes both ways; text messages are JSON control frames,
/// `ClientFrame` to the server and `ServerFrame` to the browser. The handshake answers `101
/// Switching Protocols`; every later failure (`403` with `denied` naming `create` on `pods/exec`; a
/// pod or container that does not exist, a container that is not running) arrives as an `error`
/// frame, which a browser can read where it cannot read a refused handshake. After `exit` or
/// `error` the server closes with `1000`; it closes with `4001` after 15 minutes without a byte
/// either way. A handshake from another origin is refused with `403`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/pods/{pod}/exec", tag = "pods",
    operation_id = "openPodTerminal",
    params(("project" = crate::rules::ProjectName, Path), ("pod" = String, Path),
           ("container" = Option<String>, Query, description = "The container; by default the one the pod's `kubectl.kubernetes.io/default-container`\nannotation names, or its first."),
           ("command" = Option<Vec<String>>, Query, description = "The command, one argument per parameter (`command=ls&command=-l`); `/bin/sh` by default.")),
    responses((status = 101, description = "Switched to the terminal's WebSocket"),
              Problems<401>,
              Problems<403>))]
pub(crate) async fn exec(
    upgrade: WebSocketUpgrade,
    terminal: Terminal,
    Path((project, pod)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    let query = ExecQuery::parse(query.as_deref());
    upgrade
        .0
        .on_upgrade(move |socket| run(socket, terminal, project, pod, query))
}

async fn run(
    mut socket: WebSocket,
    terminal: Terminal,
    project: String,
    pod: String,
    query: ExecQuery,
) {
    let opened = open(&*terminal.cluster, &project, &pod, query).await;
    let (container, session) = match opened {
        Ok(opened) => opened,
        Err(problem) => {
            let frame = ServerFrame::Error { problem: problem.0 };
            if send_frame(&mut socket, &frame).await {
                close(&mut socket, 1000, "").await;
            }
            return;
        }
    };
    if send_frame(&mut socket, &ServerFrame::Ready { container }).await {
        if let Some(used) = &terminal.used {
            used(zeabur_telemetry::Feature::TerminalOpened);
        }
        relay(socket, session, terminal.idle, terminal.signed_out).await;
    }
}

/// Checks the pod and container as `kubectl exec` does (it reads the pod first), then starts the
/// command.
async fn open(
    cluster: &dyn Cluster,
    project: &str,
    pod: &str,
    query: ExecQuery,
) -> Result<(String, ExecSession), ApiError> {
    let pods = ResourceRef::new("", "v1", "pods", "Pod");
    let what = format!("pod {pod}");
    let object = cluster
        .find_object(&pods, Some(project), pod)
        .await
        .map_err(|e| read_problem(e, &what, get_read("", "pods", Some(project), pod)))?
        .ok_or_else(|| Problem::new(Kind::NotFound, format!("There is no pod named {pod}.")))?;
    let object: Pod = object
        .try_parse()
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
    let container = pick_container(&object, pod, query.container)?;
    let what = format!("a terminal in pod {pod}");
    review_exec(cluster, exec_right(project, pod), &what).await?;
    let request = ExecRequest {
        container: container.clone(),
        command: query.command,
    };
    let session = cluster
        .exec(project, pod, &request)
        .await
        .map_err(|e| exec_refusal(read_problem(e, &what, exec_right(project, pod))))?;
    Ok((container, session))
}

/// Refuses `what` unless kube-apiserver says that the person has `right`, a `create` on
/// `pods/exec`, which it does not ask of every WebSocket (see the module documentation). When it
/// does not answer, the problem says that and not that the person lacks the right.
pub(crate) async fn review_exec(
    cluster: &dyn Cluster,
    right: Denied,
    what: &str,
) -> Result<(), ApiError> {
    match cluster.review_access(&right).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(exec_refusal(review_refusal(what, right))),
        Err(error) => Err(read_problem(
            error,
            &format!("whether you may open {what}"),
            right,
        )),
    }
}

/// `create` on `pods/exec`, which a terminal takes.
pub(crate) fn exec_right(namespace: &str, pod: &str) -> Denied {
    Denied::new("create", "", "pods/exec", Some(namespace), Some(pod))
}

/// R8: the one right a terminal needs, which an administrator can grant in this project alone;
/// the web interface shows the Role and RoleBinding.
pub(crate) fn exec_refusal(mut refusal: ApiError) -> ApiError {
    if refusal.0.kind == Kind::Forbidden {
        refusal.0.fix_for_occasion(
            "Ask a cluster administrator for `get` and `create` on `pods/exec` in this \
             project; it grants only that, in this project only.",
            zeabur_core::message::Message::new("problem.forbidden.fix.sendGrant"),
        );
    }
    refusal
}

/// A container that is not running.
pub(crate) struct NotRunning {
    /// Why, from its status (`CrashLoopBackOff`, `CreateContainerConfigError`), if it says.
    pub reason: Option<String>,
}

/// Whether `container` of `pod` is not running; `None` when it runs.
pub(crate) fn not_running(pod: &Pod, container: &str) -> Option<NotRunning> {
    let state = pod
        .status
        .iter()
        .flat_map(|s| {
            s.container_statuses
                .iter()
                .chain(&s.ephemeral_container_statuses)
                .flatten()
        })
        .find(|s| s.name == container)
        .and_then(|s| s.state.as_ref());
    if state.is_some_and(|s| s.running.is_some()) {
        return None;
    }
    let reason = state.and_then(|s| {
        s.waiting
            .as_ref()
            .and_then(|w| w.reason.clone())
            .or_else(|| s.terminated.as_ref().and_then(|t| t.reason.clone()))
    });
    Some(NotRunning { reason })
}

/// The container asked for, or the pod's default; refused when the pod has no such container or
/// it is not running. An ephemeral container (a debug container) is one only when asked for by
/// name.
pub(crate) fn pick_container(
    pod: &Pod,
    name: &str,
    asked: Option<String>,
) -> Result<String, ApiError> {
    let spec = pod.spec.as_ref();
    let containers: Vec<&str> = spec
        .iter()
        .flat_map(|s| &s.containers)
        .map(|c| c.name.as_str())
        .collect();
    let is_ephemeral = |name: &str| {
        spec.iter()
            .flat_map(|s| s.ephemeral_containers.iter().flatten())
            .any(|c| c.name == name)
    };
    let default = pod
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get("kubectl.kubernetes.io/default-container"))
        .map(String::as_str)
        .filter(|d| containers.contains(d))
        .or_else(|| containers.first().copied());
    let container = match asked {
        Some(asked) if containers.contains(&asked.as_str()) || is_ephemeral(&asked) => asked,
        Some(asked) => {
            return Err(Problem::new(
                Kind::NotFound,
                format!("Pod {name} has no container {asked}."),
            )
            .into());
        }
        None => default
            .ok_or_else(|| Problem::new(Kind::NotFound, format!("Pod {name} has no containers.")))?
            .to_owned(),
    };
    let Some(stopped) = not_running(pod, &container) else {
        return Ok(container);
    };
    let why = stopped
        .reason
        .map_or_else(String::new, |reason| format!(" ({reason})"));
    let mut problem = Problem::new(
        Kind::Conflict,
        format!("Container {container} in pod {name} is not running{why}."),
    );
    problem.fix_for_occasion(
        "Wait until it runs; its logs and events say why it doesn't.",
        zeabur_core::message::Message::new("problem.conflict.fix.waitForContainer"),
    );
    Err(problem.into())
}

/// How far a terminal's process has come.
enum Process {
    Runs,
    /// It ended; what it printed last may still be on its way.
    Ended(ExitStatus),
    /// The browser is being told how it ended.
    Told,
}

/// Copies bytes both ways until the process ends, the browser leaves, the person's session ends
/// or the terminal idles.
///
/// No side waits for another: standard input is written as the process takes it, and while the
/// browser takes output slowly, or not at all, input, sign-out and the idle limit still count. One
/// piece of output is on its way at a time, so a slow browser slows the process.
pub(crate) async fn relay(
    socket: WebSocket,
    session: ExecSession,
    idle: Duration,
    mut signed_out: Option<tokio::sync::watch::Receiver<bool>>,
) {
    let (mut browser, mut messages) = socket.split();
    let ExecSession {
        mut input,
        mut output,
        mut resize,
        mut exit,
    } = session;
    let idle_timer = tokio::time::sleep(idle);
    let drain_timer = tokio::time::sleep(DRAIN);
    tokio::pin!(idle_timer, drain_timer);
    let mut pending = Vec::new();
    let mut buffer = vec![0_u8; 16 * 1024];
    let mut output_open = true;
    let mut sending = false;
    let mut process = Process::Runs;
    let (code, reason) = loop {
        if !output_open && !sending {
            process = match process {
                Process::Runs => Process::Runs,
                Process::Ended(status) => {
                    let Some(frame) = text(&ServerFrame::from(status)) else {
                        return;
                    };
                    if browser.feed(frame).await.is_err() {
                        return;
                    }
                    sending = true;
                    Process::Told
                }
                Process::Told => break (1000, ""),
            };
        }
        let mut active = true;
        tokio::select! {
            message = messages.next(), if pending.len() < MAX_PENDING_INPUT => match message {
                Some(Ok(Message::Binary(bytes))) => pending.extend_from_slice(&bytes),
                Some(Ok(Message::Text(text))) => {
                    if let Ok(ClientFrame::Resize { cols, rows }) = serde_json::from_str(&text) {
                        resize(TerminalSize { cols, rows });
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => active = false,
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
            },
            written = input.write(&pending), if !pending.is_empty() => match written {
                Ok(written) => drop(pending.drain(..written.min(pending.len()))),
                // The process closed its standard input; what is typed has nowhere to go.
                Err(_) => pending.clear(),
            },
            read = output.read(&mut buffer), if output_open && !sending => match read {
                Ok(0) | Err(_) => output_open = false,
                Ok(read) => {
                    let chunk = Bytes::copy_from_slice(buffer.get(..read).unwrap_or_default());
                    // Only queued, which does not wait: everything before it was flushed.
                    if browser.feed(Message::Binary(chunk)).await.is_err() {
                        return;
                    }
                    sending = true;
                }
            },
            sent = browser.flush(), if sending => match sent {
                Ok(()) => sending = false,
                Err(_) => return,
            },
            status = &mut exit, if matches!(process, Process::Runs) => {
                process = Process::Ended(status);
                drain_timer.as_mut().reset(tokio::time::Instant::now() + DRAIN);
            },
            () = &mut drain_timer, if output_open && matches!(process, Process::Ended(_)) => {
                output_open = false;
            },
            () = signed_out_signal(&mut signed_out) => break (CLOSE_SIGNED_OUT, "signed out"),
            () = &mut idle_timer => break (CLOSE_IDLE, "idle, reconnect"),
        }
        if active {
            idle_timer
                .as_mut()
                .reset(tokio::time::Instant::now() + idle);
        }
    };
    close(&mut browser, code, reason).await;
}

/// Completes when the session ends: the channel turns `true` at sign-out and closes when the
/// session ends any other way. Never completes when nobody signs in.
pub(crate) async fn signed_out_signal(signed_out: &mut Option<tokio::sync::watch::Receiver<bool>>) {
    match signed_out {
        Some(receiver) => {
            drop(receiver.wait_for(|ended| *ended).await);
        }
        None => std::future::pending().await,
    }
}

/// A control frame as a message.
fn text(frame: &impl Serialize) -> Option<Message> {
    let text = serde_json::to_string(frame).ok()?;
    Some(Message::Text(text.into()))
}

/// Sends a control frame; `false` when the browser is gone.
pub(crate) async fn send_frame(socket: &mut WebSocket, frame: &(impl Serialize + Sync)) -> bool {
    let Some(message) = text(frame) else {
        return false;
    };
    socket.send(message).await.is_ok()
}

/// Closes the connection with `code`. A browser that takes nothing does not hold it open.
pub(crate) async fn close(
    socket: &mut (impl Sink<Message> + Unpin + Send),
    code: u16,
    reason: &'static str,
) {
    let frame = CloseFrame {
        code,
        reason: reason.into(),
    };
    // The browser may already be gone; there is nobody left to tell.
    let _gone = tokio::time::timeout(CLOSING, socket.send(Message::Close(Some(frame)))).await;
}

#[cfg(test)]
mod tests {
    use axum::extract::WebSocketUpgrade as Upgrade;
    use tokio::io::{DuplexStream, duplex};
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    use super::*;

    const WAIT: Duration = Duration::from_secs(10);

    /// One connection in memory, whose buffers stay as small as they are made.
    struct Once(Option<DuplexStream>);

    impl axum::serve::Listener for Once {
        type Io = DuplexStream;
        type Addr = ();

        async fn accept(&mut self) -> (DuplexStream, ()) {
            match self.0.take() {
                Some(stream) => (stream, ()),
                None => std::future::pending().await,
            }
        }

        fn local_addr(&self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A terminal whose browser has stopped reading, with its output held up.
    struct Stalled {
        browser: tokio_tungstenite::WebSocketStream<DuplexStream>,
        /// What the process reads.
        typed: DuplexStream,
        sign_out: tokio::sync::watch::Sender<bool>,
        /// Ends when the relay drops the session.
        session: tokio::sync::oneshot::Receiver<()>,
        _printed: DuplexStream,
    }

    async fn stalled(idle: Duration) -> Stalled {
        let (input, typed) = duplex(4096);
        let (mut printed, output) = duplex(4096);
        let (held, session) = tokio::sync::oneshot::channel::<()>();
        let (sign_out, signed_out) = tokio::sync::watch::channel(false);
        let terminal = ExecSession {
            input: Box::pin(input),
            output: Box::pin(output),
            resize: Box::new(|_| {}),
            exit: Box::pin(async move {
                let _held = held;
                std::future::pending().await
            }),
        };
        let terminal = Arc::new(std::sync::Mutex::new(Some((terminal, signed_out))));
        let route = axum::routing::any(move |upgrade: Upgrade| {
            let (session, signed_out) = terminal.lock().unwrap().take().unwrap();
            std::future::ready(
                upgrade.on_upgrade(move |socket| relay(socket, session, idle, Some(signed_out))),
            )
        });
        let (near, far) = duplex(4096);
        let router = axum::Router::new().route("/", route);
        tokio::spawn(async move { axum::serve(Once(Some(far)), router).await.unwrap() });
        let (browser, _) = tokio_tungstenite::client_async("ws://localhost/", near)
            .await
            .unwrap();
        let flood = vec![b'y'; 64 * 1024];
        // Until every buffer is full and nothing more is taken.
        while tokio::time::timeout(Duration::from_millis(300), printed.write_all(&flood))
            .await
            .is_ok()
        {}
        Stalled {
            browser,
            typed,
            sign_out,
            session,
            _printed: printed,
        }
    }

    #[tokio::test]
    async fn input_reaches_a_process_whose_output_is_held_up() {
        let mut terminal = stalled(IDLE).await;
        terminal
            .browser
            .send(ClientMessage::binary(vec![3]))
            .await
            .unwrap();
        let read = tokio::time::timeout(WAIT, terminal.typed.read_u8()).await;
        assert_eq!(read.expect("Ctrl+C did not arrive").unwrap(), 3);
    }

    #[tokio::test]
    async fn signing_out_ends_a_terminal_whose_browser_reads_nothing() {
        let terminal = stalled(IDLE).await;
        terminal.sign_out.send_replace(true);
        let ended = tokio::time::timeout(WAIT, terminal.session).await;
        assert!(ended.is_ok(), "the session is still open");
    }

    #[tokio::test]
    async fn a_terminal_whose_browser_reads_nothing_idles() {
        let terminal = stalled(Duration::from_secs(1)).await;
        let ended = tokio::time::timeout(WAIT, terminal.session).await;
        assert!(ended.is_ok(), "the session is still open");
    }

    #[test]
    fn the_command_defaults_to_a_shell_and_keeps_its_arguments_in_order() {
        let query = ExecQuery::parse(Some("container=web"));
        assert_eq!(query.command, ["/bin/sh"]);
        let query = ExecQuery::parse(Some("command=ls&command=-l&command=%2Fetc%20x"));
        assert_eq!(query.command, ["ls", "-l", "/etc x"]);
        assert_eq!(query.container, None);
    }
}
