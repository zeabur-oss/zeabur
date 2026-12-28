//! A terminal with `kubectl` and `helm` that act as the person, in a short-lived tools pod.
//!
//! A plan creates the pod (the `clusterTools` change for a project, see `zeabur_plan::terminal`;
//! `cluster::tools` for the whole cluster); these endpoints use it.
//!
//! | Method and path | What it does |
//! |---|---|
//! | `GET /api/v1/projects/{p}/tools` | the person's tools pods and how they are doing; deletes those that have stopped or whose terminals closed |
//! | `GET /api/v1/projects/{p}/tools/{name}/terminal` | a terminal in it, over a WebSocket, as `pods/exec` (see `pods::exec`) |
//! | `DELETE /api/v1/projects/{p}/tools/{name}` | deletes it |
//!
//! `cluster::tools` serves the same for an administrator's cluster tools pods (`Scope`).
//!
//! # Where tools pods run
//!
//! Every tools pod, a project's or the cluster's, goes in one namespace, the chart's
//! `terminal.namespace` (`zeabur-terminals`). The chart lets Zeabur's own service account create,
//! list, read and delete pods there and run commands in them, and nothing more; members get no
//! rights there. Before Zeabur plans, lists, deletes or opens a tools pod, it asks kube-apiserver
//! as the person (`SelfSubjectAccessReview`) whether they may `create` `pods/exec` in the
//! project, and for the cluster's whether they may do everything everywhere. Only then does it
//! use its service account. It tells the person's pods from others' by their labels and the
//! person's own user name.
//!
//! On a person's own computer (`zeaburctl ui`), Zeabur has no token of the person's to hand over
//! and no service account, so there is no tools terminal: the person runs `kubectl` there.
//!
//! # The credential
//!
//! The pod's spec holds no credential. Each time a terminal opens, Zeabur writes a kubeconfig with
//! the person's current token into the pod's memory-backed `~/.kube`, through standard input of a
//! command run in it with `pods/exec` (`Cluster::run`), so it never appears in an object, an
//! environment variable, a command line or a log. It names kube-apiserver's in-cluster address, the
//! CA from the pod's `kube-root-ca.crt`, and the project as the namespace (`default` in a cluster
//! tools pod). The token is the one the session uses (minutes long; see `zeabur_auth`), and
//! kube-apiserver accepts it until it expires: Zeabur cannot revoke it. The next terminal writes a
//! fresh token. `kubectl` and `helm` in the pod are wrappers that refuse to run once the token has
//! expired, with a message saying to reopen the terminal.
//!
//! # Lifetime
//!
//! When the last terminal of a pod closes, Zeabur deletes the kubeconfig at once, and the pod
//! after a grace period (a minute by default, for a reconnect). If the server restarted
//! meanwhile, the pod still stops at its `activeDeadlineSeconds`, and the next status request
//! deletes it. A pod outlives the project it was opened from until then.
//!
//! # Who else can use the token
//!
//! Whoever may run commands in pods of the terminal namespace: Zeabur's service account, cluster
//! administrators, and any other subject a binding lets do so there or in every namespace; and a
//! node's administrator, who can read its memory. They could act as the person until the token
//! expires.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::extract::ws::WebSocket;
use axum::http::StatusCode;
use axum::response::Response;
use kube::config::{AuthInfo, Context, Kubeconfig, NamedAuthInfo, NamedCluster, NamedContext};
use secrecy::zeroize::Zeroizing;
use secrecy::{ExposeSecret as _, SecretString};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ExecRequest, ExitStatus, WriteRequest};
use zeabur_plan::terminal::{self as plans, TOOLS_CONTAINER, TOOLS_PROJECT_ANNOTATION, ToolsScope};

use crate::access::{Handoff, OwnAccess, OwnAccessError};
use crate::cluster::{require_admin, server_terminal};
use crate::error::{ApiError, Problems, read_problem, review_refusal};
use crate::extract::{Json, Path, WebSocketUpgrade};
use crate::handlers::{AppState, Person};
use crate::pods::exec::{self, ServerFrame, Terminal};
use crate::projects::writes::terminal::{list_pods, local_mode, read_pod};
use crate::settings::TerminalSettings;

/// kube-apiserver's address inside the cluster, which its serving certificate names
/// [k8s-access-api].
///
/// [k8s-access-api]: https://kubernetes.io/docs/tasks/run-application/access-api-from-pod/#directly-accessing-the-rest-api
const IN_CLUSTER_SERVER: &str = "https://kubernetes.default.svc";

/// How long after its deadline a tools pod that still shows as running is deleted anyway.
const SWEEP_SLACK_SECONDS: i64 = 5 * 60;

/// What a tools pod is for, as its routes name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    /// The project of `/api/v1/projects/{p}/tools`.
    Project(String),
    /// The whole cluster, for an administrator: `/api/v1/cluster/tools`.
    Cluster,
    /// The root shell of this node, from a cluster tools pod.
    Server(String),
}

/// Why a cluster tools terminal is for cluster administrators only.
pub(crate) const CLUSTER_ADMIN: &str =
    "kubectl and helm in it act with your admin rights across the cluster.";

impl Scope {
    pub(crate) fn tools(&self) -> ToolsScope<'_> {
        match self {
            Self::Project(project) => ToolsScope::Project(project),
            Self::Cluster | Self::Server(_) => ToolsScope::Cluster,
        }
    }

    /// Where `kubectl` acts, for the greeting.
    fn place(&self) -> String {
        match self {
            Self::Project(project) => format!("in project {project}"),
            Self::Cluster | Self::Server(_) => format!(
                "across the cluster, starting in namespace {}",
                plans::CLUSTER_TOOLS_START
            ),
        }
    }

    /// Refused unless kube-apiserver says the person may run commands in the project's pods, or,
    /// for the cluster, do everything everywhere. `cluster` is the person's.
    pub(crate) async fn allowed(&self, cluster: &dyn Cluster) -> Result<(), ApiError> {
        match self {
            Self::Project(project) => {
                let right = exec_in(project);
                match cluster.review_access(&right).await {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(exec::exec_refusal(review_refusal(
                        &format!("a kubectl terminal for project {project}"),
                        right,
                    ))),
                    Err(error) => Err(read_problem(
                        error,
                        "whether you may run commands in the project's pods",
                        right,
                    )),
                }
            }
            Self::Cluster => {
                require_admin(cluster, "a kubectl terminal for the cluster", CLUSTER_ADMIN).await
            }
            Self::Server(_) => {
                require_admin(cluster, "a server terminal", server_terminal::ROOT).await
            }
        }
    }
}

/// `create` on `pods/exec` in `namespace`, for any pod.
fn exec_in(namespace: &str) -> Denied {
    Denied::new("create", "", "pods/exec", Some(namespace), None)
}

async fn tools<'a>(
    own: &'a OwnAccess,
    namespace: &str,
) -> Result<&'a Arc<dyn Cluster>, OwnAccessError> {
    for (resource, verbs) in [
        ("pods", &["create", "get", "list", "delete"][..]),
        ("pods/exec", &["create", "get"][..]),
    ] {
        for verb in verbs {
            own.check(Denied::new(verb, "", resource, Some(namespace), None))
                .await?;
        }
    }
    own.client.as_ref().ok_or(OwnAccessError::Unavailable)
}

pub(crate) async fn client<'a>(
    own: &'a OwnAccess,
    namespace: &str,
) -> Result<&'a Arc<dyn Cluster>, ApiError> {
    use zeabur_core::message::Message;

    tools(own, namespace).await.map_err(|reason| {
        let (code, summary, title, fix, key) = match reason {
            OwnAccessError::DisabledByAdmin => (
                "disabled_by_admin",
                "problem.summary.toolsDisabled",
                "An administrator turned off kubectl terminals.",
                "You can still open a terminal in a container.",
                "problem.unavailable.fix.containerTerminal",
            ),
            OwnAccessError::Unavailable => (
                "unavailable",
                "problem.summary.toolsUnavailable",
                "Zeabur couldn't verify its permissions for pods and pods/exec to start a kubectl terminal.",
                "Try again in a moment.",
                "problem.unavailable.fix.tryAgainSoon",
            ),
        };
        let mut problem = Problem::new(Kind::Unavailable, title);
        title.clone_into(&mut problem.title);
        problem.summary = Message::new(summary);
        problem.code = Some(code.to_owned());
        problem.fix_for_occasion(fix, Message::new(key));
        ApiError::from(problem)
    })
}

/// The open terminals of each tools pod, by `namespace/name`.
#[derive(Debug, Default)]
pub struct Sessions {
    open: Mutex<HashMap<String, Open>>,
}

#[derive(Debug, Default)]
struct Open {
    /// Orders credential setup and cleanup on this server, never held during the shell or grace
    /// period.
    gate: Arc<tokio::sync::Mutex<()>>,
    terminals: usize,
    /// Bumped each time the last terminal closes, so a deletion scheduled then is dropped once
    /// another terminal has opened and closed meanwhile.
    closings: u64,
    /// When the last terminal closed or the first one failed to open, while none is open.
    idle_since: Option<Timestamp>,
}

impl Sessions {
    fn gate(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut open = self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(&open.entry(key.to_owned()).or_default().gate)
    }

    fn opened(&self, key: &str) {
        if let Ok(mut open) = self.open.lock() {
            let entry = open.entry(key.to_owned()).or_default();
            entry.terminals += 1;
            entry.idle_since = None;
        }
    }

    /// One terminal closed at `now`; the closing's number when it was the last.
    fn closed(&self, key: &str, now: Timestamp) -> Option<u64> {
        let mut open = self.open.lock().ok()?;
        let entry = open.get_mut(key)?;
        entry.terminals = entry.terminals.saturating_sub(1);
        let last = (entry.terminals == 0).then(|| {
            entry.closings += 1;
            entry.idle_since = Some(now);
            entry.closings
        });
        drop(open);
        last
    }

    /// A terminal did not open at `now`. A pod without a terminal is idle from then on, unless it
    /// was idle before.
    fn failed(&self, key: &str, now: Timestamp) {
        if let Ok(mut open) = self.open.lock() {
            let entry = open.entry(key.to_owned()).or_default();
            if entry.terminals == 0 {
                entry.idle_since.get_or_insert(now);
            }
        }
    }

    /// Whether no terminal opened since `closing`.
    fn still_closed(&self, key: &str, closing: u64) -> bool {
        self.open.lock().is_ok_and(|open| {
            open.get(key)
                .is_some_and(|o| o.terminals == 0 && o.closings == closing)
        })
    }

    /// Whether the pod's last terminal closed more than `grace` before `now`, none open since.
    fn idle_past(&self, key: &str, grace: std::time::Duration, now: Timestamp) -> bool {
        let grace = i64::try_from(grace.as_secs()).unwrap_or(i64::MAX);
        self.open.lock().is_ok_and(|open| {
            open.get(key)
                .and_then(|o| o.idle_since.filter(|_| o.terminals == 0))
                .is_some_and(|since| now.as_second() >= since.as_second().saturating_add(grace))
        })
    }

    fn forget(&self, key: &str) {
        if let Ok(mut open) = self.open.lock() {
            open.remove(key);
        }
    }

    fn terminals(&self, key: &str) -> usize {
        self.open
            .lock()
            .ok()
            .and_then(|open| open.get(key).map(|o| o.terminals))
            .unwrap_or(0)
    }
}

/// A tools pod of the person's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ToolsPodStatus {
    /// Its name.
    pub name: String,
    /// Its namespace.
    pub namespace: String,
    /// The project it was opened from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Its image.
    pub image: String,
    /// The pod's phase: `Pending`, `Running`, `Succeeded`, `Failed`.
    pub phase: String,
    /// Whether a terminal can open in it now.
    pub ready: bool,
    /// When it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When it stops whatever happens (`activeDeadlineSeconds` after it started).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stops_at: Option<Timestamp>,
    /// How many terminals are open in it on this server.
    pub terminals: usize,
    /// Why it does not start, when it cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Box<Problem>>,
}

/// The person's tools pods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ToolsStatus {
    /// The namespace these tools pods go in.
    pub namespace: String,
    /// Whether Zeabur can open a tools terminal here; `false` in local mode, which holds no
    /// token to hand over and no service account.
    pub available: bool,
    /// Why tools are unavailable in the cluster.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<OwnAccessError>,
    /// The person's tools pods there that have not stopped and are not being deleted, oldest
    /// first.
    pub pods: Vec<ToolsPodStatus>,
    /// The tools pods this request deleted. They had stopped or outlived their deadline.
    pub deleted: Vec<String>,
}

fn stops_at(pod: &Pod) -> Option<Timestamp> {
    let started = pod.status.as_ref()?.start_time.as_ref()?.0;
    let deadline = pod.spec.as_ref()?.active_deadline_seconds?;
    Timestamp::from_second(started.as_second().saturating_add(deadline)).ok()
}

fn pod_status(pod: &Pod, sessions: &Sessions) -> ToolsPodStatus {
    let name = pod.metadata.name.clone().unwrap_or_default();
    let namespace = pod.metadata.namespace.clone().unwrap_or_default();
    let image = pod
        .spec
        .iter()
        .flat_map(|s| &s.containers)
        .next()
        .and_then(|c| c.image.clone())
        .unwrap_or_default();
    let state = pod
        .status
        .iter()
        .flat_map(|s| s.container_statuses.iter().flatten())
        .find(|s| s.name == TOOLS_CONTAINER)
        .and_then(|s| s.state.as_ref());
    let ready =
        state.is_some_and(|s| s.running.is_some()) && pod.metadata.deletion_timestamp.is_none();
    let problem = state.and_then(|s| {
        let waiting = s.waiting.as_ref()?;
        crate::pods::debug::start_problem(
            &image,
            TOOLS_CONTAINER,
            waiting.reason.as_deref()?,
            waiting.message.as_deref(),
            "terminal.toolsImage",
        )
    });
    let started_at = pod
        .status
        .as_ref()
        .and_then(|s| s.start_time.as_ref())
        .map(|t| t.0);
    ToolsPodStatus {
        terminals: sessions.terminals(&format!("{namespace}/{name}")),
        project: pod
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get(TOOLS_PROJECT_ANNOTATION))
            .cloned(),
        phase: pod
            .status
            .as_ref()
            .and_then(|s| s.phase.clone())
            .unwrap_or_else(|| "Pending".to_owned()),
        started_at,
        stops_at: stops_at(pod),
        name,
        namespace,
        image,
        ready,
        problem,
    }
}

pub(crate) fn delete_request(namespace: &str, pod: &Pod) -> WriteRequest {
    let name = pod.metadata.name.as_deref().unwrap_or_default();
    crate::projects::writes::write_request(
        namespace,
        &zeabur_plan::Target::of::<Pod>(name),
        &zeabur_plan::Write::Delete {
            uid: pod.metadata.uid.clone(),
            resource_version: pod.metadata.resource_version.clone(),
        },
    )
}

/// Whether a tools pod is done with: stopped, or past its deadline with slack, as when the
/// kubelet that should stop it is gone.
fn finished(pod: &Pod, now: Timestamp) -> bool {
    let stopped = matches!(
        pod.status.as_ref().and_then(|s| s.phase.as_deref()),
        Some("Succeeded" | "Failed")
    );
    let overdue = pod
        .metadata
        .creation_timestamp
        .as_ref()
        .zip(pod.spec.as_ref().and_then(|s| s.active_deadline_seconds))
        .is_some_and(|(created, deadline)| {
            now.as_second()
                > created
                    .0
                    .as_second()
                    .saturating_add(deadline)
                    .saturating_add(SWEEP_SLACK_SECONDS)
        });
    stopped || overdue
}

/// The person's tools pods in the project's tools namespace, deleting those that are done with.
#[utoipa::path(get, path = "/api/v1/projects/{project}/tools", tag = "pods",
    operation_id = "listToolsPods",
    params(("project" = crate::rules::ProjectName, Path)),
    responses((status = 200, body = ToolsStatus),
              Problems<403>))]
pub(crate) async fn status(
    State(state): State<AppState>,
    Person(cluster): Person,
    crate::handlers::Credential(handoff): crate::handlers::Credential,
    Path(project): Path<String>,
) -> Result<Json<ToolsStatus>, ApiError> {
    status_in(
        &state,
        cluster.as_ref(),
        handoff.is_some(),
        &Scope::Project(project),
    )
    .await
    .map(Json)
}

/// The person's tools pods for `scope`, deleting those that are done with. `cluster` is the
/// person's.
pub(crate) async fn status_in(
    state: &AppState,
    cluster: &dyn Cluster,
    available: bool,
    scope: &Scope,
) -> Result<ToolsStatus, ApiError> {
    let namespace = state.settings.terminal.namespace.clone();
    let mut pods = Vec::new();
    let mut deleted = Vec::new();
    let stopped = |unavailable| ToolsStatus {
        namespace: namespace.clone(),
        available: false,
        unavailable,
        pods: Vec::new(),
        deleted: Vec::new(),
    };
    if !available {
        return Ok(stopped(None));
    }
    scope.allowed(cluster).await?;
    let zeabur = match tools(&state.own, &namespace).await {
        Ok(client) => client,
        Err(reason) => return Ok(stopped(Some(reason))),
    };
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let key = plans::person_key(&identity.username);
    let now = (state.clock)();
    for pod in list_pods(zeabur.as_ref(), &namespace).await? {
        if !plans::is_tools_pod_of(&pod, &key, scope.tools()) {
            continue;
        }
        let name = pod.metadata.name.clone().unwrap_or_default();
        let key = format!("{namespace}/{name}");
        if pod.metadata.deletion_timestamp.is_some() {
            continue;
        }
        let due = || {
            finished(&pod, now)
                || state
                    .tools
                    .idle_past(&key, state.settings.terminal.tools_grace, now)
        };
        if due() {
            let _guard = state.tools.gate(&key).lock_owned().await;
            if due()
                && state.tools.terminals(&key) == 0
                && zeabur
                    .write(&delete_request(&namespace, &pod))
                    .await
                    .is_ok()
            {
                state.tools.forget(&key);
                deleted.push(name);
                continue;
            }
        }
        pods.push(pod_status(&pod, &state.tools));
    }
    pods.sort_by_key(|p| p.started_at);
    Ok(ToolsStatus {
        namespace,
        available,
        unavailable: None,
        pods,
        deleted,
    })
}

/// The person's tools pod `name`, read by Zeabur; `404` for anyone else's. `person` is the
/// person's cluster.
async fn own_pod(
    person: &dyn Cluster,
    zeabur: &dyn Cluster,
    namespace: &str,
    scope: &Scope,
    name: &str,
) -> Result<(Pod, String), ApiError> {
    let identity = person
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let pod = read_pod(zeabur, namespace, name).await?;
    if plans::is_tools_pod_of(&pod, &plans::person_key(&identity.username), scope.tools()) {
        Ok((pod, identity.username))
    } else {
        Err(ApiError::from(Problem::new(
            Kind::NotFound,
            format!("You have no tools pod named {name}."),
        )))
    }
}

/// Deletes a tools pod of the person's, as long as it is the one they read (`uid` and
/// `resourceVersion` preconditions); its terminals end with it.
#[utoipa::path(delete, path = "/api/v1/projects/{project}/tools/{name}", tag = "pods",
    operation_id = "deleteToolsPod",
    params(("project" = crate::rules::ProjectName, Path), ("name" = String, Path)),
    responses((status = 204, description = "Deleted"),
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<503>))]
pub(crate) async fn delete(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, name)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    delete_in(&state, cluster.as_ref(), &Scope::Project(project), &name).await
}

/// Deletes the person's tools pod `name` for `scope`. `cluster` is the person's.
pub(crate) async fn delete_in(
    state: &AppState,
    cluster: &dyn Cluster,
    scope: &Scope,
    name: &str,
) -> Result<StatusCode, ApiError> {
    scope.allowed(cluster).await?;
    let zeabur = client(&state.own, &state.settings.terminal.namespace).await?;
    let namespace = &state.settings.terminal.namespace;
    let (pod, _) = own_pod(cluster, zeabur.as_ref(), namespace, scope, name).await?;
    zeabur
        .write(&delete_request(namespace, &pod))
        .await
        .map_err(|error| ApiError::from(error.into_problem(&format!("pod {name}"))))?;
    Ok(StatusCode::NO_CONTENT)
}

/// The kubeconfig for the tools pod. It is cleared on drop.
fn kubeconfig(handoff: &Handoff, person: &str, start: &str) -> Zeroizing<Vec<u8>> {
    let config = |token: &str| Kubeconfig {
        api_version: Some("v1".to_owned()),
        kind: Some("Config".to_owned()),
        clusters: vec![NamedCluster {
            name: "zeabur".to_owned(),
            cluster: Some(kube::config::Cluster {
                server: Some(IN_CLUSTER_SERVER.to_owned()),
                certificate_authority: Some(plans::TOOLS_CA.to_owned()),
                ..kube::config::Cluster::default()
            }),
            ..NamedCluster::default()
        }],
        auth_infos: vec![NamedAuthInfo {
            name: person.to_owned(),
            auth_info: Some(AuthInfo {
                token: Some(SecretString::from(token)),
                ..AuthInfo::default()
            }),
            ..NamedAuthInfo::default()
        }],
        contexts: vec![NamedContext {
            name: "zeabur".to_owned(),
            context: Some(Context {
                cluster: "zeabur".to_owned(),
                user: Some(person.to_owned()),
                namespace: Some(start.to_owned()),
                ..Context::default()
            }),
            ..NamedContext::default()
        }],
        current_context: Some("zeabur".to_owned()),
        ..Kubeconfig::default()
    };
    let token = handoff.token.secret().expose_secret();
    // JSON writes one byte as at most six (`\u00XX`). With this capacity the buffer never moves,
    // so no copy of the token stays in freed memory.
    let rest = serde_json::to_vec(&config("")).map_or(0, |empty| empty.len());
    let mut out = Zeroizing::new(Vec::with_capacity(
        token.len().saturating_mul(6).saturating_add(rest),
    ));
    if serde_json::to_writer(&mut *out, &config(token)).is_err() {
        out.clear();
    }
    out
}

/// Writes standard input to the kubeconfig, then the wrappers that refuse an expired token and
/// the greeting a login shell shows. Arguments: the token's expiry (seconds since the epoch), the
/// wrappers' message, the greeting.
const SETUP: &str = r#"set -eu
umask 077
mkdir -p "$HOME/.kube" "$HOME/bin" "$HOME/.cache/kube"
cat > "$HOME/.kube/config.new"
mv -f "$HOME/.kube/config.new" "$HOME/.kube/config"
printf '%s\n' "$1" > "$HOME/.kube/expires-at"
umask 022
for tool in kubectl helm; do
  real=$(PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin command -v "$tool" || true)
  [ -n "$real" ] || continue
  {
    printf '#!/bin/sh\n'
    printf 'if [ "$(date +%%s)" -ge "$(cat "$HOME/.kube/expires-at" 2>/dev/null || echo 0)" ]; then\n'
    printf '  echo %s >&2\n' "'$2'"
    printf '  exit 1\nfi\n'
    printf 'exec %s "$@"\n' "$real"
  } > "$HOME/bin/$tool"
  chmod 755 "$HOME/bin/$tool"
done
printf '%s\n' "$3" > "$HOME/.motd"
printf 'cat "$HOME/.motd"\n' > "$HOME/.profile"
"#;

/// Deletes the kubeconfig.
const FORGET: &str = r#"rm -f "$HOME/.kube/config" "$HOME/.kube/expires-at""#;

/// What the wrappers say once the token has expired.
pub const EXPIRED: &str = "Your Zeabur credential in this terminal has expired, so kubectl and \
helm cannot act as you. Close the terminal and open it again from Zeabur.";

fn greeting(
    handoff: &Handoff,
    person: &str,
    place: &str,
    stops_at: Option<Timestamp>,
    grace_seconds: u64,
) -> String {
    let stops = stops_at.map_or_else(String::new, |t| format!(", and stops at {t} in any case"));
    format!(
        "kubectl and helm here act as {person}, {place}.\n\
         Your credential expires at {expires}; kubectl and helm then stop, and reopening the \
         terminal brings a fresh one.\n\
         This pod is deleted {grace_seconds} seconds after its last terminal closes{stops}.\n",
        expires = handoff.expires_at,
    )
}

fn script(command: &str, args: &[String]) -> Vec<String> {
    let mut all = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        command.to_owned(),
        "sh".to_owned(),
    ];
    all.extend_from_slice(args);
    all
}

/// A terminal in a tools pod.
struct Opened {
    pod: Pod,
    session: zeabur_kube::ExecSession,
    /// The server terminal's name, see [`server_terminal::close`].
    server: Option<String>,
}

/// Opens a terminal in the tools pod: writes the person's current credential into it, then
/// starts a login shell. `zeabur` is Zeabur's own service account.
async fn open(
    terminal: &Terminal,
    zeabur: &OwnAccess,
    settings: &TerminalSettings,
    scope: &Scope,
    name: &str,
    now: Timestamp,
) -> Result<Opened, ApiError> {
    let Some(handoff) = terminal.handoff.as_ref() else {
        return Err(local_mode());
    };
    scope.allowed(terminal.cluster.as_ref()).await?;
    let namespace = settings.namespace.as_str();
    let cluster = client(zeabur, namespace).await?.as_ref();
    let (pod, person) = own_pod(terminal.cluster.as_ref(), cluster, namespace, scope, name).await?;
    if pod.metadata.deletion_timestamp.is_some() {
        return Err(ApiError::from(Problem::new(
            Kind::NotFound,
            format!("There is no pod named {name}."),
        )));
    }
    exec::pick_container(&pod, name, Some(TOOLS_CONTAINER.to_owned()))?;
    let exec_right = || exec::exec_right(namespace, name);
    let input = kubeconfig(handoff, &person, scope.tools().start());
    let args = [
        handoff.expires_at.as_second().to_string(),
        EXPIRED.to_owned(),
        greeting(
            handoff,
            &person,
            &scope.place(),
            stops_at(&pod),
            settings.tools_grace.as_secs(),
        ),
    ];
    let written = cluster
        .run(
            namespace,
            name,
            TOOLS_CONTAINER,
            &script(SETUP, &args),
            &input,
        )
        .await;
    drop(input);
    match written.map_err(|e| read_problem(e, &format!("tools pod {name}"), exec_right()))? {
        ExitStatus::Exited(0) => {}
        status @ (ExitStatus::Exited(_) | ExitStatus::CommandNotFound | ExitStatus::Failed(_)) => {
            return Err(ApiError::from(Problem::new(
                Kind::Internal,
                format!(
                    "Zeabur could not write your credential into tools pod {name}: the command \
                     ended with {status:?}."
                ),
            )));
        }
    }
    let mut server = None;
    let command = if let Scope::Server(node) = scope {
        // `kubectl debug` names the server's pod only once it runs, so the Event names this one.
        let pod = (namespace, name);
        server_terminal::record(&terminal.cluster, &person, node, pod, now).await?;
        let id = zeabur_core::crypto::random_token::<8>()
            .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
        let command = server_terminal::script(node, &settings.debug_image, &id);
        server = Some(id);
        command
    } else {
        vec!["/bin/sh".to_owned(), "-l".to_owned()]
    };
    let session = cluster
        .exec(
            namespace,
            name,
            &ExecRequest {
                container: TOOLS_CONTAINER.to_owned(),
                command,
            },
        )
        .await
        .map_err(|e| read_problem(e, &format!("a terminal in tools pod {name}"), exec_right()))?;
    Ok(Opened {
        pod,
        session,
        server,
    })
}

/// After the last terminal of `pod` closed: deletes the kubeconfig now, and the pod after the
/// grace period unless a terminal opened meanwhile.
fn after_close(
    sessions: Arc<Sessions>,
    cluster: Arc<dyn Cluster>,
    namespace: String,
    pod: Pod,
    closing: u64,
    grace: std::time::Duration,
) {
    let name = pod.metadata.name.unwrap_or_default();
    let key = format!("{namespace}/{name}");
    let gate = sessions.gate(&key);
    tokio::spawn(async move {
        let guard = gate.lock().await;
        if !sessions.still_closed(&key, closing) {
            return;
        }
        let _gone = cluster
            .run(
                &namespace,
                &name,
                TOOLS_CONTAINER,
                &script(FORGET, &[]),
                &[],
            )
            .await;
        drop(guard);
        tokio::time::sleep(grace).await;
        let _guard = gate.lock().await;
        if !sessions.still_closed(&key, closing) {
            return;
        }
        let Ok(current) = read_pod(cluster.as_ref(), &namespace, &name).await else {
            return;
        };
        if cluster
            .write(&delete_request(&namespace, &current))
            .await
            .is_ok()
        {
            sessions.forget(&key);
        }
    });
}

/// A terminal in a tools pod of the person's, over a WebSocket.
///
/// The same protocol as `…/pods/{pod}/exec` (`ClientFrame`, `ServerFrame`, close code `4001`).
/// Before the shell starts, Zeabur writes the person's current credential into the
/// pod (see the module documentation); `ready` names the container `tools`. Failures arrive as an
/// `error` frame: a pod that is not the person's (`404`), one not running yet (`409`), local mode
/// (`400`), or `create` on `pods/exec` in the project refused (`403`). The pod is deleted a minute
/// (by default) after its last terminal closes.
#[utoipa::path(get, path = "/api/v1/projects/{project}/tools/{name}/terminal", tag = "pods",
    operation_id = "openToolsTerminal",
    params(("project" = crate::rules::ProjectName, Path), ("name" = String, Path)),
    responses((status = 101, description = "Switched to the terminal's WebSocket"),
              Problems<401>,
              Problems<403>))]
pub(crate) async fn terminal(
    State(state): State<AppState>,
    terminal: Terminal,
    Path((project, name)): Path<(String, String)>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade_in(state, terminal, Scope::Project(project), name, upgrade)
}

/// The terminal in the person's tools pod `name` for `scope`.
pub(crate) fn upgrade_in(
    state: AppState,
    terminal: Terminal,
    scope: Scope,
    name: String,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade
        .0
        .max_message_size(exec::MAX_MESSAGE)
        .on_upgrade(move |socket| run(socket, state, terminal, scope, name))
}

async fn run(
    mut socket: WebSocket,
    state: AppState,
    terminal: Terminal,
    scope: Scope,
    name: String,
) {
    let settings = &state.settings.terminal;
    let namespace = settings.namespace.clone();
    let key = format!("{namespace}/{name}");
    let guard = state.tools.gate(&key).lock_owned().await;
    let now = (state.clock)();
    let opened = open(&terminal, &state.own, settings, &scope, &name, now).await;
    if opened.is_ok() {
        state.tools.opened(&key);
    } else {
        state.tools.failed(&key, (state.clock)());
    }
    drop(guard);
    match opened {
        Ok(Opened {
            pod,
            session,
            server,
        }) => {
            let ready = ServerFrame::Ready {
                container: TOOLS_CONTAINER.to_owned(),
            };
            if exec::send_frame(&mut socket, &ready).await {
                if let Some(used) = &terminal.used {
                    used(zeabur_telemetry::Feature::TerminalOpened);
                }
                exec::relay(socket, session, terminal.idle, terminal.signed_out.clone()).await;
            }
            if let Some(id) = server {
                server_terminal::close(terminal.cluster.as_ref(), &id).await;
            }
            if let (Some(closing), Some(zeabur)) = (
                state.tools.closed(&key, (state.clock)()),
                state.own.client.clone(),
            ) {
                after_close(
                    Arc::clone(&state.tools),
                    zeabur,
                    namespace,
                    pod,
                    closing,
                    settings.tools_grace,
                );
            }
        }
        Err(problem) => {
            let frame = ServerFrame::Error { problem: problem.0 };
            if exec::send_frame(&mut socket, &frame).await {
                exec::close(&mut socket, 1000, "").await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[tokio::test]
    async fn a_late_close_leaves_the_reopened_terminals_credential_alone() {
        use zeabur_kube::NamespaceObjects;
        use zeabur_kube::memory::{MemoryCluster, State};

        let pod: Pod = serde_json::from_value(json!({
            "metadata": {"namespace": "ns", "name": "p"}
        }))
        .unwrap();
        let cluster = MemoryCluster::new(State {
            objects: [(
                "ns".to_owned(),
                NamespaceObjects {
                    namespace: "ns".to_owned(),
                    pods: vec![pod.clone()],
                    ..NamespaceObjects::default()
                },
            )]
            .into(),
            ..State::default()
        });
        let sessions = Arc::new(Sessions::default());
        sessions.opened("ns/p");
        let closing = sessions.closed("ns/p", Timestamp::UNIX_EPOCH).unwrap();
        sessions.opened("ns/p");
        cluster
            .run("ns", "p", TOOLS_CONTAINER, &script(SETUP, &[]), b"fresh")
            .await
            .unwrap();
        let worker = Arc::new(cluster.clone());
        let running = Arc::downgrade(&worker);
        after_close(
            sessions,
            worker,
            "ns".to_owned(),
            pod,
            closing,
            std::time::Duration::ZERO,
        );
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while running.upgrade().is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let runs = cluster.inspect(|s| s.runs.clone()).unwrap();
        assert_eq!(runs.last().unwrap().input, b"fresh");
    }

    #[test]
    fn a_pod_is_deleted_only_when_no_terminal_opened_since_the_last_closed() {
        let sessions = Sessions::default();
        let now = Timestamp::UNIX_EPOCH;
        sessions.opened("ns/p");
        sessions.opened("ns/p");
        assert_eq!(sessions.closed("ns/p", now), None);
        let first = sessions.closed("ns/p", now).unwrap();
        sessions.opened("ns/p");
        let second = sessions.closed("ns/p", now).unwrap();
        assert!(!sessions.still_closed("ns/p", first));
        assert!(sessions.still_closed("ns/p", second));
        assert_eq!(sessions.terminals("ns/p"), 0);
    }

    #[test]
    fn a_pod_is_idle_past_the_grace_period_only_while_no_terminal_is_open() {
        let sessions = Sessions::default();
        let at = |s: i64| Timestamp::from_second(s).unwrap();
        let grace = std::time::Duration::from_secs(60);
        sessions.opened("ns/p");
        assert!(!sessions.idle_past("ns/p", grace, at(1000)));
        let _last = sessions.closed("ns/p", at(0));
        assert!(!sessions.idle_past("ns/p", grace, at(59)));
        assert!(sessions.idle_past("ns/p", grace, at(60)));
        sessions.opened("ns/p");
        assert!(!sessions.idle_past("ns/p", grace, at(120)));
        sessions.forget("ns/p");
        assert!(!sessions.idle_past("ns/p", grace, at(120)));
    }

    #[test]
    fn a_pod_is_idle_when_its_terminal_never_opened() {
        let sessions = Sessions::default();
        let at = |s: i64| Timestamp::from_second(s).unwrap();
        let grace = std::time::Duration::from_secs(60);
        sessions.failed("ns/p", at(0));
        assert!(sessions.idle_past("ns/p", grace, at(60)));
        sessions.opened("ns/p");
        sessions.failed("ns/p", at(60));
        assert!(!sessions.idle_past("ns/p", grace, at(1000)));
        let closing = sessions.closed("ns/p", at(1000)).unwrap();
        sessions.failed("ns/p", at(1030));
        assert!(sessions.still_closed("ns/p", closing));
        assert!(sessions.idle_past("ns/p", grace, at(1060)));
    }

    #[test]
    fn a_stopped_or_overdue_pod_is_done_with() {
        let now = "2026-10-21T01:00:00Z".parse::<Timestamp>().unwrap();
        let pod = |phase: &str, created: &str| -> Pod {
            serde_json::from_value(json!({"metadata": {"creationTimestamp": created},
                   "spec": {"containers": [], "activeDeadlineSeconds": 1800},
                   "status": {"phase": phase}}))
            .unwrap()
        };
        assert!(!finished(&pod("Running", "2026-10-21T00:40:00Z"), now));
        assert!(finished(&pod("Failed", "2026-10-21T00:59:00Z"), now));
        assert!(finished(&pod("Running", "2026-10-21T00:20:00Z"), now));
    }

    #[test]
    fn the_kubeconfig_names_the_in_cluster_server_the_ca_and_the_project() {
        let handoff = Handoff {
            token: zeabur_kube::UserToken::new("t0ken".into()).unwrap(),
            expires_at: Timestamp::UNIX_EPOCH,
        };
        let config: Value = serde_json::from_slice(&kubeconfig(&handoff, "alice", "shop")).unwrap();
        assert_eq!(
            config["clusters"][0]["cluster"]["server"],
            IN_CLUSTER_SERVER
        );
        assert_eq!(
            config["clusters"][0]["cluster"]["certificate-authority"],
            plans::TOOLS_CA
        );
        assert_eq!(config["contexts"][0]["context"]["namespace"], "shop");
        assert_eq!(config["users"][0]["user"]["token"], "t0ken");
    }
}
