//! How far a component Job has come, from the Job, its Pod and the Pod's log.
//!
//! Zeabur Catalog's component Job ([`zeabur_catalog_engine::job`]) runs the releases of one
//! component in order and prints one [`Event`] per line to its Pod log. The Job's `args[0]` holds
//! its [`Spec`], so every release and step is known before the first event. The log may hold only
//! its last lines: a step that started means every step before it is done. The Pod's termination
//! message holds the Job's [`Outcome`], which says where it stopped when the log is gone.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_catalog_engine::job::{Event, ObjectRef, Outcome, ReleaseSpec, Spec, Step};
use zeabur_catalog_engine::plan::Action;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_kube::k8s_openapi::jiff::Timestamp;

/// The most output lines kept for a step: its last ones.
pub const MAX_LINES: usize = 50;

/// Where a component Job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    /// Its Pod has not finished.
    Running,
    /// Every release is installed and Current (`Complete`).
    Succeeded,
    /// A step failed, or kube-apiserver stopped it (`Failed`).
    Failed,
}

/// Where a step of a release is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum JobStepState {
    /// Not started.
    Pending,
    /// Under way.
    Running,
    /// Finished.
    Done,
    /// Failed: the Job stopped here.
    Failed,
}

/// A step the Job runs for a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum JobStepName {
    /// The `helmcharts.helm.cattle.io/unmanaged` annotation on the release's `HelmChart`, so the
    /// k3s Helm controller leaves the release alone.
    Adopt,
    /// `helm pull` and the digest check.
    Pull,
    /// The download of a manifest release's files and their SHA-256 check.
    Fetch,
    /// The list of objects the release writes.
    Template,
    /// The server-side apply of a chart's `crds/`.
    Crds,
    /// `helm upgrade --install`.
    Upgrade,
    /// `kubectl apply --server-side --applyset --prune`.
    Apply,
    /// The wait until every object is Current.
    Wait,
    /// `helm uninstall --wait`.
    Uninstall,
    /// The deletion of the objects a release wrote, except namespaces and CRDs.
    Prune,
    /// The deletion of the release's `HelmChart`, its `HelmChartConfig` and the
    /// `ClusterRoleBinding` the k3s Helm controller made for it.
    Retire,
}

impl From<Step> for JobStepName {
    fn from(step: Step) -> Self {
        match step {
            Step::Pull => Self::Pull,
            Step::Fetch => Self::Fetch,
            Step::Template => Self::Template,
            Step::Crds => Self::Crds,
            Step::Upgrade => Self::Upgrade,
            Step::Apply => Self::Apply,
            Step::Wait => Self::Wait,
            Step::Uninstall => Self::Uninstall,
            Step::Prune => Self::Prune,
            Step::Adopt => Self::Adopt,
            Step::Retire => Self::Retire,
        }
    }
}

/// What kind of release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum JobReleaseKind {
    /// A Helm chart.
    Helm,
    /// Objects in the catalog file.
    Inline,
    /// Objects in files at URLs.
    Manifest,
}

/// One step of a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JobStep {
    /// The step.
    pub step: JobStepName,
    /// Where it is.
    pub state: JobStepState,
    /// When it started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// When it finished or failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The last lines of `helm` or `kubectl` output, at most [`MAX_LINES`].
    pub output: Vec<String>,
}

/// An object a release writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JobObject {
    /// Its `apiVersion`.
    pub api_version: String,
    /// Its kind.
    pub kind: String,
    /// Its namespace, for a namespaced object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
    /// Why it is not Current yet, while the release waits for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
}

/// One release of the component, in the order the Job runs them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JobRelease {
    /// Its name in the component file.
    pub name: String,
    /// What kind of release.
    pub kind: JobReleaseKind,
    /// Its namespace.
    pub namespace: String,
    /// The Job removes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removes: bool,
    /// Its steps, in order.
    pub steps: Vec<JobStep>,
    /// The objects it writes, once its `template` step listed them.
    pub objects: Vec<JobObject>,
}

/// A field of an object that another field manager owns, so the Job did not change it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JobConflict {
    /// The object, when the error names it: Helm does, `kubectl apply` does not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<JobObject>,
    /// The field, as kube-apiserver names it (`.spec.replicas`).
    pub field: String,
    /// The field manager that owns it.
    pub manager: String,
}

/// How the Job ended, from its Pod's termination message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum JobOutcome {
    /// Every release is installed and Current, or removed.
    Done,
    /// A step failed.
    Failed {
        /// The release.
        release: String,
        /// The step.
        step: JobStepName,
        /// Why.
        message: String,
    },
    /// A write would change fields other field managers own. Running the Job again with
    /// `forceConflicts` takes them over.
    Conflicts {
        /// The release.
        release: String,
        /// The step.
        step: JobStepName,
        /// The fields.
        conflicts: Vec<JobConflict>,
    },
    /// The Job of an earlier component failed or is gone, so no release started.
    Blocked {
        /// That Job.
        job: String,
        /// Why.
        message: String,
    },
}

impl From<Outcome> for JobOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Done => Self::Done,
            Outcome::Failed {
                release,
                step,
                message,
            } => Self::Failed {
                release,
                step: step.into(),
                message,
            },
            Outcome::Conflicts {
                release,
                step,
                conflicts,
            } => Self::Conflicts {
                release,
                step: step.into(),
                conflicts: conflicts
                    .into_iter()
                    .map(|c| JobConflict {
                        object: c.object.map(object_of),
                        field: c.field,
                        manager: c.manager,
                    })
                    .collect(),
            },
            Outcome::Blocked { job, message } => Self::Blocked { job, message },
        }
    }
}

/// A component Job and how far it has come.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentJob {
    /// The component.
    pub component: String,
    /// The Job's name.
    pub name: String,
    /// The catalog release the Job installs from.
    pub catalog_version: String,
    /// Its newest Pod, whose log holds the raw output; absent before kube-apiserver made one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pod: Option<String>,
    /// Where it is.
    pub state: JobState,
    /// When the Job was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// When it succeeded or failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// The Job of an earlier component it waits for before its first release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<String>,
    /// The Job removes the component: after upgrading the components it added to, it removes
    /// its releases.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removes: bool,
    /// Its releases, in order.
    pub releases: Vec<JobRelease>,
    /// How it ended, once its Pod wrote a termination message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<JobOutcome>,
}

/// Why a Job could not be read as a component Job.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    /// The Job's container has no [`Spec`] in `args[0]`.
    #[error("Job {0} names no component spec in its arguments")]
    NoSpec(String),
    /// `args[0]` is not a [`Spec`].
    #[error("the spec of Job {job} does not read: {error}")]
    Spec {
        /// The Job.
        job: String,
        /// Why.
        error: serde_json::Error,
    },
}

/// How far `job` has come, from its Pod `pod` and that Pod's `log`.
///
/// # Errors
///
/// The Job does not carry a [`Spec`].
pub fn progress(job: &Job, pod: Option<&Pod>, log: Option<&str>) -> Result<ComponentJob, JobError> {
    let name = job.metadata.name.clone().unwrap_or_default();
    let argument = job
        .spec
        .as_ref()
        .and_then(|s| s.template.spec.as_ref())
        .and_then(|s| s.containers.first())
        .and_then(|c| c.args.as_ref())
        .and_then(|a| a.first())
        .ok_or_else(|| JobError::NoSpec(name.clone()))?;
    let spec: Spec = serde_json::from_str(argument).map_err(|error| JobError::Spec {
        job: name.clone(),
        error,
    })?;
    let (state, finished_at) = state_of(job);
    let removes_component = spec.action == Action::Remove;
    let installs = spec.releases.iter().map(|r| release_of(r, false));
    let removes = spec.remove.iter().map(|r| release_of(r, true));
    let mut releases: Vec<JobRelease> = installs.chain(removes).collect();
    let mut blocked_by = None;
    for event in log
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
    {
        if let Event::Blocked { job, .. } = event {
            blocked_by = Some(job);
        } else {
            if matches!(event, Event::Started { .. }) {
                blocked_by = None;
            }
            apply(&mut releases, event);
        }
    }
    let outcome = pod.and_then(outcome_of);
    match &outcome {
        Some(JobOutcome::Failed {
            release,
            step,
            message,
        }) => {
            if let Some(step) = reach(&mut releases, release, *step) {
                step.state = JobStepState::Failed;
                step.error.get_or_insert_with(|| message.clone());
            }
        }
        Some(JobOutcome::Conflicts { release, step, .. }) => {
            if let Some(step) = reach(&mut releases, release, *step) {
                step.state = JobStepState::Failed;
            }
        }
        Some(JobOutcome::Blocked { job, .. }) => blocked_by = Some(job.clone()),
        Some(JobOutcome::Done) | None => {}
    }
    if state == JobState::Succeeded {
        for step in releases.iter_mut().flat_map(|r| &mut r.steps) {
            step.state = JobStepState::Done;
        }
    }
    Ok(ComponentJob {
        component: spec.component,
        name,
        catalog_version: spec.catalog_version,
        pod: pod.and_then(|p| p.metadata.name.clone()),
        state,
        created_at: job.metadata.creation_timestamp.as_ref().map(|t| t.0),
        finished_at,
        blocked_by,
        removes: removes_component,
        releases,
        outcome,
    })
}

/// The [`Outcome`] the Pod's `job` container wrote to its termination message.
fn outcome_of(pod: &Pod) -> Option<JobOutcome> {
    let status = pod
        .status
        .as_ref()?
        .container_statuses
        .as_ref()?
        .iter()
        .find(|c| c.name == "job")?;
    let message = status
        .state
        .as_ref()?
        .terminated
        .as_ref()?
        .message
        .as_deref()?;
    serde_json::from_str::<Outcome>(message)
        .ok()
        .map(Into::into)
}

/// The Job's state and when it reached it, from its `Complete` and `Failed` conditions.
#[must_use]
pub fn state_of(job: &Job) -> (JobState, Option<Timestamp>) {
    let conditions = job
        .status
        .as_ref()
        .and_then(|s| s.conditions.as_deref())
        .unwrap_or_default();
    conditions
        .iter()
        .filter(|c| c.status == "True")
        .find_map(|c| {
            let state = match c.type_.as_str() {
                "Complete" => JobState::Succeeded,
                "Failed" => JobState::Failed,
                _ => return None,
            };
            Some((state, c.last_transition_time.as_ref().map(|t| t.0)))
        })
        .unwrap_or((JobState::Running, None))
}

fn release_of(spec: &ReleaseSpec, removes: bool) -> JobRelease {
    let kind = match spec {
        ReleaseSpec::Helm(_) => JobReleaseKind::Helm,
        ReleaseSpec::Inline(_) => JobReleaseKind::Inline,
        ReleaseSpec::Manifest(_) => JobReleaseKind::Manifest,
    };
    JobRelease {
        name: spec.name().to_owned(),
        kind,
        namespace: spec.namespace().to_owned(),
        removes,
        steps: if removes {
            spec.removal_steps()
        } else {
            spec.steps()
        }
        .iter()
        .map(|&step| JobStep {
            step: step.into(),
            state: JobStepState::Pending,
            started_at: None,
            finished_at: None,
            error: None,
            output: Vec::new(),
        })
        .collect(),
        objects: Vec::new(),
    }
}

fn object_of(object: ObjectRef) -> JobObject {
    JobObject {
        api_version: object.api_version,
        kind: object.kind,
        namespace: object.namespace,
        name: object.name,
        waiting: None,
    }
}

fn time(text: &str) -> Option<Timestamp> {
    text.parse().ok()
}

/// The step `step` of release `release`, after marking every step before it done.
fn reach<'a>(
    releases: &'a mut [JobRelease],
    release: &str,
    step: impl Into<JobStepName>,
) -> Option<&'a mut JobStep> {
    let step = step.into();
    let (r, s) = releases.iter().enumerate().find_map(|(r, each)| {
        let s = each.steps.iter().position(|at| at.step == step);
        (each.name == release).then_some(r).zip(s)
    })?;
    let (before, rest) = releases.split_at_mut(r);
    let (current, after) = rest.first_mut()?.steps.split_at_mut(s);
    for earlier in before
        .iter_mut()
        .flat_map(|each| &mut each.steps)
        .chain(current)
    {
        earlier.state = JobStepState::Done;
    }
    after.first_mut()
}

fn apply(releases: &mut [JobRelease], event: Event) {
    match event {
        Event::Started {
            release,
            step,
            time: at,
        } => {
            if let Some(step) = reach(releases, &release, step) {
                step.state = JobStepState::Running;
                step.started_at = time(&at);
            }
        }
        Event::Done {
            release,
            step,
            time: at,
        } => {
            if let Some(step) = reach(releases, &release, step) {
                step.state = JobStepState::Done;
                step.finished_at = time(&at);
            }
            if let Some(release) = releases.iter_mut().find(|r| r.name == release) {
                for object in &mut release.objects {
                    object.waiting = None;
                }
            }
        }
        Event::Error {
            release,
            step,
            time: at,
            message,
        } => {
            if let Some(step) = reach(releases, &release, step) {
                step.state = JobStepState::Failed;
                step.finished_at = time(&at);
                step.error = Some(message);
            }
        }
        Event::Message {
            release,
            step,
            message,
        } => {
            if let Some(step) = reach(releases, &release, step) {
                if step.state == JobStepState::Pending {
                    step.state = JobStepState::Running;
                }
                if step.output.len() == MAX_LINES {
                    step.output.remove(0);
                }
                step.output.push(message);
            }
        }
        Event::Objects { release, objects } => {
            if let Some(release) = releases.iter_mut().find(|r| r.name == release) {
                release.objects = objects.into_iter().map(object_of).collect();
            }
        }
        Event::Waiting {
            release,
            object,
            message,
        } => {
            if let Some(release) = releases.iter_mut().find(|r| r.name == release) {
                let found = release.objects.iter_mut().find(|o| {
                    o.kind == object.kind
                        && o.namespace == object.namespace
                        && o.name == object.name
                });
                match found {
                    Some(found) => found.waiting = Some(message),
                    None => release.objects.push(JobObject {
                        waiting: Some(message),
                        ..object_of(object)
                    }),
                }
            }
        }
        Event::Blocked { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn job(conditions: &[(&str, &str)]) -> Job {
        job_of(
            &json!({
                "component": "cert-manager",
                "sourceDigest": "sha256:0",
                "catalogVersion": "v0.8.0", "action": "install",
                "releases": [
                    {"type": "helm", "component": "cert-manager", "name": "cert-manager", "releaseName": "cert-manager",
                     "namespace": "cert-manager", "chart": "oci://quay.io/jetstack/charts/cert-manager",
                     "version": "v1.19.1", "chartDigest": "sha256:1", "values": []},
                    {"type": "inline", "name": "issuers", "namespace": "cert-manager",
                     "file": "/values/issuers/objects.yaml"},
                ],
            }),
            conditions,
        )
    }

    fn job_of(spec: &serde_json::Value, conditions: &[(&str, &str)]) -> Job {
        serde_json::from_value(json!({
            "metadata": {"name": "component-cert-manager", "namespace": "zeabur-components",
                         "creationTimestamp": "2026-12-21T01:00:00Z"},
            "spec": {"template": {"spec": {"containers": [{"name": "job", "args": [spec.to_string()]}]}}},
            "status": {"conditions": conditions.iter().map(|(t, s)| json!({
                "type": t, "status": s, "lastTransitionTime": "2026-12-21T01:05:00Z"})).collect::<Vec<_>>()},
        }))
        .unwrap()
    }

    fn states(job: &ComponentJob) -> Vec<String> {
        job.releases
            .iter()
            .flat_map(|r| {
                r.steps
                    .iter()
                    .map(move |s| format!("{}/{:?}={:?}", r.name, s.step, s.state))
            })
            .collect()
    }

    #[test]
    fn every_step_is_pending_before_the_first_event() {
        let progress = progress(&job(&[]), None, None).unwrap();
        assert_eq!(progress.state, JobState::Running);
        assert!(
            progress
                .releases
                .iter()
                .flat_map(|r| &r.steps)
                .all(|s| s.state == JobStepState::Pending)
        );
        assert_eq!(
            progress.releases.iter().map(|r| r.kind).collect::<Vec<_>>(),
            [JobReleaseKind::Helm, JobReleaseKind::Inline]
        );
    }

    #[test]
    fn a_step_that_started_means_every_step_before_it_is_done() {
        // The log's first lines are gone: it starts in the inline release.
        let log = [
            r#"{"event":"objects","release":"issuers","objects":[{"apiVersion":"cert-manager.io/v1","kind":"ClusterIssuer","name":"letsencrypt"}]}"#,
            r#"{"event":"started","release":"issuers","step":"apply","time":"2026-12-21T01:03:00Z"}"#,
            "not an event",
        ]
        .join("\n");
        let progress = progress(&job(&[]), None, Some(&log)).unwrap();
        let states = states(&progress);
        assert!(
            states
                .iter()
                .filter(|s| s.starts_with("cert-manager/"))
                .all(|s| s.ends_with("=Done")),
            "{states:?}"
        );
        assert!(
            states.contains(&"issuers/Template=Done".to_owned()),
            "{states:?}"
        );
        assert!(
            states.contains(&"issuers/Apply=Running".to_owned()),
            "{states:?}"
        );
        assert!(
            states.contains(&"issuers/Wait=Pending".to_owned()),
            "{states:?}"
        );
        assert_eq!(progress.releases[1].objects[0].name, "letsencrypt");
    }

    #[test]
    fn waiting_objects_say_why_until_their_release_is_done() {
        let waiting = [
            r#"{"event":"objects","release":"cert-manager","objects":[{"apiVersion":"apps/v1","kind":"Deployment","namespace":"cert-manager","name":"cert-manager-webhook"}]}"#,
            r#"{"event":"started","release":"cert-manager","step":"wait","time":"2026-12-21T01:02:00Z"}"#,
            r#"{"event":"waiting","release":"cert-manager","object":{"apiVersion":"apps/v1","kind":"Deployment","namespace":"cert-manager","name":"cert-manager-webhook"},"message":"Pulling image"}"#,
        ];
        let progress_of =
            |lines: &[&str]| progress(&job(&[]), None, Some(&lines.join("\n"))).unwrap();
        let objects = &progress_of(&waiting).releases[0].objects;
        assert_eq!(objects[0].waiting.as_deref(), Some("Pulling image"));
        let done = [&waiting[..], &[r#"{"event":"done","release":"cert-manager","step":"wait","time":"2026-12-21T01:03:00Z"}"#]].concat();
        assert_eq!(progress_of(&done).releases[0].objects[0].waiting, None);
    }

    #[test]
    fn an_error_fails_its_step_with_the_reason() {
        let log = r#"{"event":"error","release":"cert-manager","step":"upgrade","time":"2026-12-21T01:02:00Z","message":"context deadline exceeded"}"#;
        let progress = progress(&job(&[("Failed", "True")]), None, Some(log)).unwrap();
        assert_eq!(progress.state, JobState::Failed);
        let upgrade = progress.releases[0]
            .steps
            .iter()
            .find(|s| s.step == JobStepName::Upgrade)
            .unwrap();
        assert_eq!(
            (upgrade.state, upgrade.error.as_deref()),
            (JobStepState::Failed, Some("context deadline exceeded"))
        );
    }

    #[test]
    fn a_complete_job_is_done_even_when_its_log_is_gone() {
        let progress = progress(&job(&[("Complete", "True")]), None, None).unwrap();
        assert_eq!(progress.state, JobState::Succeeded);
        assert!(
            progress
                .releases
                .iter()
                .flat_map(|r| &r.steps)
                .all(|s| s.state == JobStepState::Done)
        );
        assert!(progress.finished_at.is_some());
    }

    #[test]
    fn a_step_keeps_its_last_output_lines() {
        let log: Vec<String> = (0..MAX_LINES + 5)
            .map(|i| json!({"event": "message", "release": "cert-manager", "step": "upgrade", "message": format!("line {i}")}).to_string())
            .collect();
        let progress = progress(&job(&[]), None, Some(&log.join("\n"))).unwrap();
        let upgrade = progress.releases[0]
            .steps
            .iter()
            .find(|s| s.step == JobStepName::Upgrade)
            .unwrap();
        assert_eq!(upgrade.output.first().map(String::as_str), Some("line 5"));
        assert_eq!(
            upgrade.output.last().map(String::as_str),
            Some(format!("line {}", MAX_LINES + 4).as_str())
        );
    }

    fn ended(outcome: &serde_json::Value) -> Pod {
        serde_json::from_value(json!({
            "metadata": {"name": "component-cert-manager-x2k9p"},
            "status": {"containerStatuses": [{"name": "job", "ready": false, "restartCount": 0,
                "image": "job", "imageID": "",
                "state": {"terminated": {"exitCode": 1, "message": outcome.to_string()}}}]},
        }))
        .unwrap()
    }

    #[test]
    fn the_termination_message_fails_its_step_when_the_log_is_gone() {
        let pod = ended(
            &json!({"result": "failed", "release": "issuers", "step": "apply",
            "message": "the server could not find the requested resource"}),
        );
        let progress = progress(&job(&[("Failed", "True")]), Some(&pod), None).unwrap();
        let states = states(&progress);
        assert!(
            states.contains(&"cert-manager/Wait=Done".to_owned()),
            "{states:?}"
        );
        assert!(
            states.contains(&"issuers/Apply=Failed".to_owned()),
            "{states:?}"
        );
        assert_eq!(
            progress.releases[1].steps[1].error.as_deref(),
            Some("the server could not find the requested resource")
        );
    }

    #[test]
    fn a_removal_lists_the_releases_it_removes_after_those_it_upgrades() {
        let spec = json!({
            "component": "crowdsec", "sourceDigest": "sha256:0", "catalogVersion": "v0.8.0", "action": "remove",
            "releases": [{"type": "helm", "component": "traefik", "name": "traefik",
                "releaseName": "traefik", "namespace": "traefik", "chart": "oci://example.test/traefik",
                "version": "1.0.0", "chartDigest": "sha256:1", "values": []}],
            "remove": [
                {"type": "inline", "name": "bouncer", "namespace": "crowdsec",
                 "file": "/values/bouncer/objects.yaml"},
                {"type": "helm", "component": "crowdsec", "name": "crowdsec",
                 "releaseName": "crowdsec", "namespace": "crowdsec", "chart": "oci://example.test/crowdsec",
                 "version": "1.0.0", "chartDigest": "sha256:2", "values": []},
            ],
        });
        let log = json!({"event": "started", "release": "crowdsec", "step": "uninstall",
            "time": "2026-12-21T01:02:00Z"});
        let progress = progress(&job_of(&spec, &[]), None, Some(&log.to_string())).unwrap();
        let removed: Vec<bool> = progress.releases.iter().map(|r| r.removes).collect();
        assert_eq!(removed, [false, true, true]);
        assert!(progress.removes);
        let states = states(&progress);
        assert!(
            states.contains(&"traefik/Wait=Done".to_owned()),
            "{states:?}"
        );
        assert!(
            states.contains(&"bouncer/Prune=Done".to_owned()),
            "{states:?}"
        );
        assert!(
            states.contains(&"crowdsec/Uninstall=Running".to_owned()),
            "{states:?}"
        );
    }

    #[test]
    fn conflicts_name_each_field_and_its_manager() {
        let pod = ended(
            &json!({"result": "conflicts", "release": "cert-manager", "step": "upgrade",
            "conflicts": [{"object": {"apiVersion": "apps/v1", "kind": "Deployment",
                "namespace": "cert-manager", "name": "cert-manager"},
                "field": ".spec.replicas", "manager": "kubectl-edit"}]}),
        );
        let progress = progress(&job(&[("Failed", "True")]), Some(&pod), None).unwrap();
        let Some(JobOutcome::Conflicts { conflicts, .. }) = &progress.outcome else {
            panic!("{:?}", progress.outcome);
        };
        assert_eq!(
            (
                conflicts[0].object.as_ref().map(|o| o.name.as_str()),
                conflicts[0].field.as_str(),
                conflicts[0].manager.as_str()
            ),
            (Some("cert-manager"), ".spec.replicas", "kubectl-edit")
        );
        assert!(states(&progress).contains(&"cert-manager/Upgrade=Failed".to_owned()));
    }

    #[test]
    fn a_job_says_which_earlier_job_it_waits_for_until_its_first_step() {
        let blocked =
            json!({"event": "blocked", "job": "component-keda", "message": "the Job runs"});
        let started = json!({"event": "started", "release": "cert-manager", "step": "pull", "time": "2026-12-21T01:00:00Z"});
        let waiting = progress(&job(&[]), None, Some(&blocked.to_string())).unwrap();
        assert_eq!(waiting.blocked_by.as_deref(), Some("component-keda"));
        let log = format!("{blocked}\n{started}");
        let running = progress(&job(&[]), None, Some(&log)).unwrap();
        assert_eq!(running.blocked_by, None);
    }
}
