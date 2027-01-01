//! A CronJob's runs: the Jobs it controls, newest first, with their pods for the logs.
//!
//! The page asks again while a run goes on, so this reads three lists and not the whole project.
//! The CronJob's history limits keep the answer short; the newest 50 are sent.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Kind;
use zeabur_graph::controller_of;
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::Resource;
use zeabur_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::k8s_openapi::jiff::tz::TimeZone;
use zeabur_model::kernel::object::owned_by;
use zeabur_model::{Health, WorkloadKind};

use crate::error::{ApiError, Problems, list_of, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::not_found;
use crate::services::cron;

const LIMIT: usize = 50;

/// How a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RunStatus {
    /// Its pods run, or wait to.
    Running,
    /// It completed (`Complete`).
    Succeeded,
    /// It failed (`Failed`).
    Failed,
}

impl RunStatus {
    const fn health(self) -> Health {
        match self {
            Self::Failed => Health::Fail,
            Self::Running => Health::Ok,
            Self::Succeeded => Health::Idle,
        }
    }
}

/// One run of a CronJob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskRun {
    /// The Job's name.
    pub name: String,
    /// How it stands.
    pub status: RunStatus,
    /// Its status dot: a failed run fails, a running one is fine, a finished one is idle.
    pub health: Health,
    /// Someone started it by hand (`cronjob.kubernetes.io/instantiate: manual`).
    pub manual: bool,
    /// When it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// Its pods, newest last, for their logs.
    pub pods: Vec<String>,
}

/// A CronJob's runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskRuns {
    /// `projects/<project>/services/cronjob/<name>/runs`.
    pub id: String,
    /// The newest runs first, at most 50.
    pub runs: Vec<TaskRun>,
    /// When the schedule starts the next one. Absent when the CronJob is suspended, or its
    /// schedule or time zone names no time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<Timestamp>,
}

/// A CronJob's runs, newest first.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/runs", tag = "services",
    operation_id = "listTaskRuns",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "cronjob; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = TaskRuns), Problems<404>))]
pub(crate) async fn runs(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<TaskRuns>, ApiError> {
    if WorkloadKind::parse(&kind) != Some(WorkloadKind::CronJob) {
        return Err(not_found(&project, &kind, &name));
    }
    let namespace = Some(project.as_str());
    let (cron_jobs, jobs, pods) = futures_util::join!(
        cluster.list::<CronJob>(namespace),
        cluster.list::<Job>(namespace),
        cluster.list::<Pod>(namespace),
    );
    let what = format!("project {project}");
    let cron_jobs = cron_jobs.map_err(|e| read_problem(e, &what, list_of::<CronJob>(namespace)))?;
    let jobs = jobs.map_err(|e| read_problem(e, &what, list_of::<Job>(namespace)))?;
    // Without the right to list pods a run has no logs to open; the rest still tells how it stands.
    let pods = match pods.map_err(|e| read_problem(e, &what, list_of::<Pod>(namespace))) {
        Err(error) if error.0.kind == Kind::Forbidden => Vec::new(),
        pods => pods?,
    };
    let Some(cron_job) = cron_jobs
        .iter()
        .find(|c| c.metadata.name.as_deref() == Some(name.as_str()))
    else {
        return Err(not_found(&project, "CronJob", &name));
    };
    let mut jobs: Vec<&Job> = jobs
        .iter()
        .filter(|j| controlled_by::<CronJob>(&j.metadata, &name))
        .collect();
    jobs.sort_by(|a, b| {
        b.metadata
            .creation_timestamp
            .cmp(&a.metadata.creation_timestamp)
    });
    let runs = jobs
        .into_iter()
        .take(LIMIT)
        .map(|job| run(job, &pods))
        .collect();
    Ok(Json(TaskRuns {
        id: format!("projects/{project}/services/cronjob/{name}/runs"),
        runs,
        next_at: next_at(cron_job, (state.clock)()),
    }))
}

/// Without a `timeZone` the schedule is in the controller's own zone, which Kubernetes does not
/// tell; it is taken as UTC, as the pages write it.
fn next_at(cron_job: &CronJob, now: Timestamp) -> Option<Timestamp> {
    let spec = cron_job.spec.as_ref()?;
    if spec.suspend == Some(true) {
        return None;
    }
    let zone = match spec.time_zone.as_deref() {
        Some(name) => TimeZone::get(name).ok()?,
        None => TimeZone::UTC,
    };
    cron::next(&spec.schedule, &zone, now)
}

fn run(job: &Job, pods: &[Pod]) -> TaskRun {
    let status = job.status.as_ref();
    let condition = |kind: &str| {
        status
            .and_then(|s| s.conditions.as_ref())
            .into_iter()
            .flatten()
            .find(|c| c.type_ == kind && c.status == "True")
    };
    let failed = condition("Failed");
    let state = if failed.is_some() {
        RunStatus::Failed
    } else if condition("Complete").is_some() {
        RunStatus::Succeeded
    } else {
        RunStatus::Running
    };
    let name = job.metadata.name.clone().unwrap_or_default();
    let mut owned: Vec<_> = pods
        .iter()
        .filter(|p| controlled_by::<Job>(&p.metadata, &name))
        .collect();
    owned.sort_by(|a, b| {
        a.metadata
            .creation_timestamp
            .cmp(&b.metadata.creation_timestamp)
    });
    TaskRun {
        name,
        status: state,
        health: state.health(),
        manual: job
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get("cronjob.kubernetes.io/instantiate"))
            .is_some_and(|v| v == "manual"),
        started_at: status.and_then(|s| s.start_time.as_ref()).map(|t| t.0),
        // Only a Job that succeeds has a `completionTime`.
        finished_at: status
            .and_then(|s| s.completion_time.as_ref())
            .or_else(|| failed.and_then(|c| c.last_transition_time.as_ref()))
            .map(|t| t.0),
        pods: owned
            .into_iter()
            .filter_map(|p| p.metadata.name.clone())
            .collect(),
    }
}

/// Owners are matched by kind and name: names are unique in the namespace at any one time.
fn controlled_by<K: Resource>(meta: &ObjectMeta, name: &str) -> bool {
    controller_of(meta).is_some_and(|o| owned_by::<K>(o) && o.name == name)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_run_reads_its_condition_and_pods() {
        let job: Job = serde_json::from_value(json!({
            "metadata": {"name": "nightly-1",
                "annotations": {"cronjob.kubernetes.io/instantiate": "manual"}},
            "status": {"startTime": "2026-10-23T03:00:00Z",
                "conditions": [{"type": "Failed", "status": "True",
                    "lastTransitionTime": "2026-10-23T03:01:10Z"}]}
        }))
        .unwrap();
        let pod = |name: &str, api_version: &str, owner: &str| {
            serde_json::from_value(json!({"metadata": {"name": name, "ownerReferences": [
                {"apiVersion": api_version, "kind": "Job", "name": owner, "uid": "u", "controller": true}
            ]}}))
            .unwrap()
        };
        let run = run(
            &job,
            &[
                pod("nightly-1-a", "batch/v1", "nightly-1"),
                pod("other", "batch/v1", "nightly-2"),
                pod("volcano", "batch.volcano.sh/v1alpha1", "nightly-1"),
            ],
        );
        assert_eq!(run.status, RunStatus::Failed);
        assert_eq!(run.health, Health::Fail);
        assert!(run.manual);
        assert_eq!(run.pods, vec!["nightly-1-a"]);
        assert_eq!(
            run.finished_at.map(|at| at.to_string()).as_deref(),
            Some("2026-10-23T03:01:10Z")
        );
    }
}
