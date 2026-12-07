//! Node shells: a root shell on a node, for cluster administrators, as `kubectl debug node/<node>
//! -it --profile=sysadmin` and `nsenter` give one (see [`zeabur_plan::node_shell`]).
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/node-shells` | the node shell pods, oldest first |
//! | `POST /api/v1/cluster/node-shells/plan` | what opening a shell on a node, or removing a shell pod, writes; writes nothing |
//! | `POST /api/v1/cluster/node-shells/apply` | sends those writes, taken back unchanged |
//! | `GET /api/v1/cluster/node-shells/{pod}/terminal` | the shell, over a WebSocket, as `pods/exec` (see `pods::exec`) |
//!
//! Everything is read and written as the person; Zeabur grants nothing. Every route asks
//! kube-apiserver first whether the person may do everything everywhere (a
//! `SelfSubjectAccessReview` of `*` on `*`): anyone else is refused. Opening writes the namespace
//! (created, or labelled to let privileged pods in, when it has to be), the pod, and an Event about
//! the node that names who opened it.
//!
//! The terminal opens only for the person who opened the shell (the pod's person label), after a
//! review of `create` on `pods/exec`. When it closes, Zeabur deletes the pod at once (grace period
//! `0`); the pod also ends on its own once its last session is gone. Removing a pod is a plan of
//! its own, for shells left over.

use axum::extract::State;
use axum::extract::ws::WebSocket;
use axum::response::Response;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "write bodies and JSON Patch operations are raw JSON"
)]
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Pod};
use zeabur_kube::k8s_openapi::api::events::v1::Event;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt as _, DynamicObject, ExecRequest, ExecSession, Preconditions,
    ResourceRef, WriteBody, WriteRequest,
};
use zeabur_plan::Write;
use zeabur_plan::node_shell::{self as shell, NAMESPACE, NodeShell, ShellState};

use crate::error::{ApiError, Problems, get_read, list_read, read_problem, review_refusal};
use crate::extract::{Json, Path, WebSocketUpgrade};
use crate::handlers::{AppState, Person};
use crate::pods::exec::{self, ServerFrame, Terminal};
use crate::writes::{ClusterWrite, WriteTarget};

/// How a node shell pod is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ShellPhase {
    /// Not running yet: the image is pulled, or the container is created.
    Starting,
    /// Running: a terminal can open in it.
    Running,
    /// Stopped: its session ended, its time ran out, or it is being deleted.
    Ended,
}

/// A node shell pod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeShellView {
    /// The pod.
    pub name: String,
    /// The node it runs on.
    pub node: String,
    /// Who opened it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// Whether the person asking opened it, so may enter it.
    pub mine: bool,
    /// When it was created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// When its deadline stops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stops_at: Option<Timestamp>,
    /// How it is doing.
    pub phase: ShellPhase,
    /// The kubelet's reason: `ErrImagePull` while starting, `DeadlineExceeded` or `Completed`
    /// when ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The kubelet's message while starting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// The node shell pods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct NodeShells {
    /// The namespace the shells run in, never a project's.
    pub namespace: String,
    /// Oldest first.
    pub shells: Vec<NodeShellView>,
}

/// What to plan.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum NodeShellPlanRequest {
    /// Open a shell on `node`.
    Open {
        /// The node.
        node: String,
    },
    /// Remove the shell pod `pod`.
    Remove {
        /// The pod.
        pod: String,
    },
}

/// A plan that opens a shell on a node or removes a shell pod.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeShellPlan {
    /// `open` or `remove`.
    pub op: String,
    /// The node.
    pub node: String,
    /// The pod.
    pub pod: String,
    /// Its namespace.
    pub namespace: String,
    /// Who opens it (opened it, for a removal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The image it runs.
    pub image: String,
    /// How long it runs at most, in seconds.
    pub deadline_seconds: i64,
    /// How long it waits for its first session, in seconds.
    pub first_session_seconds: u32,
    /// The writes, in order; `apply` takes them back unchanged.
    pub writes: Vec<ClusterWrite>,
}

/// The writes of a plan to apply.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NodeShellApply {
    /// The writes `plan` returned.
    pub writes: Vec<ClusterWrite>,
}

/// What an apply did.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct NodeShellApplied {
    /// The pod.
    pub pod: String,
    /// Its namespace.
    pub namespace: String,
    /// Its node.
    pub node: String,
}

fn pods() -> ResourceRef {
    ResourceRef::new("", "v1", "pods", "Pod")
}

/// Refused unless kube-apiserver says the person may do everything everywhere; `why` ends the
/// refusal's sentence.
pub(crate) async fn require_admin(
    cluster: &dyn Cluster,
    what: &str,
    why: &str,
) -> Result<(), ApiError> {
    if crate::account::cluster_admin(cluster).await {
        return Ok(());
    }
    let mut refusal = review_refusal(what, Denied::new("*", "*", "*", None, None));
    format!("Only cluster administrators can use {what}: {why}").clone_into(&mut refusal.0.detail);
    Err(refusal)
}

/// Why a node shell is for cluster administrators only.
const ROOT: &str = "it is root on the node, outside Zeabur and Kubernetes.";

fn view(found: shell::ShellPod, person_key: &str, pods: &[Pod]) -> NodeShellView {
    let mine = pods
        .iter()
        .find(|p| p.metadata.name.as_deref() == Some(found.name.as_str()))
        .and_then(|p| p.metadata.labels.as_ref()?.get(shell::PERSON_LABEL))
        .is_some_and(|key| key == person_key);
    let (phase, reason, message) = match found.state {
        ShellState::Starting { reason, message } => (ShellPhase::Starting, reason, message),
        ShellState::Running => (ShellPhase::Running, None, None),
        ShellState::Ended { reason } => (ShellPhase::Ended, reason, None),
    };
    NodeShellView {
        name: found.name,
        node: found.node,
        person: found.person,
        mine,
        created_at: found.created_at,
        stops_at: found.stops_at,
        phase,
        reason,
        message,
    }
}

async fn shell_pods(cluster: &dyn Cluster) -> Result<Vec<Pod>, ApiError> {
    let listed = cluster
        .list_kind(&pods(), Some(NAMESPACE))
        .await
        .map_err(|e| read_problem(e, "the node shells", list_read("", "pods", Some(NAMESPACE))))?;
    Ok(listed
        .into_iter()
        .filter_map(|p| p.try_parse().ok())
        .collect())
}

/// The node shell pods, oldest first; cluster administrators only.
#[utoipa::path(get, path = "/api/v1/cluster/node-shells", tag = "cluster",
    operation_id = "getNodeShells",
    responses((status = 200, body = NodeShells),
              Problems<403>))]
pub(crate) async fn list(Person(cluster): Person) -> Result<Json<NodeShells>, ApiError> {
    require_admin(cluster.as_ref(), "node shells", ROOT).await?;
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let key = shell::person_key(&identity.username);
    let pods = shell_pods(cluster.as_ref()).await?;
    let shells = shell::shells(&pods)
        .into_iter()
        .map(|found| view(found, &key, &pods))
        .collect();
    Ok(Json(NodeShells {
        namespace: NAMESPACE.to_owned(),
        shells,
    }))
}

/// What opening a shell writes, worked out against the cluster as it is.
struct Opening {
    node_uid: Option<String>,
    namespace: Option<Namespace>,
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the Node as an object"
)]
async fn read_node(cluster: &dyn Cluster, node: &str) -> Result<DynamicObject, ApiError> {
    let nodes = ResourceRef::new("", "v1", "nodes", "Node");
    cluster
        .find_object(&nodes, None, node)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("node {node}"),
                get_read("", "nodes", None, node),
            )
        })?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no node named {node}."),
            ))
        })
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the Node as an object"
)]
async fn opening(cluster: &dyn Cluster, node: &str) -> Result<Opening, ApiError> {
    let found = read_node(cluster, node).await?;
    let namespaces = ResourceRef::new("", "v1", "namespaces", "Namespace");
    let namespace = cluster
        .find_object(&namespaces, None, NAMESPACE)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("namespace {NAMESPACE}"),
                get_read("", "namespaces", None, NAMESPACE),
            )
        })?
        .map(DynamicObject::try_parse::<Namespace>)
        .transpose()
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
    Ok(Opening {
        node_uid: found.metadata.uid,
        namespace,
    })
}

fn namespace_target() -> WriteTarget {
    WriteTarget::of(&ResourceRef::of::<Namespace>(), "", NAMESPACE)
}

fn pod_target(name: &str) -> WriteTarget {
    WriteTarget::of(&ResourceRef::of::<Pod>(), NAMESPACE, name)
}

fn event_target(name: &str) -> WriteTarget {
    WriteTarget::of(&ResourceRef::of::<Event>(), shell::EVENT_NAMESPACE, name)
}

/// The namespace write, if one is needed: created, or labelled to let privileged pods in.
fn namespace_write(namespace: Option<&Namespace>) -> Option<ClusterWrite> {
    let Some(current) = namespace else {
        let body = shell::namespace_body();
        return Some(ClusterWrite::create(
            namespace_target(),
            body.clone(),
            &body,
        ));
    };
    let (operations, after) = shell::namespace_patch(current)?;
    let before = serde_json::to_value(current).ok();
    Some(ClusterWrite::new(
        namespace_target(),
        Write::Patch { operations },
        before.as_ref(),
        Some(&after),
    ))
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers the Pod as an object"
)]
async fn read_shell(cluster: &dyn Cluster, pod: &str) -> Result<Pod, ApiError> {
    let found = cluster
        .find_object(&pods(), Some(NAMESPACE), pod)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("pod {pod}"),
                get_read("", "pods", Some(NAMESPACE), pod),
            )
        })?
        .map(DynamicObject::try_parse::<Pod>)
        .transpose()
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?
        .filter(shell::is_node_shell);
    found.ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("There is no node shell named {pod}."),
        ))
    })
}

fn node_of(pod: &Pod) -> String {
    pod.spec
        .as_ref()
        .and_then(|s| s.node_name.clone())
        .unwrap_or_default()
}

async fn plan_open(
    cluster: &dyn Cluster,
    person: &str,
    image: &str,
    made_at: &str,
    node: String,
) -> Result<NodeShellPlan, ApiError> {
    let opening = opening(cluster, &node).await?;
    let request = NodeShell {
        node: &node,
        node_uid: opening.node_uid.as_deref(),
        person,
        image,
        made_at,
    };
    let pod = shell::pod_name(&request);
    let mut writes: Vec<ClusterWrite> = namespace_write(opening.namespace.as_ref())
        .into_iter()
        .collect();
    for (target, body) in [
        (pod_target(&pod), shell::pod_body(&request)),
        (event_target(&pod), shell::event_body(&request, made_at)),
    ] {
        writes.push(ClusterWrite::create(target, body.clone(), &body));
    }
    Ok(NodeShellPlan {
        op: "open".to_owned(),
        node,
        pod,
        namespace: NAMESPACE.to_owned(),
        person: Some(person.to_owned()),
        image: image.to_owned(),
        deadline_seconds: shell::DEADLINE_SECONDS,
        first_session_seconds: shell::FIRST_SESSION_SECONDS,
        writes,
    })
}

async fn plan_remove(cluster: &dyn Cluster, pod: String) -> Result<NodeShellPlan, ApiError> {
    let found = read_shell(cluster, &pod).await?;
    let before = serde_json::to_value(&found).ok();
    let delete = Write::Delete {
        uid: found.metadata.uid.clone(),
        resource_version: None,
        foreground: false,
    };
    Ok(NodeShellPlan {
        op: "remove".to_owned(),
        node: node_of(&found),
        writes: vec![ClusterWrite::new(
            pod_target(&pod),
            delete,
            before.as_ref(),
            None,
        )],
        pod,
        namespace: NAMESPACE.to_owned(),
        person: found
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get(shell::PERSON_ANNOTATION))
            .cloned(),
        image: found
            .spec
            .iter()
            .flat_map(|s| &s.containers)
            .next()
            .and_then(|c| c.image.clone())
            .unwrap_or_default(),
        deadline_seconds: shell::DEADLINE_SECONDS,
        first_session_seconds: shell::FIRST_SESSION_SECONDS,
    })
}

/// Works out what opening a shell on a node, or removing a shell pod, writes; writes nothing.
/// Refused (`403`, `denied` naming `*` on `*`) unless the person may do everything everywhere.
#[utoipa::path(post, path = "/api/v1/cluster/node-shells/plan", tag = "cluster",
    operation_id = "planNodeShell", request_body = NodeShellPlanRequest,
    responses((status = 200, body = NodeShellPlan),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<NodeShellPlanRequest>,
) -> Result<Json<NodeShellPlan>, ApiError> {
    require_admin(cluster.as_ref(), "a shell on a node", ROOT).await?;
    let plan = match request {
        NodeShellPlanRequest::Open { node } => {
            let identity = cluster
                .whoami()
                .await
                .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
            let made_at = (state.clock)().to_string();
            let image = &state.settings.terminal.debug_image;
            plan_open(cluster.as_ref(), &identity.username, image, &made_at, node).await?
        }
        NodeShellPlanRequest::Remove { pod } => plan_remove(cluster.as_ref(), pod).await?,
    };
    Ok(Json(plan))
}

/// Why `write` is not one a node shell plan makes for `person`: its namespace, created or
/// labelled; a pod the person opens, created, or a node shell pod, deleted; the Event about it.
fn out_of_scope(write: &ClusterWrite, person: &str) -> Option<&'static str> {
    let target = &write.target;
    if write.fill.is_some() {
        return Some("a node shell plan fills in no value");
    }
    if target.is("", "namespaces") {
        let ours = target.name == NAMESPACE
            && matches!(write.write, Write::Create { .. } | Write::Patch { .. });
        return (!ours).then_some("a node shell plan creates or labels only its own namespace");
    }
    if target.is("", "pods") && target.namespace == NAMESPACE {
        return match &write.write {
            Write::Create { body } => {
                let opened = serde_json::from_value::<Pod>(body.clone())
                    .is_ok_and(|pod| shell::is_opened_by(&pod, person));
                (!opened).then_some("the pod is not a node shell of the person who applies")
            }
            Write::Delete { .. } => None,
            Write::Patch { .. }
            | Write::MergePatch { .. }
            | Write::Apply { .. }
            | Write::EphemeralContainers { .. } => {
                Some("a node shell plan only creates or deletes a pod")
            }
        };
    }
    if target.is("events.k8s.io", "events") && target.namespace == shell::EVENT_NAMESPACE {
        return (!matches!(write.write, Write::Create { .. }))
            .then_some("a node shell plan only creates an Event");
    }
    Some("a node shell plan writes only its namespace, its pod and an Event")
}

/// Carries out the writes of a plan, sent back unchanged: checks each is one a node shell plan
/// makes, dry-runs every write, then writes. The namespace goes first, on its own: until it lets
/// privileged pods in, kube-apiserver refuses the pod even in a dry run.
#[utoipa::path(post, path = "/api/v1/cluster/node-shells/apply", tag = "cluster",
    operation_id = "applyNodeShell", request_body = NodeShellApply,
    responses((status = 200, body = NodeShellApplied),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<422>))]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "write bodies and JSON Patch operations are raw JSON"
)]
pub(crate) async fn apply(
    Person(cluster): Person,
    Json(request): Json<NodeShellApply>,
) -> Result<Json<NodeShellApplied>, ApiError> {
    let cluster = cluster.as_ref();
    require_admin(cluster, "a shell on a node", ROOT).await?;
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let writes = request.writes;
    crate::writes::in_scope(&writes, |w| out_of_scope(w, &identity.username))?;
    let mut pods = writes.iter().filter(|w| w.target.is("", "pods"));
    let (Some(pod), None) = (pods.next(), pods.next()) else {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "A node shell plan writes exactly one pod.",
        )));
    };
    let node = if let Write::Create { body } = &pod.write {
        body.pointer("/spec/nodeName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    } else {
        node_of(&read_shell(cluster, &pod.target.name).await?)
    };
    let applied = NodeShellApplied {
        pod: pod.target.name.clone(),
        namespace: NAMESPACE.to_owned(),
        node,
    };
    let (namespace, rest): (Vec<&ClusterWrite>, Vec<&ClusterWrite>) =
        writes.iter().partition(|w| w.target.is("", "namespaces"));
    for step in [&namespace, &rest] {
        let requests: Vec<WriteRequest> = step
            .iter()
            .map(|w| crate::writes::request(&w.target.object(), &w.write))
            .collect();
        if let Err(refused) = crate::writes::send(cluster, &requests).await {
            return Err(crate::writes::problem(cluster, &requests, refused).await);
        }
    }
    Ok(Json(applied))
}

const fn delete_now(uid: Option<String>) -> WriteBody {
    WriteBody::Delete(Preconditions {
        uid,
        resource_version: None,
        grace_period_seconds: Some(0),
        foreground: false,
    })
}

/// The shell in a node shell pod the person opened, over a WebSocket.
///
/// The same protocol as `…/pods/{pod}/exec` (`ClientFrame`, `ServerFrame`, close code `4001`);
/// `ready` names the container `shell`. Failures arrive as an `error` frame: someone who may not do
/// everything everywhere, or may not `create` `pods/exec` in the namespace (`403`), a pod that is
/// not a node shell the person opened (`404`), one not running or already open in another terminal
/// (`409`): one terminal per shell. When the terminal closes, Zeabur deletes the pod at once.
#[utoipa::path(get, path = "/api/v1/cluster/node-shells/{pod}/terminal", tag = "cluster",
    operation_id = "openNodeShellTerminal",
    params(("pod" = String, Path)),
    responses((status = 101, description = "Switched to the terminal's WebSocket"),
              Problems<401>,
              Problems<403>))]
pub(crate) async fn terminal(
    terminal: Terminal,
    Path(pod): Path<String>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade
        .0
        .max_message_size(exec::MAX_MESSAGE)
        .on_upgrade(move |socket| run(socket, terminal, pod))
}

async fn run(mut socket: WebSocket, terminal: Terminal, pod: String) {
    let cluster = std::sync::Arc::clone(&terminal.cluster);
    match enter(cluster.as_ref(), &pod).await {
        Ok((uid, session)) => {
            let ready = ServerFrame::Ready {
                container: shell::CONTAINER.to_owned(),
            };
            if exec::send_frame(&mut socket, &ready).await {
                if let Some(used) = &terminal.used {
                    used(zeabur_telemetry::Feature::TerminalOpened);
                }
                exec::relay(socket, session, terminal.idle, terminal.signed_out.clone()).await;
            }
            let ended = WriteRequest {
                target: pod_target(&pod).object(),
                body: delete_now(uid),
                dry_run: false,
            };
            // The pod also ends on its own once no session is left.
            let _deleted = cluster.write(&ended).await;
        }
        Err(problem) => {
            let frame = ServerFrame::Error { problem: problem.0 };
            if exec::send_frame(&mut socket, &frame).await {
                exec::close(&mut socket, 1000, "").await;
            }
        }
    }
}

/// Marks the pod as entered, or refuses: it is open in another terminal, and closing either would
/// end both.
async fn claim(cluster: &dyn Cluster, found: &Pod, pod: &str) -> Result<(), ApiError> {
    let in_use = || {
        ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "Node shell {pod} is already open in another tab; use that one, or close it and open a new node shell."
            ),
        ))
    };
    let operations = shell::claim(found, &Timestamp::now().to_string()).ok_or_else(in_use)?;
    let write = WriteRequest {
        target: pod_target(pod).object(),
        body: WriteBody::JsonPatch(Value::Array(operations)),
        dry_run: false,
    };
    match cluster.write(&write).await {
        Ok(_) => Ok(()),
        Err(ClusterError::Status(status)) if matches!(status.code, 409 | 422) => Err(in_use()),
        Err(error) => Err(read_problem(
            error,
            &format!("node shell {pod}"),
            Denied::new("patch", "", "pods", Some(NAMESPACE), Some(pod)),
        )),
    }
}

/// Checks that the person may enter `pod` and starts the shell; the pod's uid and the session.
async fn enter(
    cluster: &dyn Cluster,
    pod: &str,
) -> Result<(Option<String>, ExecSession), ApiError> {
    require_admin(cluster, "a shell on a node", ROOT).await?;
    let right = exec::exec_right(NAMESPACE, pod);
    if matches!(cluster.review_access(&right).await, Ok(false)) {
        return Err(review_refusal(&format!("node shell {pod}"), right));
    }
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let found = read_shell(cluster, pod).await?;
    if !shell::is_opened_by(&found, &identity.username) {
        return Err(ApiError::from(Problem::new(
            Kind::NotFound,
            format!("You did not open node shell {pod}; only whoever opened it can enter it."),
        )));
    }
    let container = exec::pick_container(&found, pod, Some(shell::CONTAINER.to_owned()))?;
    claim(cluster, &found, pod).await?;
    let request = ExecRequest {
        container,
        command: shell::command(pod),
    };
    let session = cluster
        .exec(NAMESPACE, pod, &request)
        .await
        .map_err(|e| read_problem(e, &format!("node shell {pod}"), right))?;
    Ok((found.metadata.uid, session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_request_names_its_operation() {
        let open: NodeShellPlanRequest =
            serde_json::from_value(serde_json::json!({"op": "open", "node": "vps-1"})).unwrap();
        assert_eq!(
            open,
            NodeShellPlanRequest::Open {
                node: "vps-1".to_owned()
            }
        );
        let remove: NodeShellPlanRequest =
            serde_json::from_value(serde_json::json!({"op": "remove", "pod": "p"})).unwrap();
        assert_eq!(
            remove,
            NodeShellPlanRequest::Remove {
                pod: "p".to_owned()
            }
        );
    }

    #[test]
    fn a_missing_namespace_is_created_and_one_without_the_label_is_patched() {
        let created = namespace_write(None).unwrap();
        let Write::Create { body } = &created.write else {
            panic!("{created:?}")
        };
        assert_eq!(
            body["metadata"]["labels"]["pod-security.kubernetes.io/enforce"],
            "privileged"
        );
        let bare: Namespace = serde_json::from_value(
            serde_json::json!({"metadata": {"name": NAMESPACE, "resourceVersion": "3"}}),
        )
        .unwrap();
        let patched = namespace_write(Some(&bare)).unwrap();
        assert!(matches!(patched.write, Write::Patch { .. }), "{patched:?}");
        let labelled: Namespace = serde_json::from_value(shell::namespace_body()).unwrap();
        assert!(namespace_write(Some(&labelled)).is_none());
    }

    #[test]
    fn a_node_shell_apply_takes_only_the_writes_a_node_shell_plan_makes() {
        let shell = NodeShell {
            node: "vps-1",
            node_uid: Some("n1"),
            person: "ada",
            image: "busybox",
            made_at: "2026-12-08T00:00:00Z",
        };
        let pod = shell::pod_name(&shell);
        let body = shell::pod_body(&shell);
        let own = ClusterWrite::create(pod_target(&pod), body.clone(), &body);
        assert_eq!(out_of_scope(&own, "ada"), None);
        assert!(out_of_scope(&own, "bob").is_some());
        let event = shell::event_body(&shell, shell.made_at);
        let event = ClusterWrite::create(event_target(&pod), event.clone(), &event);
        assert_eq!(out_of_scope(&event, "ada"), None);
        let elsewhere = WriteTarget::of(&ResourceRef::of::<Pod>(), "shop", &pod);
        assert!(
            out_of_scope(&ClusterWrite::create(elsewhere, body.clone(), &body), "ada").is_some()
        );
        let other = WriteTarget::of(&ResourceRef::of::<Namespace>(), "", "shop");
        let delete = ClusterWrite::delete(other, None, None);
        assert!(out_of_scope(&delete, "ada").is_some());
        assert_eq!(
            out_of_scope(&ClusterWrite::delete(pod_target(&pod), None, None), "ada"),
            None
        );
    }
}
