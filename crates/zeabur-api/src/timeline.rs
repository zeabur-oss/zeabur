//! The routes of a service's and a project's timeline. The entries are assembled by
//! `zeabur-timeline`; this reads the cluster and the request.

use axum::extract::{RawQuery, State};
use serde::de::DeserializeOwned;
use zeabur_core::problem::Status;
use zeabur_graph::Workload;
use zeabur_kube::k8s_openapi::Resource;
use zeabur_kube::k8s_openapi::api::apps::v1::{ControllerRevision, ReplicaSet};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef};
use zeabur_model::{WorkloadKind, WorkloadRef, id};
use zeabur_plan::releases::History;
use zeabur_timeline::{Sources, Timeline, TimelineEntry, newest, of_workload};

use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::problems::allowed;
use crate::projects::not_found;

/// The releases `workload` keeps: a Deployment's `ReplicaSets`, or a StatefulSet's or DaemonSet's
/// `ControllerRevisions`, chosen by its selector as `kubectl rollout history` does. On an error,
/// also the kind that did not read.
pub(crate) async fn read_history(
    cluster: &dyn Cluster,
    project: &str,
    workload: Workload<'_>,
) -> Result<History, Box<(ClusterError, ResourceRef)>> {
    async fn kept<K: Resource + DeserializeOwned>(
        cluster: &dyn Cluster,
        project: &str,
        selector: &LabelSelector,
    ) -> Result<Vec<K>, Box<(ClusterError, ResourceRef)>> {
        cluster
            .list_selected(Some(project), selector)
            .await
            .map_err(|error| Box::new((error, ResourceRef::of::<K>())))
    }
    let Some(selector) = workload.selector() else {
        return Ok(History::default());
    };
    match workload {
        Workload::Deployment(_) => {
            let replica_sets = kept(cluster, project, selector).await?;
            Ok(History::new(replica_sets, Vec::new()))
        }
        Workload::StatefulSet(_) | Workload::DaemonSet(_) => {
            let revisions = kept(cluster, project, selector).await?;
            Ok(History::new(Vec::new(), revisions))
        }
        Workload::Job(_) | Workload::CronJob(_) => Ok(History::default()),
    }
}

/// [`read_history`]; empty when the person may not read it, which goes to `unreadable`.
pub(crate) async fn history(
    cluster: &dyn Cluster,
    project: &str,
    workload: Workload<'_>,
    unreadable: &mut Vec<Status>,
) -> Result<History, ApiError> {
    match read_history(cluster, project, workload).await {
        Ok(history) => Ok(history),
        Err(unread) => {
            let (error, kind) = *unread;
            allowed(Err(error), kind.listed_in(Some(project)), unreadable)
        }
    }
}

/// The releases of all of `workloads`, with one list for each kind that they keep.
async fn histories(
    cluster: &dyn Cluster,
    project: &str,
    workloads: &[Workload<'_>],
    unreadable: &mut Vec<Status>,
) -> Result<History, ApiError> {
    async fn kept<K: Resource + DeserializeOwned>(
        cluster: &dyn Cluster,
        project: &str,
        used: bool,
    ) -> Result<Vec<K>, ClusterError> {
        if used {
            cluster.list(Some(project)).await
        } else {
            Ok(Vec::new())
        }
    }
    let replica_sets = workloads
        .iter()
        .any(|w| matches!(w, Workload::Deployment(_)));
    let revisions = workloads
        .iter()
        .any(|w| matches!(w, Workload::StatefulSet(_) | Workload::DaemonSet(_)));
    let (replica_sets, revisions) = futures_util::join!(
        kept::<ReplicaSet>(cluster, project, replica_sets),
        kept::<ControllerRevision>(cluster, project, revisions),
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

/// The query of [`project`] (for the description; parsed by [`Shown`]).
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct TimelineQuery {
    /// `true`: only what people and tools changed, without warnings, stops and the writes of the
    /// cluster's controllers.
    changes: Option<bool>,
    /// Only the entries of this workload, as `Deployment/web`.
    workload: Option<String>,
}

/// The entries a request asks for, chosen before the newest are kept.
#[derive(Debug, Default)]
struct Shown {
    changes: bool,
    workload: Option<String>,
}

impl Shown {
    fn parse(query: Option<&str>) -> Self {
        let mut shown = Self::default();
        for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            match name.as_ref() {
                "changes" => shown.changes = value == "true",
                "workload" => shown.workload = Some(value.into_owned()),
                _ => {}
            }
        }
        shown
    }

    fn holds(&self, workload: &WorkloadRef) -> bool {
        self.workload
            .as_ref()
            .is_none_or(|w| *w == format!("{}/{}", workload.kind.as_str(), workload.name))
    }
}

/// What changed in a project and what went wrong, newest first: releases, each field manager's
/// last write, warnings folded by reason and containers that stopped, for every workload.
#[utoipa::path(get, path = "/api/v1/projects/{project}/timeline", tag = "projects",
    operation_id = "getProjectTimeline",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           TimelineQuery),
    responses((status = 200, body = Timeline), Problems<403>))]
pub(crate) async fn project(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<Timeline>, ApiError> {
    let read = state
        .project_reads
        .get(&cluster, &project, state.clock)
        .await?;
    let cluster = cluster.as_ref();
    let mut unreadable = read.document.errors.clone();
    let shown = Shown::parse(query.as_deref());
    let mut workloads = zeabur_graph::workloads(&read.snapshot);
    workloads.retain(|workload| shown.holds(&workload.reference()));
    let history = histories(cluster, &project, &workloads, &mut unreadable).await?;
    let sources = Sources::new(&read.snapshot, &read.events, &history);
    let mut items = Vec::new();
    for workload in workloads {
        items.extend(of_workload(&sources, workload, &mut unreadable)?);
    }
    if shown.changes {
        items.retain(TimelineEntry::is_change);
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
    let history = history(cluster, &project, workload, &mut unreadable).await?;
    let sources = Sources::new(&read.snapshot, &read.events, &history);
    let (items, truncated) = newest(of_workload(&sources, workload, &mut unreadable)?);
    Ok(Json(Timeline {
        id: format!("{}/timeline", id::service(&project, workload_kind, &name)),
        items,
        truncated,
        errors: unreadable,
    }))
}
