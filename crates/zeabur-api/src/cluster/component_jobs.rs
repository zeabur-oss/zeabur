//! The component Jobs and how far each has come.
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/component-jobs` | every component Job in `zeabur-components`, with its steps and objects from its Pod's log |
//!
//! A component installs through one Job that Zeabur Catalog's engine plans and the person writes
//! ([`super::components`]). The Job runs on after the page closes or Zeabur restarts, so the page
//! reads its progress from the cluster: the Job, its newest Pod and that Pod's log, in which the
//! Job prints one event per line ([`zeabur_catalog::job`]). kube-apiserver deletes a finished Job
//! and its log a day later (`ttlSecondsAfterFinished`). Only cluster administrators read the
//! namespace, so the route is refused to anyone else.

use futures_util::future::join_all;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_catalog::job::{ComponentJob, progress};
use zeabur_core::names::COMPONENT_JOB_NAMESPACE;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_kube::{Cluster, ClusterExt as _, LogOptions};

use super::node_shells::require_admin;
use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::Person;

/// The container of a component Job that prints the events.
const CONTAINER: &str = "job";

/// The last lines of a Job's log that its progress reads.
const LOG_LINES: i64 = 5_000;

/// The label the Job controller puts on a Job's Pods, with the Job's name.
const JOB_NAME_LABEL: &str = "batch.kubernetes.io/job-name";

/// The component Jobs.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentJobList {
    /// Each Job that has not expired, by component.
    pub items: Vec<ComponentJob>,
}

/// Every component Job with its releases, steps and objects; `403` unless the person may do
/// everything everywhere. A Job that does not read as a component Job is left out.
#[utoipa::path(get, path = "/api/v1/cluster/component-jobs", tag = "cluster",
    operation_id = "listComponentJobs",
    responses((status = 200, body = ComponentJobList), Problems<403>))]
pub(crate) async fn list(Person(cluster): Person) -> Result<Json<ComponentJobList>, ApiError> {
    require_admin(
        cluster.as_ref(),
        "component installs",
        "a component Job runs Helm as a cluster administrator.",
    )
    .await?;
    let what = "the component Jobs";
    let namespace = Some(COMPONENT_JOB_NAMESPACE);
    let (jobs, pods) = futures_util::try_join!(
        cluster.list::<Job>(namespace),
        cluster.list::<Pod>(namespace)
    )
    .map_err(|e| ApiError::from(e.into_problem(what)))?;
    let items = join_all(jobs.iter().map(|job| read(cluster.as_ref(), job, &pods))).await;
    let mut items: Vec<ComponentJob> = items.into_iter().flatten().collect();
    items.sort_by(|a, b| a.component.cmp(&b.component));
    Ok(Json(ComponentJobList { items }))
}

/// The progress of `job`, from its newest Pod among `pods` and that Pod's log; `None` when the
/// Job does not read as a component Job.
async fn read(cluster: &dyn Cluster, job: &Job, pods: &[Pod]) -> Option<ComponentJob> {
    let name = job.metadata.name.as_deref()?;
    let pod = pods
        .iter()
        .filter(|p| {
            p.metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(JOB_NAME_LABEL))
                .is_some_and(|n| n == name)
        })
        .max_by(|a, b| {
            a.metadata
                .creation_timestamp
                .cmp(&b.metadata.creation_timestamp)
        });
    let log = match pod.and_then(|p| p.metadata.name.as_deref()) {
        Some(pod) => {
            let options = LogOptions {
                container: Some(CONTAINER.to_owned()),
                tail_lines: Some(LOG_LINES),
                ..LogOptions::default()
            };
            cluster
                .pod_logs(COMPONENT_JOB_NAMESPACE, pod, &options)
                .await
                .ok()
        }
        None => None,
    };
    progress(job, pod, log.as_deref()).ok()
}
