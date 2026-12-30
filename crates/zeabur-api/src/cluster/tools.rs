//! A kubectl terminal for the whole cluster, for cluster administrators.
//!
//! It runs in a tools pod (see `zeabur_plan::terminal`) that is no project's; the Components page
//! offers it to run what Zeabur does not install itself.
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/tools` | the person's cluster tools pods and how they are doing; deletes those that are done with |
//! | `POST /api/v1/cluster/tools/plan` | what starting one writes (the pod); writes nothing |
//! | `POST /api/v1/cluster/tools/apply` | starts it, or uses the one that still runs |
//! | `GET /api/v1/cluster/tools/{name}/terminal` | a terminal in it, over a WebSocket; with `node`, a root shell on that server (see `cluster/server_terminal.rs`) |
//! | `DELETE /api/v1/cluster/tools/{name}` | deletes it |
//!
//! Every route is refused unless kube-apiserver says the person may do everything everywhere. The
//! pod goes in the terminal namespace with the projects' tools pods, and Zeabur's own service
//! account creates it (see the `tools` module). `kubectl` starts in namespace `default`. Everything
//! else (the credential, the pod's lifetime) is the project tools pod's.

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde::Serialize;
use utoipa::{IntoParams, ToSchema};
use zeabur_kube::Cluster;
use zeabur_plan::terminal::ToolsScope;
use zeabur_plan::{Plan, Warning, Write};

use super::require_admin;
use crate::access::Handoff;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path, WebSocketUpgrade};
use crate::handlers::{AppState, Credential, Person};
use crate::pods::exec::Terminal;
use crate::projects::writes::terminal::{Planner, list_pods, local_mode, tools_plan};
use crate::tools::{CLUSTER_ADMIN, Scope, ToolsStatus};
use crate::writes::{ClusterWrite, WriteTarget};

const WHAT: &str = "a kubectl terminal for the cluster";

/// A plan that starts the person's cluster tools pod, or uses the one that still runs.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterToolsPlan {
    /// The namespace of the pod.
    pub namespace: String,
    /// The pod it uses, or the start of the name of the pod it starts; kube-apiserver adds the
    /// rest.
    pub pod: String,
    /// The writes, in order; none when it uses a running pod. Shown only: Zeabur's own service
    /// account creates the pod, so `apply` makes it again from the request.
    pub writes: Vec<ClusterWrite>,
    /// Who `kubectl` acts as and until when, or that a running pod is used.
    pub warnings: Vec<Warning>,
}

/// What an apply did.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ClusterToolsApplied {
    /// The pod a terminal opens in.
    pub pod: String,
    /// Its namespace.
    pub namespace: String,
}

/// What a cluster tools terminal opens.
#[derive(IntoParams)]
#[into_params(parameter_in = Query)]
#[expect(dead_code, reason = "describes the query for the API's document")]
pub(crate) struct TerminalQuery {
    /// The server whose own shell opens, in place of the pod's.
    node: Option<String>,
}

/// What a plan writes, worked out against the cluster as it is.
struct Computed {
    namespace: String,
    plan: Plan,
    pod: String,
}

impl Computed {
    /// The pod's creation; none when a running pod is used.
    fn writes(&self) -> Vec<ClusterWrite> {
        let Some(Write::Create { body, .. }) = self.plan.objects.first().map(|o| &o.write) else {
            return Vec::new();
        };
        let target = WriteTarget {
            api_version: "v1".to_owned(),
            kind: "Pod".to_owned(),
            plural: "pods".to_owned(),
            namespace: self.namespace.clone(),
            name: self.pod.clone(),
        };
        vec![ClusterWrite::create(target, body.clone())]
    }
}

/// `zeabur` is Zeabur's own service account, which reads the pods.
async fn compute(
    state: &AppState,
    zeabur: &dyn Cluster,
    handoff: &Handoff,
    person: &str,
) -> Result<Computed, ApiError> {
    let settings = &state.settings.terminal;
    let namespace = settings.namespace.clone();
    let pods = list_pods(zeabur, &namespace).await?;
    let planner = Planner {
        settings,
        person,
        handoff: Some(handoff),
        zeabur: &state.own,
    };
    let plan = tools_plan(&planner, handoff, &namespace, ToolsScope::Cluster, &pods);
    let pod = plan
        .objects
        .first()
        .map(|o| o.target.name.clone())
        .or_else(|| {
            plan.warnings.iter().find_map(|w| {
                if let Warning::ToolsPodReused { pod, .. } = w {
                    Some(pod.clone())
                } else {
                    None
                }
            })
        })
        .unwrap_or_default();
    Ok(Computed {
        namespace,
        plan,
        pod,
    })
}

/// The person's cluster administrator check, their handoff credential, Zeabur's service account
/// and the plan worked out with them.
async fn computed(
    state: &AppState,
    cluster: &dyn Cluster,
    handoff: Option<Handoff>,
) -> Result<(std::sync::Arc<dyn Cluster>, Computed), ApiError> {
    require_admin(cluster, WHAT, CLUSTER_ADMIN).await?;
    let handoff = handoff.ok_or_else(local_mode)?;
    let zeabur = crate::tools::client(&state.own, &state.settings.terminal.namespace).await?;
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let computed = compute(state, zeabur.as_ref(), &handoff, &identity.username).await?;
    Ok((std::sync::Arc::clone(zeabur), computed))
}

/// The person's cluster tools pods, deleting those that are done with; cluster administrators
/// only.
#[utoipa::path(get, path = "/api/v1/cluster/tools", tag = "cluster",
    operation_id = "getClusterTools",
    responses((status = 200, body = ToolsStatus),
              Problems<403>))]
pub(crate) async fn status(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
) -> Result<Json<ToolsStatus>, ApiError> {
    crate::tools::status_in(&state, cluster.as_ref(), handoff.is_some(), &Scope::Cluster)
        .await
        .map(Json)
}

/// Works out what starting the person's cluster tools pod writes; writes nothing. Refused (`403`,
/// `denied` naming `*` on `*`) unless the person may do everything everywhere; `400` on the
/// person's own computer, where Zeabur holds no token to hand over.
#[utoipa::path(post, path = "/api/v1/cluster/tools/plan", tag = "cluster",
    operation_id = "planClusterTools",
    responses((status = 200, body = ClusterToolsPlan),
              Problems<400>,
              Problems<403>,
              Problems<503>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
) -> Result<Json<ClusterToolsPlan>, ApiError> {
    let (zeabur, computed) = computed(&state, cluster.as_ref(), handoff).await?;
    let mut writes = computed.writes();
    crate::writes::review(zeabur.as_ref(), &mut writes).await?;
    Ok(Json(ClusterToolsPlan {
        writes,
        namespace: computed.namespace,
        pod: computed.pod,
        warnings: computed.plan.warnings,
    }))
}

/// Starts the person's cluster tools pod, or uses the one that still runs: the plan is worked
/// out again from the request, after the same check, and Zeabur's own service account creates the
/// pod.
#[utoipa::path(post, path = "/api/v1/cluster/tools/apply", tag = "cluster",
    operation_id = "applyClusterTools",
    responses((status = 200, body = ClusterToolsApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>,
              Problems<503>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
) -> Result<Json<ClusterToolsApplied>, ApiError> {
    let (zeabur, computed) = computed(&state, cluster.as_ref(), handoff).await?;
    let applied = crate::writes::carry_out(&zeabur, &computed.writes()).await?;
    let pod = applied
        .into_iter()
        .next()
        .map_or(computed.pod, |made| made.name);
    Ok(Json(ClusterToolsApplied {
        pod,
        namespace: computed.namespace,
    }))
}

/// Deletes a cluster tools pod of the person's, as long as it is the one they read.
#[utoipa::path(delete, path = "/api/v1/cluster/tools/{name}", tag = "cluster",
    operation_id = "deleteClusterTools",
    params(("name" = String, Path)),
    responses((status = 204, description = "Deleted"),
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<503>))]
pub(crate) async fn delete(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    crate::tools::delete_in(&state, cluster.as_ref(), &Scope::Cluster, &name).await
}

/// A terminal in a cluster tools pod of the person's, over a WebSocket: the project tools
/// terminal's protocol and credential (see the `tools` module), with `kubectl` starting in
/// namespace `default`. Failures arrive as an `error` frame, as there, and `403` for
/// anyone who may not do everything everywhere. With `node`, it opens the server's own shell
/// instead, made by `kubectl debug` in this pod.
#[utoipa::path(get, path = "/api/v1/cluster/tools/{name}/terminal", tag = "cluster",
    operation_id = "openClusterToolsTerminal",
    params(("name" = String, Path), TerminalQuery),
    responses((status = 101, description = "Switched to the terminal's WebSocket"),
              Problems<401>,
              Problems<403>))]
pub(crate) async fn terminal(
    upgrade: WebSocketUpgrade,
    State(state): State<AppState>,
    terminal: Terminal,
    Path(name): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    let node = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(key, _)| key == "node")
        .map(|(_, node)| crate::own_terminal::named(&node))
        .transpose();
    let scope = match node {
        Ok(node) => node.map_or(Scope::Cluster, Scope::Server),
        Err(error) => return error.into_response(),
    };
    crate::tools::upgrade_in(state, terminal, scope, name, upgrade)
}
