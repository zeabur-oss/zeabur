//! Read only the public summary from the in-process API.

use serde::{Deserialize, Serialize};
use zeabur_api::cluster::components::progress::{ComponentProgress, Evidence, NextAction, Verdict};
use zeabur_api::cluster::components::{ChartJobFailure, ComponentAction};
use zeabur_core::problem::Problem;

use crate::failure::Failure;
use crate::in_process::InProcess;
use crate::output::{self, Format};

#[derive(Debug, clap::Args)]
pub(super) struct Args {
    /// Catalog component id.
    id: String,
    /// Inspect the installation or removal plan.
    #[arg(long, default_value="install",value_parser=parse_action)]
    action: ComponentAction,
    /// Kubeconfig context. Defaults to the current context.
    #[arg(long)]
    context: Option<String>,
}

fn parse_action(value: &str) -> Result<ComponentAction, String> {
    match value {
        "install" => Ok(ComponentAction::Install),
        "remove" => Ok(ComponentAction::Remove),
        _ => Err("Use install or remove.".to_owned()),
    }
}

#[derive(Serialize)]
struct Request {
    action: ComponentAction,
}

#[derive(Deserialize)]
struct Answer {
    progress: ComponentProgress,
}

fn refused(id: &str, problem: &Problem) -> Failure {
    let reason = problem.denied.as_ref().map_or_else(
        || "Check the component, catalog and cluster administrator access.".to_owned(),
        |denied| format!("Needs {}.", crate::doctor::rule(denied)),
    );
    Failure::cannot_check(format!("Cannot read the {id} component plan. {reason}"))
}

pub(crate) async fn read(
    api: &InProcess,
    id: &str,
    action: ComponentAction,
) -> Result<ComponentProgress, Failure> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(Failure::cannot_check("Use a catalog component id."));
    }
    api.post::<_, Answer>(
        &format!("/api/v1/cluster/components/{id}/plan"),
        &Request { action },
    )
    .await
    .map(|answer| answer.progress)
    .map_err(|problem| refused(id, &problem))
}

const fn verdict(value: Verdict) -> &'static str {
    match value {
        Verdict::Running => "in progress",
        Verdict::Waiting => "waiting",
        Verdict::Failed => "failed",
        Verdict::FailedAndTryingAgain => "failed, trying again automatically",
        Verdict::NeedsInput => "settings needed",
        Verdict::NeedsReview => "changes to review",
        Verdict::ResultUnknown => "result unknown",
        Verdict::Done => "complete",
    }
}

fn next_step(p: &ComponentProgress) -> Option<&'static str> {
    Some(match p.next? {
        NextAction::Wait => "Wait for the current step to finish",
        NextAction::Review => "Review the remaining changes in Components",
        NextAction::ChangeSettings => "Check the settings in Components",
        NextAction::Check if !p.unreadable.is_empty() && p.verdict == Verdict::ResultUnknown => {
            "Ask a cluster administrator to check the result"
        }
        NextAction::Check => "Check the details in Components",
        NextAction::UpdateKubernetes => "Update K3s",
    })
}

pub(crate) fn finding(p: &ComponentProgress) -> String {
    let id = &p.component;
    let next = next_step(p).map_or_else(String::new, |s| format!(" — {s}"));
    format!(
        "{id} install: {}{next} (zeaburctl components status {id}).",
        verdict(p.verdict)
    )
}

const fn diagnosis(cause: ChartJobFailure) -> &'static str {
    match cause {
        ChartJobFailure::ChartNotFound => "The requested package or version wasn't found.",
        ChartJobFailure::ImagePull => "The installer couldn't pull its image.",
        ChartJobFailure::Timeout => "The installer timed out.",
        ChartJobFailure::FieldConflict => {
            "Another tool manages a field the installer needs to change."
        }
        ChartJobFailure::Gone => "The installer replica is gone, so the cause is unknown.",
        ChartJobFailure::Unreadable => "Couldn't read the installer diagnosis.",
        ChartJobFailure::Other => "The installer didn't report a known cause.",
    }
}

const fn missing(item: Evidence) -> &'static str {
    match item {
        Evidence::Release => {
            "Release history. Ask an administrator who can list Secrets in the release namespace."
        }
        Evidence::Job => "Installer status. Ask an administrator who can read the installer Job.",
        Evidence::Pods => "Installer replicas. Ask an administrator who can list them.",
        Evidence::Log => {
            "Installer log. Ask an administrator with get pods/log in the installer's namespace."
        }
        Evidence::Workloads => {
            "Workloads. Ask an administrator who can list them in the release namespace."
        }
    }
}

fn describe(p: &ComponentProgress) -> String {
    let action = match p.action {
        ComponentAction::Install => "install",
        ComponentAction::Remove => "remove",
    };
    let mut lines = vec![format!("{} {action}: {}", p.component, verdict(p.verdict))];
    if let Some(step) = &p.step {
        lines.push(format!("Step: {step}"));
    }
    if let Some(check) = &p.check {
        lines.push(format!("Health check: {check}"));
    }
    if let Some(release) = &p.release {
        lines.push(format!("Helm release: {release}"));
    }
    if let Some(on) = &p.waits_for {
        let object = [on.namespace.as_deref(), on.name.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("/");
        lines.push(format!("Waiting for: {} {object}", on.kind));
        if let Some(reason) = &on.reason {
            lines.push(format!("Reason: {reason}"));
        }
    }
    if let Some(cause) = p.cause {
        lines.push(format!("Cause: {}", diagnosis(cause)));
    }
    if !p.completed.is_empty() {
        lines.push(format!("Ready: {}", p.completed.join(", ")));
    }
    for &item in &p.unreadable {
        lines.push(format!("Not readable: {}", missing(item)));
    }
    if let Some(next) = next_step(p) {
        if p.next == Some(NextAction::UpdateKubernetes) {
            let version = p.retry_from.as_ref().map_or_else(String::new, |v| {
                format!(" to {v} or a later patch in the same series")
            });
            lines.push(format!(
                "Next: {next}{version}, then apply the changes in Components."
            ));
        } else {
            lines.push(format!("Next: {next}."));
        }
    }
    lines.join("\n")
}

pub(super) async fn run(args: &Args, format: Format) -> Result<(), Failure> {
    let api = InProcess::from_kubeconfig(args.context.as_deref(), zeabur_api::Settings::default())
        .await
        .map_err(|_error| Failure::cannot_check("Cannot use this kubeconfig context."))?;
    let progress = read(&api, &args.id, args.action).await?;
    let text = match format {
        Format::Text => describe(&progress),
        Format::Json => serde_json::to_string(&progress)
            .map_err(|_error| Failure::failed("Cannot print component progress."))?,
    };
    output::report(&format!("{text}\n"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::routing::post;
    use axum::{Json, Router};
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn status_prints_only_the_observation_from_the_plan() {
        let cases: BTreeMap<String, ComponentProgress> =
            serde_json::from_str(include_str!("../../../../fixtures/component-progress.json"))
                .unwrap();
        for expected in cases.into_values() {
            let plan = json!({"progress":expected,"values":{"key":"private-value"},"steps":[{"message":"log-line","writes":[{"yaml":"password"}]}]});
            let api = InProcess::new(Router::new().route(
                "/api/v1/cluster/components/{id}/plan",
                post(async move || Json(plan)),
            ));
            let observed = read(&api, &expected.component, expected.action)
                .await
                .unwrap();
            assert_eq!(observed, expected);
            let text = describe(&observed);
            assert!(text.starts_with(&format!("{} install", expected.component)));
            if let Some(version) = &expected.retry_from {
                assert!(text.contains(&format!("\nNext: Update K3s to {version}")));
            }
            if let Some(target) = &expected.waits_for {
                assert!(text.contains(&format!("\nWaiting for: {}", target.kind)));
            }
            if expected.next == Some(NextAction::UpdateKubernetes) && expected.retry_from.is_none()
            {
                assert!(text.contains("\nNext: Update K3s, then apply the changes in Components."));
            }
            if let Some(step) = expected.step {
                assert!(text.contains(&format!("\nStep: {step}")));
            }
            for secret in ["private-value", "log-line", "password"] {
                assert!(!text.contains(secret));
                assert!(!serde_json::to_string(&observed).unwrap().contains(secret));
            }
        }
    }

    #[test]
    fn a_denied_plan_names_the_read_without_the_cluster_message() {
        use zeabur_core::problem::{Denied, Kind};
        let mut problem = Problem::new(Kind::Forbidden, "private-message");
        problem.deny(
            serde_json::from_str::<Denied>(include_str!(
                "../../../../fixtures/component-job-denied.json"
            ))
            .unwrap(),
        );
        let failure = refused("cert-manager", &problem);
        assert!(
            failure
                .detail
                .contains("jobs.batch/helm-install-cert-manager in kube-system")
        );
        assert!(!failure.detail.contains("private-message"));
    }
}
