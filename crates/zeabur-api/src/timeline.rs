//! The routes of a service's and a project's timeline. The entries are assembled by
//! `zeabur-timeline`; this reads the cluster and the request.

use axum::extract::State;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::api::apps::v1::{ControllerRevision, ReplicaSet};
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::{WorkloadKind, id};
use zeabur_plan::releases::History;
use zeabur_timeline::{Sources, Timeline, newest, of_workload};

use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::problems::allowed;
use crate::projects::not_found;

pub(crate) async fn history(
    cluster: &dyn Cluster,
    project: &str,
    unreadable: &mut Vec<Status>,
) -> Result<History, ApiError> {
    let (replica_sets, revisions) = futures_util::join!(
        cluster.list::<ReplicaSet>(Some(project)),
        cluster.list::<ControllerRevision>(Some(project)),
    );
    Ok(History::new(
        allowed(
            replica_sets,
            list_of::<ReplicaSet>(Some(project)),
            unreadable,
        )?,
        allowed(
            revisions,
            list_of::<ControllerRevision>(Some(project)),
            unreadable,
        )?,
    ))
}

/// What changed in a project and what went wrong, newest first: releases, each field manager's
/// last write, warnings folded by reason and containers that stopped, for every workload.
#[utoipa::path(get, path = "/api/v1/projects/{project}/timeline", tag = "projects",
    operation_id = "getProjectTimeline",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = Timeline), Problems<403>))]
pub(crate) async fn project(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<Timeline>, ApiError> {
    let read = state
        .project_reads
        .get(&cluster, &project, state.clock)
        .await?;
    let cluster = cluster.as_ref();
    let mut unreadable = read.document.errors.clone();
    let history = history(cluster, &project, &mut unreadable).await?;
    let sources = Sources {
        snapshot: &read.snapshot,
        events: &read.events,
        history: &history,
    };
    let mut items = Vec::new();
    for workload in zeabur_graph::workloads(&read.snapshot) {
        items.extend(of_workload(&sources, workload, &mut unreadable)?);
    }
    let (items, truncated) = newest(items);
    Ok(Json(Timeline {
        id: format!("{}/timeline", id::project(&project)),
        items,
        truncated,
        errors: unreadable,
    }))
}

/// What changed in one service and what went wrong, newest first, each release that runs now with
/// the plan that returns to the one before it.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/timeline", tag = "services",
    operation_id = "getServiceTimeline",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset, daemonset, job or cronjob; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = Timeline), Problems<404>))]
pub(crate) async fn service(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<Timeline>, ApiError> {
    let Some(workload_kind) = WorkloadKind::parse(&kind) else {
        return Err(not_found(&project, &kind, &name));
    };
    let read = state
        .project_reads
        .get(&cluster, &project, state.clock)
        .await?;
    let cluster = cluster.as_ref();
    let workload = zeabur_graph::workloads(&read.snapshot)
        .into_iter()
        .find(|w| w.kind() == workload_kind && w.name() == name)
        .ok_or_else(|| not_found(&project, workload_kind.as_str(), &name))?;
    let mut unreadable = read.document.errors.clone();
    let history = history(cluster, &project, &mut unreadable).await?;
    let sources = Sources {
        snapshot: &read.snapshot,
        events: &read.events,
        history: &history,
    };
    let (items, truncated) = newest(of_workload(&sources, workload, &mut unreadable)?);
    Ok(Json(Timeline {
        id: format!("{}/timeline", id::service(&project, workload_kind, &name)),
        items,
        truncated,
        errors: unreadable,
    }))
}
