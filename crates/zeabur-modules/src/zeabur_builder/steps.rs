//! A run's build steps: folded from its build container's log while the pod is there, else read
//! from `BuildRun.status.steps`.
//!
//! The build container prints one JSON object per line ([renderer]): `started`, `cached`,
//! `done`, `error` and `log` events of a step, which `vertex` numbers in the order the steps first
//! appear over the whole build, and `message` events with buildctl's own lines. Every step event
//! carries the step's name, so the last lines of a log still name their steps, and the steps
//! before them are counted from the first number.
//!
//! [renderer]: https://github.com/zeabur-oss/builder/blob/v0.3.4/crates/zeabur-builder-job/src/progress.rs

use std::collections::BTreeMap;

use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
pub use zeabur_builder_api::build_run::BuildRun;
use zeabur_builder_api::build_run::{Step, StepState};

/// The container of a run's pod that builds the image and prints the events.
pub const BUILD_CONTAINER: &str = "build";

/// The most output lines kept for a step: its last ones.
pub const MAX_STEP_LINES: usize = 200;

/// The most of buildctl's own lines kept: the last ones.
pub const MAX_MESSAGES: usize = 20;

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

/// One step of a build: a `BuildKit` vertex, or `fetch` or `plan` when the run stopped there.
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
    /// Its last output lines, at most [`MAX_STEP_LINES`]; none when read from the run's status.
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

/// Where a run's steps were read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StepsSource {
    /// The build container's log, with each step's output.
    Log,
    /// The run's `status.steps`, written when it finished, without output.
    Status,
}

/// A run's steps, in the order they started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuildSteps {
    /// Where they were read.
    pub source: StepsSource,
    /// The steps.
    pub steps: Vec<BuildStep>,
    /// How many earlier steps `steps` leaves out.
    pub omitted_steps: u32,
    /// buildctl's own lines, such as its last `error:`, at most [`MAX_MESSAGES`].
    pub messages: Vec<String>,
}

/// One line of the build container's log.
#[derive(Debug, Deserialize)]
struct Event {
    /// The step's number; none for buildctl's own lines.
    vertex: Option<u32>,
    #[serde(default)]
    name: String,
    #[serde(rename = "event")]
    kind: EventKind,
    /// When the step started, RFC 3339.
    time: Option<String>,
    /// A line of output.
    text: Option<String>,
    seconds: Option<f64>,
    /// The step's error.
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum EventKind {
    Started,
    Cached,
    Done,
    Error,
    Log,
    Message,
    #[serde(other)]
    Other,
}

fn keep_last(lines: &mut Vec<String>, line: String, most: usize) -> bool {
    let full = lines.len() >= most;
    if full {
        lines.remove(0);
    }
    lines.push(line);
    full
}

/// The steps the build container's `log` tells, from its last lines or all of them.
#[must_use]
pub fn from_log(log: &str) -> BuildSteps {
    let mut steps: BTreeMap<u32, BuildStep> = BTreeMap::new();
    let mut messages = Vec::new();
    for line in log.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(event) = serde_json::from_str::<Event>(line) else {
            keep_last(&mut messages, line.to_owned(), MAX_MESSAGES);
            continue;
        };
        let Some(vertex) = event.vertex else {
            if let Some(text) = event.text {
                keep_last(&mut messages, text, MAX_MESSAGES);
            }
            continue;
        };
        let step = steps
            .entry(vertex)
            .or_insert_with(|| BuildStep::new(event.name.clone()));
        if !event.name.is_empty() {
            step.name = event.name;
        }
        match event.kind {
            EventKind::Started => {
                step.started_at = event.time.and_then(|t| t.parse().ok());
            }
            EventKind::Cached => {
                step.state = BuildStepState::Succeeded;
                step.cached = true;
            }
            EventKind::Done => {
                step.state = BuildStepState::Succeeded;
                step.seconds = event.seconds;
            }
            EventKind::Error => {
                step.state = BuildStepState::Failed;
                step.seconds = event.seconds;
                step.message = event.message;
            }
            EventKind::Log => {
                if keep_last(
                    &mut step.lines,
                    event.text.unwrap_or_default(),
                    MAX_STEP_LINES,
                ) {
                    step.omitted_lines = step.omitted_lines.saturating_add(1);
                }
            }
            EventKind::Message | EventKind::Other => {}
        }
    }
    BuildSteps {
        source: StepsSource::Log,
        omitted_steps: steps
            .keys()
            .next()
            .map_or(0, |first| first.saturating_sub(1)),
        steps: steps.into_values().collect(),
        messages,
    }
}

fn status_step(step: &Step) -> BuildStep {
    let seconds = step
        .start_time
        .zip(step.completion_time)
        .map(|(start, end)| end.duration_since(start).as_secs_f64());
    BuildStep {
        state: match step.state {
            StepState::Running => BuildStepState::Running,
            StepState::Succeeded => BuildStepState::Succeeded,
            StepState::Failed => BuildStepState::Failed,
            StepState::Unknown => BuildStepState::Unknown,
        },
        cached: step.cached,
        started_at: step.start_time,
        seconds,
        message: Some(step.message.clone()).filter(|m| !m.is_empty()),
        ..BuildStep::new(step.name.clone())
    }
}

/// The steps `run` recorded when it finished. The failed step comes first when `status.steps`
/// leaves it out: it is an earlier step, or `fetch` or `plan`.
#[must_use]
pub fn from_status(run: &BuildRun) -> BuildSteps {
    let status = run.status.clone().unwrap_or_default();
    let mut steps: Vec<BuildStep> = status.steps.iter().map(status_step).collect();
    if let Some(failed) = status.failed_step.filter(|f| !status.steps.contains(f)) {
        steps.insert(0, status_step(&failed));
    }
    BuildSteps {
        source: StepsSource::Status,
        steps,
        omitted_steps: status
            .omitted_steps
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or_default(),
        messages: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_log_folds_into_steps_with_their_output() {
        let log = [
            json!({"vertex": 1, "name": "[1/3] FROM node", "event": "started", "time": "2026-10-22T00:00:00Z"}),
            json!({"vertex": 1, "name": "[1/3] FROM node", "event": "cached"}),
            json!({"vertex": 2, "name": "[2/3] RUN npm ci", "event": "started", "time": "2026-10-22T00:00:01Z"}),
            json!({"vertex": 2, "name": "[2/3] RUN npm ci", "event": "log", "stream": "stdout", "text": "added 120 packages"}),
            json!({"vertex": 2, "name": "[2/3] RUN npm ci", "event": "error", "seconds": 8.0, "message": "exit code: 1"}),
            json!({"vertex": 3, "name": "[3/3] COPY . .", "event": "started", "time": "2026-10-22T00:00:02Z"}),
            json!({"event": "message", "text": "error: failed to solve: exit code: 1"}),
        ]
        .map(|e| e.to_string())
        .join("\n");
        let read = from_log(&log);
        assert_eq!(read.source, StepsSource::Log);
        assert_eq!(read.omitted_steps, 0);
        let states: Vec<_> = read.steps.iter().map(|s| (s.state, s.cached)).collect();
        assert_eq!(
            states,
            [
                (BuildStepState::Succeeded, true),
                (BuildStepState::Failed, false),
                (BuildStepState::Running, false),
            ]
        );
        let npm = &read.steps[1];
        assert_eq!(npm.lines, ["added 120 packages"]);
        assert_eq!(npm.message.as_deref(), Some("exit code: 1"));
        assert_eq!(npm.seconds, Some(8.0));
        assert_eq!(read.messages, ["error: failed to solve: exit code: 1"]);
    }

    #[test]
    fn the_tail_of_a_log_counts_the_steps_before_it() {
        let log = json!({"vertex": 7, "name": "[7/9] RUN make", "event": "log", "text": "cc"});
        let read = from_log(&log.to_string());
        assert_eq!(read.omitted_steps, 6);
        assert_eq!(read.steps[0].name, "[7/9] RUN make");
    }

    #[test]
    fn a_step_keeps_its_last_lines() {
        let log = (0..=MAX_STEP_LINES)
            .map(|i| json!({"vertex": 1, "name": "RUN x", "event": "log", "text": i.to_string()}))
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let step = &from_log(&log).steps[0];
        assert_eq!(step.lines.len(), MAX_STEP_LINES);
        assert_eq!(step.lines[0], "1");
        assert_eq!(step.omitted_lines, 1);
    }

    #[test]
    fn a_finished_run_puts_a_failed_step_it_left_out_first() {
        let run: BuildRun = serde_json::from_value(json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
            "metadata": {"name": "web-1"},
            "spec": {"buildRef": "web", "revision": "abc"},
            "status": {
                "steps": [{"name": "[9/9] COPY", "state": "Succeeded", "cached": true}],
                "omittedSteps": 8,
                "failedStep": {"name": "[2/9] RUN make", "state": "Failed",
                    "startTime": "2026-10-22T00:00:01Z", "completionTime": "2026-10-22T00:00:04Z",
                    "message": "exit code: 2"},
            },
        }))
        .unwrap();
        let read = from_status(&run);
        assert_eq!(read.source, StepsSource::Status);
        assert_eq!(read.omitted_steps, 8);
        let first = &read.steps[0];
        assert_eq!(first.name, "[2/9] RUN make");
        assert_eq!(first.seconds, Some(3.0));
        assert_eq!(first.message.as_deref(), Some("exit code: 2"));
        assert!(read.steps[1].cached);
    }
}
