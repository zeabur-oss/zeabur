//! The read-only part of a plan. A ready step is an observation, not a write receipt.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_catalog_engine::facts::Facts;
use zeabur_catalog_engine::objects::FailurePolicy;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;

use super::{Awaited, ChartJobFailure, ComponentAction, ComponentPlan, ComponentStep, StepState};

/// What the first blocking step shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// The Job has started.
    Running,
    /// A step or check is waiting.
    Waiting,
    /// An attempt failed.
    Failed,
    /// The active Job expects a later revision.
    FailedAndTryingAgain,
    /// A setting is missing or refused.
    NeedsInput,
    /// A change needs approval.
    NeedsReview,
    /// Evidence is insufficient.
    ResultUnknown,
    /// All steps and checks are ready.
    Done,
}

/// A read that did not succeed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ComponentEvidence)]
pub enum Evidence {
    /// Release metadata.
    Release,
    /// Installer Job.
    Job,
    /// Installer Pods.
    Pods,
    /// Installer log.
    Log,
    /// Release workloads.
    Workloads,
}

/// What the administrator can do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NextAction {
    /// Wait for the named object.
    Wait,
    /// Supply or correct settings.
    ChangeSettings,
    /// Review the remaining changes.
    Review,
    /// Inspect the named evidence.
    Check,
    /// Update K3s for retry support.
    UpdateKubernetes,
}

/// Safe to print without the plan's values, YAML or cluster messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentProgress {
    /// Requested component.
    pub component: String,
    /// First K3s release with retry in this minor series, where known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_from: Option<String>,
    /// Requested change.
    pub action: ComponentAction,
    /// Current result.
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Stable step id.
    pub step: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Component and health check.
    pub check: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Object to wait for or inspect.
    pub waits_for: Option<Awaited>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Release namespace and name.
    pub release: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Installer diagnosis.
    pub cause: Option<ChartJobFailure>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    /// Evidence the caller could not read.
    pub unreadable: Vec<Evidence>,
    /// Steps observed ready on this read, irrespective of who wrote them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub completed: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Suggested action. Only the plan can authorize a write.
    pub next: Option<NextAction>,
    /// The cluster still works on it without another write, also after a failure that K3s tries
    /// again. Read the plan again while this is true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continues: bool,
}

impl ComponentProgress {
    pub(super) fn new(component: &str, action: ComponentAction) -> Self {
        Self {
            component: component.to_owned(),
            action,
            retry_from: None,
            verdict: Verdict::Done,
            step: None,
            check: None,
            waits_for: None,
            release: None,
            cause: None,
            unreadable: Vec::new(),
            completed: Vec::new(),
            next: None,
            continues: false,
        }
    }

    const fn set(&mut self, verdict: Verdict, next: NextAction) {
        self.verdict = verdict;
        self.next = Some(next);
        self.continues = matches!(next, NextAction::Wait);
    }

    fn state(&mut self, state: StepState, on: Option<&Awaited>) {
        self.waits_for = on.cloned();
        match state {
            StepState::Waiting if on.is_some_and(|o| o.reason.as_deref() == Some("JobRunning")) => {
                self.set(Verdict::Running, NextAction::Wait);
            }
            StepState::Waiting => self.set(Verdict::Waiting, NextAction::Wait),
            StepState::Failed => self.set(Verdict::Failed, NextAction::Check),
            StepState::Pending => self.set(Verdict::NeedsReview, NextAction::Review),
            StepState::Ready => (),
        }
    }
}

pub(super) fn helm_env<'a>(job: &'a Job, name: &str) -> Option<&'a str> {
    let helm = job
        .spec
        .as_ref()?
        .template
        .spec
        .as_ref()?
        .containers
        .iter()
        .find(|c| c.name == "helm")?;
    helm.env
        .as_ref()?
        .iter()
        .find(|v| v.name == name)?
        .value
        .as_deref()
}

#[derive(Default)]
pub(super) struct Observation {
    pub release: String,
    pub job: Option<Awaited>,
    pub unreadable: Vec<Evidence>,
    pub expected: Option<u64>,
    pub policy: Option<FailurePolicy>,
    pub unconfirmed: bool,
}

impl Observation {
    pub(super) fn decide(
        self,
        progress: &mut ComponentProgress,
        step: &ComponentStep,
        facts: &Facts,
    ) {
        let Some(chart) = &step.chart else { return };
        let record = chart.release.as_ref();
        let failed = record.is_some_and(|r| r.status == "failed");
        let cause = chart.job.as_ref().and_then(|j| j.failure);
        progress.unreadable = self.unreadable;
        progress.release = Some(self.release);
        progress.cause = cause;
        if failed || step.state == StepState::Failed || cause.is_some() {
            let retrying = failed
                && progress.verdict == Verdict::Running
                && self
                    .expected
                    .zip(record)
                    .is_some_and(|(expected, r)| expected > r.revision);
            progress.waits_for = progress.waits_for.take().or(self.job);
            let retries =
                failed && !chart.deployed_outside && self.policy == Some(FailurePolicy::Retry);
            let next = if !failed || chart.deployed_outside {
                NextAction::Check
            } else if retries {
                NextAction::ChangeSettings
            } else if self.policy == Some(FailurePolicy::Abort)
                && facts.failure_policy == FailurePolicy::Abort
                && zeabur_catalog::distribution(&facts.cluster) == Some("k3s")
            {
                // Catalog v0.8.0, docs/use-the-catalog/troubleshoot.mdx. Only the CRD gates the
                // action.
                progress.retry_from =
                    match zeabur_catalog_engine::kube_version::release(&facts.cluster.version) {
                        Some((1, 34, 0..10)) => Some("v1.34.10".to_owned()),
                        Some((1, 35, 0..7)) => Some("v1.35.7".to_owned()),
                        Some((1, 36, 0..3)) => Some("v1.36.3".to_owned()),
                        _ => None,
                    };
                NextAction::UpdateKubernetes
            } else {
                NextAction::Check
            };
            progress.set(
                if retrying {
                    Verdict::FailedAndTryingAgain
                } else {
                    Verdict::Failed
                },
                next,
            );
            // Between two attempts the release looks failed for good.
            progress.continues = retrying || retries;
        } else if progress.unreadable.contains(&Evidence::Job)
            || progress.unreadable.contains(&Evidence::Release)
            || self.unconfirmed
        {
            progress.waits_for = progress.waits_for.take().or(self.job);
            progress.set(Verdict::ResultUnknown, NextAction::Check);
        }
    }
}

pub(super) fn summarize(
    plan: &mut ComponentPlan,
    held: bool,
    missing: bool,
    facts: &Facts,
    observed: Option<Observation>,
) {
    let progress = &mut plan.progress;
    progress.completed = plan
        .steps
        .iter()
        .filter(|s| s.state == StepState::Ready)
        .map(|s| s.id.clone())
        .collect();
    let first = plan.steps.iter().find(|s| s.state != StepState::Ready);
    if missing || plan.releases.iter().any(|r| !r.problems.is_empty()) {
        progress.step = first.map(|s| s.id.clone());
        progress.set(Verdict::NeedsInput, NextAction::ChangeSettings);
    } else if (held && !observed.as_ref().is_some_and(|o| o.unconfirmed) || first.is_none())
        && let Some(check) = plan
            .checks
            .iter()
            .find(|c| matches!(c.state, StepState::Failed | StepState::Waiting))
    {
        progress.check = Some(format!("{}/{}", check.component, check.name));
        progress.step = plan
            .steps
            .iter()
            .rev()
            .find(|s| s.component == check.component)
            .map(|s| s.id.clone());
        progress.state(check.state, check.waits_for.as_ref());
    } else if let Some(step) = first {
        progress.step = Some(step.id.clone());
        if step
            .writes
            .iter()
            .any(|w| !w.conflicts.is_empty() && !w.take_over)
        {
            progress.set(Verdict::NeedsReview, NextAction::Review);
        } else {
            progress.state(step.state, step.waits_for.as_ref());
            if step.state == StepState::Pending && !held {
                plan.next = Some(step.id.clone());
            }
            if let Some(chart) = observed {
                chart.decide(progress, step, facts);
            }
        }
    }
}
