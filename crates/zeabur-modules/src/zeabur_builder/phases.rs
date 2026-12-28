//! A run's four phases: fetch, plan, build and push.
//!
//! A run's pod fetches the source in the init container `fetch`, plans in the init container
//! `plan` (absent when the builder needs no plan) and builds and pushes in the container `build`.
//! While the pod is there, its container states say where the run is, and the containers' logs
//! hold each phase's output. When the run finishes, its status keeps the time per phase
//! (`phaseDurations`), its last steps and the step that failed ([`BuildRunStatus`]).
//!
//! The build container prints one JSON object per line ([`ProgressEvent`]): `started`, `cached`,
//! `done`, `error` and `log` events of a step, which `vertex` numbers in the order the steps first
//! appear over the whole build. Every step event carries the step's name, so the last lines of a
//! log still name their steps, and the steps before them are counted from the first number.
//! `BuildKit` pushes the image in its `exporting …` steps, which make the push phase.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
pub use zeabur_builder_api::build_run::BuildRun;
use zeabur_builder_api::build_run::{BuildRunStatus, Phase, PlanSource, Reason, Step, StepState};
use zeabur_builder_api::progress::ProgressEvent;

/// The init container that fetches the source.
pub const FETCH_CONTAINER: &str = "fetch";

/// The init container that plans the build.
pub const PLAN_CONTAINER: &str = "plan";

/// The container that builds and pushes the image and prints the step events.
pub const BUILD_CONTAINER: &str = "build";

/// The most output lines kept for a step or a phase: its last ones.
pub const MAX_LINES: usize = 200;

/// A phase of a run, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhaseName {
    /// Clone the commit, or download the uploaded folder.
    Fetch,
    /// Find out how to build it.
    Plan,
    /// Build the image.
    Build,
    /// Push the image to the registry.
    Push,
}

impl PhaseName {
    const ALL: [Self; 4] = [Self::Fetch, Self::Plan, Self::Build, Self::Push];

    /// Its key in `status.phaseDurations`.
    const fn key(self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Plan => "plan",
            Self::Build => "build",
            Self::Push => "push",
        }
    }
}

/// Where a phase got to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PhaseState {
    /// Not started.
    Waiting,
    /// Under way.
    Running,
    /// Finished.
    Succeeded,
    /// Failed: the run stopped here.
    Failed,
    /// Not needed (a builder without a plan), or not reached by a cancelled run.
    Skipped,
}

/// Where a step got to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum BuildStepState {
    /// Started, and not reported finished.
    Running,
    /// Finished, or answered from the cache.
    Succeeded,
    /// Finished with an error.
    Failed,
    /// A state this version of Zeabur does not know.
    Unknown,
}

/// One `BuildKit` step of the build or push phase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuildStep {
    /// Such as `[2/3] RUN npm ci`.
    pub name: String,
    /// Where it got to.
    pub state: BuildStepState,
    /// It came from the cache.
    pub cached: bool,
    /// When it started.
    pub started_at: Option<Timestamp>,
    /// How long it took, once it finished.
    pub seconds: Option<f64>,
    /// Its error.
    pub message: Option<String>,
    /// Its last output lines, at most [`MAX_LINES`]; none when read from the run's status.
    pub lines: Vec<String>,
    /// How many earlier output lines `lines` leaves out.
    pub omitted_lines: u32,
}

impl BuildStep {
    const fn new(name: String) -> Self {
        Self {
            name,
            state: BuildStepState::Running,
            cached: false,
            started_at: None,
            seconds: None,
            message: None,
            lines: Vec::new(),
            omitted_lines: 0,
        }
    }
}

/// One phase of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuildPhase {
    /// Which.
    pub name: PhaseName,
    /// Where it got to.
    pub state: PhaseState,
    /// How long it took, once it finished.
    pub seconds: Option<f64>,
    /// Why it failed, when none of its steps says.
    pub message: Option<String>,
    /// The last output lines of its container (fetch and plan), at most [`MAX_LINES`].
    pub lines: Vec<String>,
    /// How many earlier output lines `lines` leaves out.
    pub omitted_lines: u32,
    /// Its steps (build and push): from the build container's log while the pod is there, else
    /// the last ones `status.steps` keeps, without output.
    pub steps: Vec<BuildStep>,
    /// How many earlier steps `steps` leaves out.
    pub omitted_steps: u32,
}

impl BuildPhase {
    /// The phase without its output and steps, for a list of runs.
    #[must_use]
    pub fn summary(self) -> Self {
        Self {
            lines: Vec::new(),
            omitted_lines: 0,
            steps: Vec::new(),
            omitted_steps: 0,
            ..self
        }
    }
}

/// The logs of a run's pod's containers, when they could be read.
#[derive(Debug, Clone, Copy, Default)]
pub struct Logs<'a> {
    /// The `fetch` container's.
    pub fetch: Option<&'a str>,
    /// The `plan` container's.
    pub plan: Option<&'a str>,
    /// The `build` container's.
    pub build: Option<&'a str>,
}

/// Steps, and how many earlier ones they leave out.
type Steps = (Vec<BuildStep>, u32);

/// What the build container's log tells: its steps, and buildctl's own lines outside any step.
#[derive(Debug, Default)]
struct BuildLog {
    steps: Steps,
    lines: Vec<String>,
    omitted_lines: u32,
}

fn keep_last(lines: &mut Vec<String>, line: String) -> bool {
    let full = lines.len() >= MAX_LINES;
    if full {
        lines.remove(0);
    }
    lines.push(line);
    full
}

impl BuildLog {
    fn note(&mut self, text: Option<String>) {
        if let Some(text) = text.filter(|t| !t.trim().is_empty())
            && keep_last(&mut self.lines, text)
        {
            self.omitted_lines = self.omitted_lines.saturating_add(1);
        }
    }
}

fn log_step(steps: &mut BTreeMap<usize, BuildStep>, vertex: usize, name: String) -> &mut BuildStep {
    let step = steps
        .entry(vertex)
        .or_insert_with(|| BuildStep::new(String::new()));
    if !name.is_empty() {
        step.name = name;
    }
    step
}

/// A truncated or future record may not have a schema in this version of Builder.
/// Retry missing names and streams, then keep only the step identity or buildctl note.
#[expect(
    clippy::disallowed_types,
    reason = "only for lines rejected by the shared ProgressEvent schema"
)]
fn recover_line(
    line: &str,
    steps: &mut BTreeMap<usize, BuildStep>,
    out: &mut BuildLog,
) -> Option<ProgressEvent> {
    use serde_json::Value;

    let Ok(Value::Object(mut fields)) = serde_json::from_str(line) else {
        out.note(Some(line.to_owned()));
        return None;
    };
    if !fields.get("event").is_some_and(Value::is_string) {
        out.note(Some(line.to_owned()));
        return None;
    }
    let Some(id) = fields.get("vertex").filter(|id| !id.is_null()) else {
        let note = fields
            .get("text")
            .and_then(Value::as_str)
            .or_else(|| fields.get("message").and_then(Value::as_str));
        out.note(note.map(str::to_owned));
        return None;
    };
    let Some(vertex) = id.as_u64().and_then(|v| usize::try_from(v).ok()) else {
        out.note(Some(line.to_owned()));
        return None;
    };
    fields.entry("name").or_insert_with(|| "".into());
    fields.entry("stream").or_insert_with(|| "".into());
    let name = fields
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Ok(event) = serde_json::from_value(Value::Object(fields)) {
        return Some(event);
    }
    if let Some(name) = name {
        log_step(steps, vertex, name);
    } else {
        out.note(Some(line.to_owned()));
    }
    None
}

/// The steps the build container's log tells, plus messages outside any step.
fn from_log(log: &str) -> BuildLog {
    let mut steps = BTreeMap::new();
    let mut out = BuildLog::default();
    for line in log.lines() {
        let event = serde_json::from_str::<ProgressEvent>(line)
            .ok()
            .or_else(|| recover_line(line, &mut steps, &mut out));
        match event {
            Some(ProgressEvent::Started { vertex, name, time }) => {
                log_step(&mut steps, vertex, name).started_at = time.parse().ok();
            }
            Some(ProgressEvent::Cached { vertex, name }) => {
                let step = log_step(&mut steps, vertex, name);
                step.state = BuildStepState::Succeeded;
                step.cached = true;
            }
            Some(ProgressEvent::Done {
                vertex,
                name,
                seconds,
            }) => {
                let step = log_step(&mut steps, vertex, name);
                step.state = BuildStepState::Succeeded;
                step.seconds = seconds;
            }
            Some(ProgressEvent::Error {
                vertex,
                name,
                seconds,
                message,
            }) => {
                let step = log_step(&mut steps, vertex, name);
                step.state = BuildStepState::Failed;
                step.seconds = seconds;
                step.message = Some(message);
            }
            Some(ProgressEvent::Log {
                vertex, name, text, ..
            }) => {
                let step = log_step(&mut steps, vertex, name);
                if keep_last(&mut step.lines, text) {
                    step.omitted_lines = step.omitted_lines.saturating_add(1);
                }
            }
            Some(ProgressEvent::Message { text }) => out.note(Some(text)),
            _ => {}
        }
    }
    let omitted = steps.keys().next().map_or(0, |first| {
        u32::try_from(first.saturating_sub(1)).unwrap_or(u32::MAX)
    });
    out.steps = (steps.into_values().collect(), omitted);
    out
}

/// Whether `step` is the init container's step `fetch` or `plan`, which a run that stopped there
/// records.
fn init_step(step: &Step) -> bool {
    step.name == FETCH_CONTAINER || step.name == PLAN_CONTAINER
}

fn status_step(step: &Step) -> BuildStep {
    BuildStep {
        state: match step.state {
            StepState::Running => BuildStepState::Running,
            StepState::Succeeded => BuildStepState::Succeeded,
            StepState::Failed => BuildStepState::Failed,
            StepState::Unknown => BuildStepState::Unknown,
        },
        cached: step.cached,
        started_at: step.start_time,
        seconds: step_seconds(step),
        message: Some(step.message.clone()).filter(|m| !m.is_empty()),
        ..BuildStep::new(step.name.clone())
    }
}

fn step_seconds(step: &Step) -> Option<f64> {
    step.start_time
        .zip(step.completion_time)
        .map(|(start, end)| end.duration_since(start).as_secs_f64())
}

/// The build steps recorded when the run finished.
fn from_status(status: &BuildRunStatus) -> Steps {
    let steps = status
        .steps
        .iter()
        .filter(|s| !init_step(s))
        .map(status_step)
        .collect();
    let omitted = status
        .omitted_steps
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or_default();
    (steps, omitted)
}

/// The last [`MAX_LINES`] lines of `log`, and how many it leaves out.
fn tail(log: Option<&str>) -> (Vec<String>, u32) {
    let lines: Vec<&str> = log.unwrap_or_default().lines().collect();
    let skip = lines.len().saturating_sub(MAX_LINES);
    (
        lines.iter().skip(skip).map(|&l| l.to_owned()).collect(),
        u32::try_from(skip).unwrap_or(u32::MAX),
    )
}

/// Whether `BuildKit`'s step `name` pushes: `exporting to image`, `exporting cache …`.
fn pushes(name: &str) -> bool {
    name.starts_with("exporting ") || name.starts_with("pushing ")
}

/// What a container's state says about its phase.
#[derive(Debug, Clone, Copy)]
struct Observed {
    state: PhaseState,
    seconds: Option<f64>,
}

/// The state of the container `name` of `pod`.
fn observed(pod: Option<&Pod>, name: &str) -> Option<Observed> {
    let status = pod?.status.as_ref()?;
    let state = status
        .init_container_statuses
        .iter()
        .flatten()
        .chain(status.container_statuses.iter().flatten())
        .find(|s| s.name == name)?
        .state
        .as_ref()?;
    if let Some(ended) = &state.terminated {
        return Some(Observed {
            state: if ended.exit_code == 0 {
                PhaseState::Succeeded
            } else {
                PhaseState::Failed
            },
            seconds: ended
                .started_at
                .as_ref()
                .zip(ended.finished_at.as_ref())
                .map(|(start, end)| end.0.duration_since(start.0).as_secs_f64()),
        });
    }
    Some(Observed {
        state: if state.running.is_some() {
            PhaseState::Running
        } else {
            PhaseState::Waiting
        },
        seconds: None,
    })
}

/// Whether `pod` has the container `name`.
fn has_container(pod: &Pod, name: &str) -> bool {
    pod.spec.as_ref().is_some_and(|spec| {
        spec.init_containers
            .iter()
            .flatten()
            .chain(&spec.containers)
            .any(|c| c.name == name)
    })
}

/// `status.phaseDurations[phase]`, written as `82.0s`.
fn duration(status: &BuildRunStatus, phase: PhaseName) -> Option<f64> {
    status
        .phase_durations
        .get(phase.key())?
        .strip_suffix('s')?
        .parse()
        .ok()
}

fn failed_steps(steps: &[BuildStep]) -> bool {
    steps.iter().any(|s| s.state == BuildStepState::Failed)
}

fn sum_seconds(steps: &[BuildStep]) -> Option<f64> {
    steps.iter().filter_map(|s| s.seconds).reduce(|a, b| a + b)
}

/// What a run knows about its phases, before they are told apart.
struct Facts<'a> {
    status: &'a BuildRunStatus,
    pod: Option<&'a Pod>,
    no_plan: bool,
    build: Vec<BuildStep>,
    push: Vec<BuildStep>,
}

impl Facts<'_> {
    fn observed(&self, phase: PhaseName) -> Option<Observed> {
        match phase {
            PhaseName::Fetch => observed(self.pod, FETCH_CONTAINER),
            PhaseName::Plan => observed(self.pod, PLAN_CONTAINER),
            PhaseName::Build | PhaseName::Push => observed(self.pod, BUILD_CONTAINER),
        }
    }

    /// Use the recorded failure before inferring one from the pod or log.
    fn failed_in(&self) -> Option<PhaseName> {
        if self.status.phase != Some(Phase::Failed) {
            return None;
        }
        if self.status.reason == Some(Reason::SourceFailed) {
            return Some(PhaseName::Fetch);
        }
        if self.status.reason == Some(Reason::PlanFailed) {
            return Some(PhaseName::Plan);
        }
        if let Some(step) = &self.status.failed_step {
            return Some(match step.name.as_str() {
                FETCH_CONTAINER => PhaseName::Fetch,
                PLAN_CONTAINER => PhaseName::Plan,
                name if pushes(name) => PhaseName::Push,
                _ => PhaseName::Build,
            });
        }
        let unfinished = |phase| {
            self.observed(phase)
                .is_some_and(|o| o.state != PhaseState::Succeeded)
        };
        Some(if unfinished(PhaseName::Fetch) {
            PhaseName::Fetch
        } else if !self.no_plan && unfinished(PhaseName::Plan) {
            PhaseName::Plan
        } else if failed_steps(&self.push) && !failed_steps(&self.build) {
            PhaseName::Push
        } else {
            PhaseName::Build
        })
    }

    /// Where `phase` of a run under way is.
    fn live(&self, phase: PhaseName) -> PhaseState {
        let by_container = self.observed(phase).map(|o| o.state);
        let run = self.status.phase;
        let pushing = !self.push.is_empty();
        match phase {
            PhaseName::Fetch => by_container.unwrap_or_else(|| {
                if run == Some(Phase::Planning) {
                    PhaseState::Running
                } else if run == Some(Phase::Building) {
                    PhaseState::Succeeded
                } else {
                    PhaseState::Waiting
                }
            }),
            PhaseName::Plan if self.no_plan => PhaseState::Skipped,
            PhaseName::Plan => by_container.unwrap_or_else(|| {
                if run == Some(Phase::Building) {
                    PhaseState::Succeeded
                } else {
                    PhaseState::Waiting
                }
            }),
            PhaseName::Build if pushing => PhaseState::Succeeded,
            PhaseName::Build => by_container.unwrap_or_else(|| {
                if run == Some(Phase::Building) {
                    PhaseState::Running
                } else {
                    PhaseState::Waiting
                }
            }),
            PhaseName::Push if pushing => by_container
                .filter(|s| *s == PhaseState::Failed)
                .unwrap_or(PhaseState::Running),
            PhaseName::Push => PhaseState::Waiting,
        }
    }

    /// Where `phase` of a finished run ended.
    fn ended(&self, phase: PhaseName, failed: Option<PhaseName>) -> PhaseState {
        if self.status.reason == Some(Reason::BuildkitdNotStarted) {
            return PhaseState::Waiting;
        }
        if phase == PhaseName::Plan && self.no_plan {
            return PhaseState::Skipped;
        }
        if let Some(at) = failed {
            return match phase.cmp(&at) {
                Ordering::Less => PhaseState::Succeeded,
                Ordering::Equal => PhaseState::Failed,
                Ordering::Greater => PhaseState::Waiting,
            };
        }
        // A cancelled run: what finished before it.
        let finished = self.status.phase == Some(Phase::Succeeded)
            || duration(self.status, phase).is_some()
            || self
                .observed(phase)
                .is_some_and(|o| o.state == PhaseState::Succeeded);
        if finished {
            PhaseState::Succeeded
        } else {
            PhaseState::Skipped
        }
    }

    /// How long a finished `phase` took.
    fn seconds(&self, phase: PhaseName) -> Option<f64> {
        let push = duration(self.status, PhaseName::Push).or_else(|| sum_seconds(&self.push));
        let failed_init = || {
            self.status
                .failed_step
                .as_ref()
                .filter(|s| s.name == phase.key())
                .and_then(step_seconds)
        };
        let container = || self.observed(phase).and_then(|o| o.seconds);
        match phase {
            PhaseName::Fetch | PhaseName::Plan => duration(self.status, phase)
                .or_else(failed_init)
                .or_else(container),
            // Before Zeabur Builder times the push, the build's time includes it.
            PhaseName::Build => duration(self.status, phase).or_else(container).map(|all| {
                if self.status.phase_durations.contains_key("push") {
                    all
                } else {
                    (all - push.unwrap_or_default()).max(0.0)
                }
            }),
            PhaseName::Push => push,
        }
    }
}

/// The four phases of `run`, from its status, its pod's container states and the logs read.
/// Without a build log the steps are the ones `status.steps` keeps.
#[must_use]
pub fn phases(run: &BuildRun, pod: Option<&Pod>, logs: Logs<'_>) -> Vec<BuildPhase> {
    let empty = BuildRunStatus::default();
    let status = run.status.as_ref().unwrap_or(&empty);
    let BuildLog {
        steps: logged,
        lines: build_lines,
        omitted_lines: build_omitted,
    } = logs.build.map_or_default(from_log);
    let (mut steps, omitted_steps) = Some(logged)
        .filter(|(steps, _)| !steps.is_empty())
        .unwrap_or_else(|| from_status(status));
    // The log tail may end before the recorded failure.
    if let Some(failed) = status.failed_step.as_ref().filter(|s| !init_step(s)) {
        if let Some(step) = steps.iter_mut().rev().find(|s| s.name == failed.name) {
            step.state = BuildStepState::Failed;
            if step.message.is_none() && !failed.message.is_empty() {
                step.message = Some(failed.message.clone());
            }
        } else {
            steps.push(status_step(failed));
        }
    }
    // A failed step's message says what went wrong; else buildctl's own lines are the clue.
    let step_failed = steps.iter().any(|s| s.state == BuildStepState::Failed);
    let build_lines = if step_failed {
        (Vec::new(), 0)
    } else {
        (build_lines, build_omitted)
    };
    let (push, build): (Vec<_>, Vec<_>) = steps.into_iter().partition(|s| pushes(&s.name));
    let facts = Facts {
        status,
        pod,
        no_plan: status.plan_source == Some(PlanSource::None)
            || pod.is_some_and(|p| !has_container(p, PLAN_CONTAINER)),
        build,
        push,
    };
    let finished = matches!(
        status.phase,
        Some(Phase::Succeeded | Phase::Failed | Phase::Cancelled)
    );
    let failed = facts.failed_in();
    PhaseName::ALL
        .into_iter()
        .map(|name| {
            let state = if finished {
                facts.ended(name, failed)
            } else {
                facts.live(name)
            };
            let done = matches!(state, PhaseState::Succeeded | PhaseState::Failed);
            let (lines, omitted_lines) = match name {
                PhaseName::Fetch => tail(logs.fetch),
                PhaseName::Plan => tail(logs.plan),
                PhaseName::Build => build_lines.clone(),
                PhaseName::Push => (Vec::new(), 0),
            };
            let steps = match name {
                PhaseName::Build => facts.build.clone(),
                PhaseName::Push => facts.push.clone(),
                PhaseName::Fetch | PhaseName::Plan => Vec::new(),
            };
            let message = status
                .message
                .clone()
                .filter(|_| state == PhaseState::Failed)
                .filter(|_| !steps.iter().any(|s| s.message.is_some()));
            BuildPhase {
                name,
                state,
                seconds: if done { facts.seconds(name) } else { None },
                message,
                lines,
                omitted_lines,
                omitted_steps: if name == PhaseName::Build {
                    omitted_steps
                } else {
                    0
                },
                steps,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn run(status: &Value) -> BuildRun {
        serde_json::from_value(json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
            "metadata": {"name": "web-1"},
            "spec": {"buildRef": "web", "revision": "abc"},
            "status": status,
        }))
        .unwrap()
    }

    fn pod(init: &Value, build: &Value) -> Pod {
        serde_json::from_value(json!({
            "metadata": {"name": "web-1-x"},
            "spec": {
                "initContainers": [{"name": "fetch"}, {"name": "plan"}],
                "containers": [{"name": "build"}],
            },
            "status": {
                "initContainerStatuses": init,
                "containerStatuses": [{"name": "build", "ready": false, "restartCount": 0,
                    "image": "", "imageID": "", "state": build}],
            },
        }))
        .unwrap()
    }

    fn ended(name: &str, code: i32, from: &str, to: &str) -> Value {
        json!({"name": name, "ready": false, "restartCount": 0, "image": "", "imageID": "",
            "state": {"terminated": {"exitCode": code,
                "startedAt": format!("2026-10-22T00:00:{from}Z"),
                "finishedAt": format!("2026-10-22T00:00:{to}Z")}}})
    }

    fn states(phases: &[BuildPhase]) -> Vec<(PhaseName, PhaseState)> {
        phases.iter().map(|p| (p.name, p.state)).collect()
    }

    fn get(phases: &[BuildPhase], name: PhaseName) -> &BuildPhase {
        phases.iter().find(|p| p.name == name).unwrap()
    }

    fn log(events: &[Value]) -> String {
        events
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn phases_wait_until_buildkitd_starts() {
        let run = run(&json!({"phase":"Failed","reason":"BuildkitdNotStarted"}));
        let read = phases(&run, None, Logs::default());
        assert_eq!(get(&read, PhaseName::Fetch).state, PhaseState::Waiting);
        assert_eq!(get(&read, PhaseName::Plan).state, PhaseState::Waiting);
        assert_eq!(get(&read, PhaseName::Build).state, PhaseState::Waiting);
    }

    #[test]
    fn a_partial_log_keeps_the_recorded_push_failure() {
        let run = run(&json!({"phase":"Failed","reason":"BuildFailed",
            "failedStep":{"name":"exporting to image","state":"Failed","message":"push denied"}}));
        let text = log(&[json!({"event":"done","vertex":4,"name":"RUN make","seconds":1.0})]);
        let detail = phases(
            &run,
            None,
            Logs {
                build: Some(&text),
                ..Logs::default()
            },
        );
        assert_eq!(
            states(&detail),
            states(&phases(&run, None, Logs::default()))
        );
        assert_eq!(
            get(&detail, PhaseName::Push).steps[0].message.as_deref(),
            Some("push denied")
        );
        assert_eq!(get(&detail, PhaseName::Build).steps[0].name, "RUN make");
    }

    #[test]
    fn a_run_that_failed_in_fetch_shows_git_and_stops_there() {
        let failed = json!({"name": "fetch", "state": "Failed",
            "startTime": "2026-10-22T00:00:00Z", "completionTime": "2026-10-22T00:00:02Z",
            "message": "fatal: couldn't find remote ref"});
        let run = run(&json!({"phase": "Failed", "reason": "SourceFailed",
            "message": "fatal: couldn't find remote ref main",
            "steps": [failed], "failedStep": failed}));
        let fetch_log = "fatal: couldn't find remote ref main";
        let read = phases(
            &run,
            None,
            Logs {
                fetch: Some(fetch_log),
                ..Logs::default()
            },
        );
        assert_eq!(
            states(&read),
            [
                (PhaseName::Fetch, PhaseState::Failed),
                (PhaseName::Plan, PhaseState::Waiting),
                (PhaseName::Build, PhaseState::Waiting),
                (PhaseName::Push, PhaseState::Waiting),
            ]
        );
        let fetch = get(&read, PhaseName::Fetch);
        assert_eq!(fetch.seconds, Some(2.0));
        assert_eq!(fetch.lines, [fetch_log]);
        assert_eq!(
            fetch.message.as_deref(),
            Some("fatal: couldn't find remote ref main")
        );
        assert_eq!(get(&read, PhaseName::Build).steps, []);
    }

    #[test]
    fn a_run_that_failed_in_plan_keeps_the_planner_output_and_the_fetch_time() {
        let run = run(&json!({"phase": "Failed", "reason": "PlanFailed",
            "message": "No app found in site.",
            "failedStep": {"name": "plan", "state": "Failed", "message": "No app found"}}));
        let pod = pod(
            &json!([ended("fetch", 0, "00", "03"), ended("plan", 2, "03", "05")]),
            &json!({"waiting": {"reason": "PodInitializing"}}),
        );
        let read = phases(
            &run,
            Some(&pod),
            Logs {
                plan: Some("Detected Node\nno start command"),
                ..Logs::default()
            },
        );
        assert_eq!(
            states(&read),
            [
                (PhaseName::Fetch, PhaseState::Succeeded),
                (PhaseName::Plan, PhaseState::Failed),
                (PhaseName::Build, PhaseState::Waiting),
                (PhaseName::Push, PhaseState::Waiting),
            ]
        );
        assert_eq!(get(&read, PhaseName::Fetch).seconds, Some(3.0));
        let plan = get(&read, PhaseName::Plan);
        assert_eq!(plan.seconds, Some(2.0));
        assert_eq!(plan.lines, ["Detected Node", "no start command"]);
        assert_eq!(plan.message.as_deref(), Some("No app found in site."));
    }

    #[test]
    fn a_run_that_failed_in_build_points_at_the_failed_step() {
        let run = run(&json!({"phase": "Failed", "reason": "BuildFailed",
            "message": "[2/3] RUN npm ci: exit code: 1",
            "phaseDurations": {"fetch": "2.0s", "plan": "1.0s", "build": "8.5s"}}));
        let build_log = log(&[
            json!({"vertex": 1, "name": "[1/3] FROM node", "event": "cached"}),
            json!({"vertex": 2, "name": "[2/3] RUN npm ci", "event": "started", "time": "2026-10-22T00:00:01Z"}),
            json!({"vertex": 2, "name": "[2/3] RUN npm ci", "event": "log", "text": "npm error ERESOLVE"}),
            json!({"vertex": 2, "name": "[2/3] RUN npm ci", "event": "error", "seconds": 8.0, "message": "exit code: 1"}),
            json!({"event": "message", "text": "error: failed to solve: exit code: 1"}),
        ]);
        let read = phases(
            &run,
            None,
            Logs {
                build: Some(&build_log),
                ..Logs::default()
            },
        );
        assert_eq!(
            states(&read),
            [
                (PhaseName::Fetch, PhaseState::Succeeded),
                (PhaseName::Plan, PhaseState::Succeeded),
                (PhaseName::Build, PhaseState::Failed),
                (PhaseName::Push, PhaseState::Waiting),
            ]
        );
        let build = get(&read, PhaseName::Build);
        assert_eq!(build.seconds, Some(8.5));
        assert_eq!(build.message, None, "the failed step says why");
        assert_eq!(
            build.lines,
            Vec::<String>::new(),
            "so buildctl's own lines would repeat it"
        );
        let npm = build
            .steps
            .iter()
            .find(|s| s.state == BuildStepState::Failed)
            .unwrap();
        assert_eq!(npm.name, "[2/3] RUN npm ci");
        assert_eq!(npm.lines, ["npm error ERESOLVE"]);
        assert_eq!(npm.message.as_deref(), Some("exit code: 1"));
    }

    #[test]
    fn a_build_that_failed_outside_any_step_keeps_buildctls_lines() {
        let run = run(&json!({"phase": "Failed", "reason": "BuildFailed",
            "phaseDurations": {"fetch": "2.0s", "plan": "1.0s", "build": "0.5s"}}));
        let build_log = [
            json!({"event": "message", "text": "error: listing workers: connection refused"})
                .to_string(),
            "buildctl: exit status 1".to_owned(),
        ]
        .join("\n");
        let read = phases(
            &run,
            None,
            Logs {
                build: Some(&build_log),
                ..Logs::default()
            },
        );
        let build = get(&read, PhaseName::Build);
        assert_eq!(build.state, PhaseState::Failed);
        assert_eq!(
            build.lines,
            [
                "error: listing workers: connection refused",
                "buildctl: exit status 1"
            ]
        );
    }

    #[test]
    fn a_succeeded_run_whose_pod_is_gone_splits_the_push_from_the_build() {
        let step = |name: &str, from: &str, to: &str| {
            json!({"name": name, "state": "Succeeded",
                "startTime": format!("2026-10-22T00:00:{from}Z"),
                "completionTime": format!("2026-10-22T00:00:{to}Z")})
        };
        let run = run(&json!({"phase": "Succeeded", "planSource": "none",
            "phaseDurations": {"fetch": "3.0s", "build": "20.0s"},
            "steps": [step("[1/2] FROM node", "00", "01"), step("[2/2] RUN make", "01", "14"),
                step("exporting to image", "14", "20")]}));
        let read = phases(&run, None, Logs::default());
        assert_eq!(
            states(&read),
            [
                (PhaseName::Fetch, PhaseState::Succeeded),
                (PhaseName::Plan, PhaseState::Skipped),
                (PhaseName::Build, PhaseState::Succeeded),
                (PhaseName::Push, PhaseState::Succeeded),
            ]
        );
        let seconds: Vec<_> = read.iter().map(|p| p.seconds).collect();
        assert_eq!(seconds, [Some(3.0), None, Some(14.0), Some(6.0)]);
        assert_eq!(
            get(&read, PhaseName::Push).steps[0].name,
            "exporting to image"
        );
    }

    #[test]
    fn a_run_under_way_follows_its_containers() {
        let run = run(&json!({"phase": "Building"}));
        let pod = pod(
            &json!([ended("fetch", 0, "00", "02"), ended("plan", 0, "02", "04")]),
            &json!({"running": {"startedAt": "2026-10-22T00:00:04Z"}}),
        );
        let read = phases(&run, Some(&pod), Logs::default());
        assert_eq!(
            states(&read),
            [
                (PhaseName::Fetch, PhaseState::Succeeded),
                (PhaseName::Plan, PhaseState::Succeeded),
                (PhaseName::Build, PhaseState::Running),
                (PhaseName::Push, PhaseState::Waiting),
            ]
        );
        assert_eq!(get(&read, PhaseName::Build).seconds, None);
    }

    #[test]
    fn reads_the_events_written_by_the_build_job() {
        let time = "2026-10-22T00:00:01Z";
        let events = [
            ProgressEvent::Cached {
                vertex: 1,
                name: "FROM node",
            },
            ProgressEvent::Started {
                vertex: 2,
                name: "RUN make",
                time,
            },
            ProgressEvent::Log {
                vertex: 2,
                name: "RUN make",
                stream: "stdout",
                text: "built",
            },
            ProgressEvent::Done {
                vertex: 2,
                name: "RUN make",
                seconds: Some(1.25),
            },
            ProgressEvent::Error {
                vertex: 3,
                name: "RUN test",
                seconds: Some(0.5),
                message: "exit 1",
            },
            ProgressEvent::Message {
                text: "failed to solve",
            },
        ];
        let log = events
            .iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        let BuildLog {
            steps: (steps, omitted),
            lines,
            ..
        } = from_log(&log);
        assert_eq!(omitted, 0);
        assert_eq!(steps.len(), 3);
        assert!(steps[0].cached);
        assert_eq!(steps[0].state, BuildStepState::Succeeded);
        assert_eq!(steps[1].started_at, Some(time.parse().unwrap()));
        assert_eq!(steps[1].state, BuildStepState::Succeeded);
        assert!(!steps[1].cached);
        assert_eq!(steps[1].seconds, Some(1.25));
        assert_eq!(steps[1].lines, ["built"]);
        assert_eq!(steps[2].state, BuildStepState::Failed);
        assert_eq!(steps[2].seconds, Some(0.5));
        assert_eq!(steps[2].message.as_deref(), Some("exit 1"));
        assert_eq!(lines, ["failed to solve"]);
    }

    #[test]
    fn a_partial_line_and_unknown_events_do_not_hide_later_steps() {
        let log = r#"truncated"}
{"event":"future","vertex":7,"name":"RUN make"}
{"event":"future","message":"a note"}
{"event":"log","vertex":7,"name":"RUN make","text":"cc"}
{"event":"done","vertex":7}
{"event":"future","vertex":7,"name":""}
{"event":"log""#;
        let BuildLog {
            steps: (steps, omitted),
            lines,
            ..
        } = from_log(log);
        assert_eq!(lines, [r#"truncated"}"#, "a note", r#"{"event":"log""#]);
        assert_eq!(omitted, 6);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].name, "RUN make");
        assert_eq!(steps[0].lines, ["cc"]);
        assert_eq!(steps[0].state, BuildStepState::Succeeded);
        assert_eq!(steps[0].seconds, None);
    }

    #[test]
    fn the_tail_of_a_log_counts_the_steps_before_it() {
        let BuildLog {
            steps: (steps, omitted),
            ..
        } = from_log(
            &json!({"vertex": 7, "name": "[7/9] RUN make", "event": "log", "text": "cc"})
                .to_string(),
        );
        assert_eq!(omitted, 6);
        assert_eq!(steps[0].name, "[7/9] RUN make");
    }

    #[test]
    fn a_step_keeps_its_last_lines() {
        let events: Vec<Value> = (0..=MAX_LINES)
            .map(|i| json!({"vertex": 1, "name": "RUN x", "event": "log", "text": i.to_string()}))
            .collect();
        let BuildLog {
            steps: (steps, _), ..
        } = from_log(&log(&events));
        assert_eq!(steps[0].lines.first().map(String::as_str), Some("1"));
        assert_eq!(steps[0].omitted_lines, 1);
    }
}
