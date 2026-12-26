//! Zeabur Builder in the API: `GET /projects/{p}/builds`, the project's `Build`s and their runs
//! (see `zeabur_modules::zeabur_builder`), read as the person.
//!
//! Which service a `Build` builds for is the page's to decide, by image repository; the answer
//! gives each run the pod whose logs show it, when the pod is still there (its Job is deleted
//! ten minutes after it finishes). Whether Keel updates a service is the service's
//! (`zeabur_model::ImageUpdates`).

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, LogOptions, ResourceRef};
use zeabur_model::{Health, Listed, ObjectReference};
use zeabur_modules::Reading;
use zeabur_modules::zeabur_builder::phases::{
    self, BUILD_CONTAINER, BuildPhase, BuildRun, FETCH_CONTAINER, Logs, PLAN_CONTAINER,
};
use zeabur_modules::zeabur_builder::{
    self, BUILD_RUNS, BUILDS, CLUSTER_BUILDERS, RUN_LABEL, ZeaburBuilderBuild,
    ZeaburBuilderProblem, ZeaburBuilderRun,
};

mod problems;

use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// A run and the pod that ran it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBuildRun {
    /// The run.
    #[serde(flatten)]
    pub run: ZeaburBuilderRun,
    /// Its pod, while it is there.
    pub pod: Option<String>,
    /// The pod's containers, in the order they run (`fetch`, `plan`, `build`).
    pub containers: Vec<String>,
    /// `ok` when it succeeded, `fail` when it failed, `progress` while it runs, else `idle`.
    pub health: Health,
    /// Its fetch, plan, build and push, without their output and steps
    /// (`GET /projects/{p}/build-runs/{run}/phases` has them).
    pub phases: Vec<BuildPhase>,
}

/// A `Build`, and what its problem and its newest run say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBuild {
    /// The `Build`.
    #[serde(flatten)]
    pub build: ZeaburBuilderBuild,
    /// The credentials the Git host rejected, when it rejected them and no run is under way.
    pub rejected_credentials: Option<RejectedCredentials>,
    /// Its newest build ran out of memory: a higher build memory fixes it.
    pub out_of_memory: bool,
    /// The Secret that holds the build variables the options form writes.
    pub env_secret: String,
}

/// Which credentials a Git host rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RejectedCredentials {
    /// A deploy key, over SSH.
    DeployKey,
    /// A token, over HTTPS.
    Token,
}

/// How long a request to build again may wait for its run.
const REBUILD_WINDOW: SignedDuration = SignedDuration::from_mins(2);

/// How long after a build its service may still be waiting for the new image.
const HANDOVER: SignedDuration = SignedDuration::from_mins(2);

/// Whether `run` came to an end.
fn finished(run: &ZeaburBuilderRun) -> bool {
    matches!(
        run.phase.as_deref(),
        Some("Succeeded" | "Failed" | "Cancelled")
    )
}

fn run_health(run: &ZeaburBuilderRun) -> Health {
    match run.phase.as_deref() {
        Some("Succeeded") => Health::Ok,
        Some("Failed") => Health::Fail,
        Some("Pending" | "Planning" | "Building") => Health::Progress,
        _ => Health::Idle,
    }
}

/// Whether Git reaches `url` over SSH: `ssh://…` or the scp-like `user@host:path`.
fn over_ssh(url: &str) -> bool {
    if url.starts_with("ssh://") {
        return true;
    }
    let Some((user, rest)) = url.split_once('@') else {
        return false;
    };
    let user_ok = !user.is_empty()
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    user_ok
        && rest
            .split_once(':')
            .is_some_and(|(host, _)| !host.is_empty() && !host.contains('/'))
}

/// The credentials the Git host rejected, from the `reason` a `Build` cannot build.
fn rejected(build: &ZeaburBuilderBuild, reason: Option<&str>) -> Option<RejectedCredentials> {
    (reason == Some("AuthFailed") && build.credentials.is_some()).then(|| {
        if over_ssh(build.git_url.as_deref().unwrap_or_default()) {
            RejectedCredentials::DeployKey
        } else {
            RejectedCredentials::Token
        }
    })
}

/// Whether the `Build`, for the `reason` it cannot build, or its `newest` run ran out of memory.
fn out_of_memory(reason: Option<&str>, newest: Option<&ZeaburBuilderRun>) -> bool {
    reason == Some("OutOfMemory")
        || newest.is_some_and(|r| {
            r.phase.as_deref() == Some("Failed") && r.reason.as_deref() == Some("OutOfMemory")
        })
}

/// Why `build` cannot build. A run under way may clear it, so it does not count until the run
/// ends.
fn problem_of<'a>(
    build: &'a ZeaburBuilderBuild,
    newest: Option<&ZeaburBuilderRun>,
) -> Option<&'a ZeaburBuilderProblem> {
    build
        .problem
        .as_ref()
        .filter(|_| newest.is_none_or(finished))
}

/// `build` with what its problem and its newest run in `runs` (newest first) say.
/// Without a readable run list, a retry may already be clearing the reported problem.
fn judged(build: ZeaburBuilderBuild, runs: Option<&[ProjectBuildRun]>) -> ProjectBuild {
    let newest = runs.and_then(|runs| runs.iter().map(|r| &r.run).find(|r| r.build == build.name));
    let reason = runs
        .and_then(|_| problem_of(&build, newest))
        .and_then(|p| p.reason.as_deref());
    ProjectBuild {
        env_secret: zeabur_plan::variables_name(&build.name),
        rejected_credentials: rejected(&build, reason),
        out_of_memory: out_of_memory(reason, newest),
        build,
    }
}

/// Whether a build is under way or about to be at `now`: a run not finished, a `Build` with no
/// image, run or problem yet, or a request to build again, at most [`REBUILD_WINDOW`] old, that no
/// run has answered yet.
fn building(builds: &[&ZeaburBuilderBuild], runs: &[&ZeaburBuilderRun], now: Timestamp) -> bool {
    if runs.iter().any(|r| !finished(r)) {
        return true;
    }
    builds.iter().any(|build| {
        if build.suspended {
            return false;
        }
        let newest = runs.iter().find(|r| r.build == build.name);
        if build.latest_image.is_none() && build.problem.is_none() && newest.is_none() {
            return true;
        }
        let Some(asked) = build
            .rebuild_requested
            .as_deref()
            .and_then(|t| t.parse::<Timestamp>().ok())
        else {
            return false;
        };
        now.duration_since(asked) <= REBUILD_WINDOW
            && newest
                .and_then(|r| r.created_at)
                .is_none_or(|created| created < asked)
    })
}

/// Whether a run succeeded within [`HANDOVER`], so its image may not have reached its service yet.
fn handing_over(runs: &[&ZeaburBuilderRun], now: Timestamp) -> bool {
    runs.iter().any(|r| {
        r.phase.as_deref() == Some("Succeeded")
            && r.finished_at
                .is_some_and(|at| now.duration_since(at) <= HANDOVER)
    })
}

/// A project's builds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBuilds {
    /// Why the `Build`s could not be read: `404 NotFound` when Zeabur Builder is not installed,
    /// the refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The catalogue component that installs Zeabur Builder.
    pub component: Option<zeabur_catalog::ComponentRef>,
    /// The `Build`s, by name.
    pub builds: Vec<ProjectBuild>,
    /// Their runs, newest first.
    pub runs: Listed<ProjectBuildRun>,
    /// A build is under way or about to be, so a client polls sooner.
    pub building: bool,
    /// The `agent` builder, whose model writes a Dockerfile: none when the cluster does not have
    /// it or the person cannot read `ClusterBuilder`s. A service can build with it only while it
    /// is ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<zeabur_builder::AgentBuilder>,
    /// Keel's webhook for new images, which a `newBuilds` update tells when a `Build` names none.
    pub keel_webhook: String,
    /// What could not be read besides the lists: the pods of the runs.
    pub errors: Vec<Status>,
}

/// The project's Zeabur Builder `Build`s and their runs, with the pod of each run, read as the
/// person. `state` is `not-installed` when the cluster does not serve `builder.zeabur.com`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/builds", tag = "projects",
    operation_id = "getProjectBuilds",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectBuilds), Problems<403>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectBuilds>, ApiError> {
    read(
        cluster.as_ref(),
        &crate::cluster::catalog::current(&state).await.components,
        &project,
        (state.clock)(),
    )
    .await
    .map(Json)
    .map_err(|e| ApiError::from(e.into_problem(&format!("builds of {project}"))))
}

/// The `Build`s and their runs, each with why it was not read.
/// The Build supplies the source and last good image independently of run history.
/// Only a complete run list can establish the newest attempt or its absence.
type Sources = (
    Result<Vec<ZeaburBuilderBuild>, Status>,
    Result<Vec<BuildRun>, Status>,
);

fn read_error(read: &zeabur_modules::Read, project: &str, error: ClusterError) -> Status {
    let status = match error {
        ClusterError::Status(status) => status,
        ClusterError::Decode(_) => {
            Status::from_code(422, "The cluster returned invalid build data.")
        }
        ClusterError::Transport(_) => Status::from_code(503, "The cluster could not be reached."),
        ClusterError::InvalidName(_) => Status::not_found(read.group, read.resource),
    };
    crate::views::refused(read.resource().listed_in(Some(project)), status)
}

async fn sources(cluster: &dyn Cluster, project: &str, now: Timestamp) -> Sources {
    let (builds, runs) = futures_util::join!(
        crate::cluster::modules::read_in(cluster, &BUILDS, Some(project)),
        crate::cluster::modules::read_in(cluster, &BUILD_RUNS, Some(project)),
    );
    let builds = match builds {
        Ok(Reading::Objects(objects)) => zeabur_modules::try_parsed_all(&objects)
            .map(|objects| zeabur_builder::builds(&objects, Some(now)))
            .map_err(|e| read_error(&BUILDS, project, e)),
        Ok(Reading::NotInstalled(status) | Reading::Refused(status)) => Err(status),
        Err(e) => Err(read_error(&BUILDS, project, e)),
    };
    let runs = match runs {
        Ok(Reading::Objects(objects)) => zeabur_modules::try_parsed_all(&objects)
            .map_err(|e| read_error(&BUILD_RUNS, project, e)),
        Ok(Reading::NotInstalled(status) | Reading::Refused(status)) => Err(status),
        Err(e) => Err(read_error(&BUILD_RUNS, project, e)),
    };
    (builds, runs)
}

/// What [`apply_build_status`] found besides the services' status.
pub(crate) struct BuildStatus {
    /// A build is under way, or its new image is about to reach its service.
    pub(crate) moving: bool,
    /// Why the builds could not be read.
    pub(crate) error: Option<Status>,
}

/// Gives the services that run a `Build`'s image the build's status and what is wrong with it.
/// Keep workload diagnoses intact when either list is incomplete. A missing Builder
/// installation is normal, but a missing run API alongside served Builds is partial.
pub(crate) async fn apply_build_status(
    cluster: &dyn Cluster,
    snapshot: &zeabur_graph::Snapshot,
    services: &mut [zeabur_model::Service],
    now: Timestamp,
) -> BuildStatus {
    let failed = |error| BuildStatus {
        moving: false,
        error,
    };
    let (builds, objects) = sources(cluster, &snapshot.namespace, now).await;
    let builds = match builds {
        Ok(builds) => builds,
        Err(status) if status.is_not_found() => return failed(None),
        Err(status) => return failed(Some(status)),
    };
    let runs = zeabur_builder::runs(objects.as_deref().unwrap_or_default());
    let sources = zeabur_graph::builds::Sources::new(
        snapshot,
        builds.iter().filter_map(|b| {
            Some((
                b.name.as_str(),
                b.repository.as_deref()?,
                b.latest_image.as_deref(),
            ))
        }),
        objects.is_ok().then(|| {
            runs.iter()
                .filter_map(|r| Some((r.build.as_str(), r.digest.as_deref()?)))
        }),
    );
    let workloads: std::collections::BTreeMap<_, _> = zeabur_graph::workloads(snapshot)
        .into_iter()
        .map(|w| ((w.kind(), w.name()), w))
        .collect();
    for service in services {
        if let Some(workload) =
            workloads.get(&(service.workload.kind, service.workload.name.as_str()))
        {
            service.build_sources = sources.resolve(*workload);
        }
        if objects.is_err() {
            continue;
        }
        let failed = zeabur_builder::built_image(service, &builds, &runs);
        problems::wrong_port(service, &builds, now);
        if let Some(build) = failed {
            let newest = runs.iter().find(|run| run.build == build.name);
            let found = problems::build_failed(service, build, newest);
            service.diagnoses.push(found);
        }
        service.diagnoses.sort_by_key(|d| d.severity);
    }
    if let Err(status) = objects {
        return failed(Some(status));
    }
    let runs: Vec<_> = runs.iter().collect();
    BuildStatus {
        moving: building(&builds.iter().collect::<Vec<_>>(), &runs, now)
            || handing_over(&runs, now),
        error: None,
    }
}

/// The last lines of a container's log a run's phases read.
const PHASE_LOG_LINES: i64 = 5_000;

/// A run's phases, with their output.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBuildPhases {
    /// The `BuildRun`.
    pub origin: ObjectReference,
    /// Its fetch, plan, build and push.
    pub phases: Vec<BuildPhase>,
}

/// A run's fetch, plan, build and push: their state and time from the run's
/// status and its pod's containers, and their output from the containers' logs while the pod is
/// there; else the build steps the run's status keeps.
#[utoipa::path(get, path = "/api/v1/projects/{project}/build-runs/{run}/phases", tag = "projects",
    operation_id = "getBuildRunPhases",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
        ("run" = String, Path, description = "The `BuildRun`")),
    responses((status = 200, body = ProjectBuildPhases), Problems<403>, Problems<404>))]
pub(crate) async fn run_phases(
    Person(cluster): Person,
    Path((project, run)): Path<(String, String)>,
) -> Result<Json<ProjectBuildPhases>, ApiError> {
    let what = format!("build run {run}");
    let object = cluster
        .find_object(&BUILD_RUNS.resource(), Some(&project), &run)
        .await
        .map_err(|e| ApiError::from(e.into_problem(&what)))?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("{what} could not be found."),
            ))
        })?;
    let build_run: BuildRun = zeabur_modules::try_parsed(&object)
        .map_err(|e| ApiError::from(ClusterError::from(e).into_problem(&what)))?;
    let pod = run_pod(cluster.as_ref(), &project, &run).await;
    let log = |container: &'static str| {
        let cluster = cluster.as_ref();
        let (project, pod) = (&project, &pod);
        async move {
            let pod = pod.as_ref()?.metadata.name.as_deref()?;
            let options = LogOptions {
                container: Some(container.to_owned()),
                tail_lines: Some(PHASE_LOG_LINES),
                ..LogOptions::default()
            };
            cluster.pod_logs(project, pod, &options).await.ok()
        }
    };
    let (fetch, plan, build) = futures_util::join!(
        log(FETCH_CONTAINER),
        log(PLAN_CONTAINER),
        log(BUILD_CONTAINER)
    );
    let logs = Logs {
        fetch: fetch.as_deref(),
        plan: plan.as_deref(),
        build: build.as_deref(),
    };
    Ok(Json(ProjectBuildPhases {
        origin: ObjectReference::complete(
            &BUILD_RUNS.resource().api_version(),
            BUILD_RUNS.kind,
            Some(&project),
            &run,
        ),
        phases: phases::phases(&build_run, pod.as_ref(), logs),
    }))
}

/// The newest pod of `run`; `None` when there is none or it cannot be read.
async fn run_pod(cluster: &dyn Cluster, project: &str, run: &str) -> Option<Pod> {
    let pods = cluster
        .list_labelled(&ResourceRef::of::<Pod>(), Some(project), RUN_LABEL, run)
        .await
        .ok()?;
    let name = pods
        .iter()
        .max_by(|a, b| a.creation_timestamp.cmp(&b.creation_timestamp))?
        .name
        .clone()?;
    cluster.find::<Pod>(Some(project), &name).await.ok()?
}

/// `run` with its newest pod among `pods` and its phases, which `objects` holds.
fn with_pod(run: ZeaburBuilderRun, objects: &[BuildRun], pods: &[Pod]) -> ProjectBuildRun {
    let pod = pods
        .iter()
        .filter(|p| {
            p.metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(RUN_LABEL))
                .is_some_and(|name| *name == run.name)
        })
        .max_by(|a, b| {
            a.metadata
                .creation_timestamp
                .cmp(&b.metadata.creation_timestamp)
        });
    let containers = pod.and_then(|p| p.spec.as_ref()).map_or_default(|spec| {
        spec.init_containers
            .iter()
            .flatten()
            .chain(&spec.containers)
            .map(|c| c.name.clone())
            .collect()
    });
    let phases = objects
        .iter()
        .find(|o| o.metadata.name.as_deref() == Some(&run.name))
        .map_or_default(|object| {
            phases::phases(object, pod, Logs::default())
                .into_iter()
                .map(BuildPhase::summary)
                .collect()
        });
    ProjectBuildRun {
        health: run_health(&run),
        run,
        pod: pod.and_then(|p| p.metadata.name.clone()),
        containers,
        phases,
    }
}

async fn read(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    now: Timestamp,
) -> Result<ProjectBuilds, ClusterError> {
    let mut errors = Vec::new();
    let (builds, runs) = sources(cluster, project, now).await;
    let pods: Vec<Pod> = if runs.is_err() {
        Vec::new()
    } else {
        match cluster.list(Some(project)).await {
            Ok(pods) => pods,
            Err(error) => {
                errors.push(error.into_unreadable(list_of::<Pod>(Some(project)))?.into());
                Vec::new()
            }
        }
    };
    let runs = Listed::from(runs.map(|objects| {
        zeabur_builder::runs(&objects)
            .into_iter()
            .map(|run| with_pod(run, &objects, &pods))
            .collect()
    }));
    let (builds, error) = match builds {
        Ok(builds) => (builds, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    let builds: Vec<ProjectBuild> = builds
        .into_iter()
        .map(|build| judged(build, runs.items()))
        .collect();
    // Every member may read `ClusterBuilder`s (`zeabur-member`); a person who cannot is not
    // offered the agent, and the form says nothing more.
    let agent = if error.is_some() {
        None
    } else {
        match crate::cluster::modules::read_in(cluster, &CLUSTER_BUILDERS, None).await? {
            Reading::Objects(objects) => {
                zeabur_builder::agent_builder(&zeabur_modules::try_parsed_all(&objects)?)
            }
            Reading::NotInstalled(_) | Reading::Refused(_) => None,
        }
    };
    Ok(ProjectBuilds {
        error,
        agent,
        component: crate::cluster::modules::component(catalogue, &zeabur_builder::MODULE),
        building: runs.items().is_some_and(|runs| {
            building(
                &builds.iter().map(|b| &b.build).collect::<Vec<_>>(),
                &runs.iter().map(|r| &r.run).collect::<Vec<_>>(),
                now,
            )
        }),
        builds,
        runs,
        keel_webhook: zeabur_plan::KEEL_WEBHOOK.to_owned(),
        errors,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn build(extra: &Value) -> ZeaburBuilderBuild {
        let mut value = json!({
            "name": "web", "archive": false, "awaitingUpload": false, "env": [],
            "suspended": false, "keelWebhooks": [],
            "readiness": {"status": "current", "reason": "ready"}, "conditions": [],
        });
        if let (Some(fields), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
            fields.extend(extra.clone());
        }
        serde_json::from_value(value).unwrap()
    }

    fn run(phase: Option<&str>, reason: Option<&str>, created: Option<&str>) -> ProjectBuildRun {
        let run: ZeaburBuilderRun = serde_json::from_value(json!({
            "name": "web-1", "build": "web", "phase": phase, "reason": reason,
            "createdAt": created, "tags": [],
        }))
        .unwrap();
        ProjectBuildRun {
            health: run_health(&run),
            run,
            pod: None,
            containers: Vec::new(),
            phases: Vec::new(),
        }
    }

    fn problem(reason: &str) -> Value {
        json!({"condition": "SourceReady", "reason": reason, "lasting": true})
    }

    #[test]
    fn a_run_says_its_health_by_its_phase() {
        assert_eq!(run(Some("Succeeded"), None, None).health, Health::Ok);
        assert_eq!(run(Some("Failed"), None, None).health, Health::Fail);
        assert_eq!(run(Some("Building"), None, None).health, Health::Progress);
        assert_eq!(run(Some("Cancelled"), None, None).health, Health::Idle);
    }

    #[test]
    fn rejected_credentials_say_which_by_the_url() {
        let refused = |url: &str| {
            let b = build(&json!({
                "gitUrl": url, "credentials": {"name": "web-git", "own": true},
                "problem": problem("AuthFailed"),
            }));
            judged(b, Some(&[])).rejected_credentials
        };
        assert_eq!(
            refused("git@github.com:a/b.git"),
            Some(RejectedCredentials::DeployKey)
        );
        assert_eq!(
            refused("ssh://git@host/a/b"),
            Some(RejectedCredentials::DeployKey)
        );
        assert_eq!(
            refused("https://github.com/a/b"),
            Some(RejectedCredentials::Token)
        );
        let anonymous = build(&json!({"gitUrl": "git@h:a", "problem": problem("AuthFailed")}));
        assert_eq!(judged(anonymous, Some(&[])).rejected_credentials, None);
    }

    #[test]
    fn a_run_under_way_holds_back_the_problem() {
        let b = build(&json!({
            "gitUrl": "https://h/a", "credentials": {"name": "web-git", "own": true},
            "problem": problem("AuthFailed"),
        }));
        assert_eq!(
            judged(b, Some(&[run(Some("Building"), None, None)])).rejected_credentials,
            None
        );
    }

    #[test]
    fn out_of_memory_comes_from_the_problem_or_the_failed_run() {
        let failed = run(Some("Failed"), Some("OutOfMemory"), None);
        assert!(judged(build(&json!({})), Some(&[failed])).out_of_memory);
        let other = run(Some("Failed"), Some("BuildFailed"), None);
        assert!(!judged(build(&json!({})), Some(&[other])).out_of_memory);
        let problem = build(&json!({"problem": problem("OutOfMemory")}));
        assert!(judged(problem, Some(&[])).out_of_memory);
    }

    #[test]
    fn building_covers_runs_new_builds_and_fresh_rebuild_requests() {
        let now: Timestamp = "2026-10-23T08:01:00Z".parse().unwrap();
        let building = |builds: &[ZeaburBuilderBuild], runs: &[ProjectBuildRun]| {
            let runs: Vec<_> = runs.iter().map(|r| &r.run).collect();
            building(&builds.iter().collect::<Vec<_>>(), &runs, now)
        };
        let built = |extra: &Value| vec![build(extra)];
        let done = run(Some("Succeeded"), None, Some("2026-10-23T07:00:00Z"));
        let image = json!({"latestImage": "r/web:1"});
        assert!(!building(&built(&image), std::slice::from_ref(&done)));
        assert!(building(&built(&image), &[run(None, None, None)]));
        assert!(building(&built(&json!({})), &[]));
        let suspended = built(&json!({"suspended":true,"rebuildRequested":"2026-10-23T08:00:30Z"}));
        assert!(!building(&suspended, &[]));
        assert!(!building(&suspended, std::slice::from_ref(&done)));
        assert!(building(&suspended, &[run(None, None, None)]));
        let failing = json!({"problem": problem("RefNotFound")});
        assert!(!building(&built(&failing), &[]));
        let asked = |at: &str| {
            let mut extra = image.clone();
            extra["rebuildRequested"] = json!(at);
            built(&extra)
        };
        let fresh = asked("2026-10-23T08:00:30Z");
        assert!(building(&fresh, std::slice::from_ref(&done)));
        let stale = asked("2026-10-23T07:30:00Z");
        assert!(!building(&stale, std::slice::from_ref(&done)));
        let answered = run(Some("Succeeded"), None, Some("2026-10-23T08:00:40Z"));
        assert!(!building(&fresh, &[answered]));
    }

    #[test]
    fn a_new_image_is_handed_over_for_a_while_after_its_build() {
        let now: Timestamp = "2026-10-23T08:05:00Z".parse().unwrap();
        let ended = |phase: &str, at: &str| {
            let mut run = run(Some(phase), None, None).run;
            run.finished_at = Some(at.parse().unwrap());
            run
        };
        assert!(handing_over(
            &[&ended("Succeeded", "2026-10-23T08:04:00Z")],
            now
        ));
        assert!(!handing_over(
            &[&ended("Succeeded", "2026-10-23T08:00:00Z")],
            now
        ));
        assert!(!handing_over(
            &[&ended("Failed", "2026-10-23T08:04:00Z")],
            now
        ));
    }
}
