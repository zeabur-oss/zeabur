//! `zeaburctl plan` and `zeaburctl apply`: the web interface's writes, from the command line.
//!
//! `plan` sends changes, the same `Change` objects the web interface sends, to the API in this
//! process and saves the answer in a plan file. The person reviews that file; `apply` writes it
//! as it is. A plan's writes check the objects they change: a patch tests the object's
//! `metadata.generation` and every value it replaces, a delete names the object's `uid`, and a
//! create fails when the object exists. So an apply after the cluster has changed fails instead of
//! writing over the change; plan again.

use std::io::IsTerminal as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zeabur_api::projects::writes::{ApplyRequest, ApplyResponse, PlanResponse, reviewed};
use zeabur_plan::{Change, PlanRequest, Write};

use crate::failure::Failure;
use crate::in_process::{self, InProcess};
use crate::output::{self, Format};

#[derive(Debug, clap::Args)]
pub(crate) struct PlanArgs {
    /// The project (namespace) the changes are in.
    #[arg(long)]
    project: String,
    /// A YAML or JSON file with a list of changes; `-` reads standard input. `zeaburctl explain
    /// change` lists the kinds of change.
    #[arg(short, long)]
    filename: PathBuf,
    /// Where to save the plan, for `zeaburctl apply`.
    #[arg(long, default_value = "zeabur-plan.json")]
    out: PathBuf,
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ApplyArgs {
    /// The plan file `zeaburctl plan` saved.
    #[arg(default_value = "zeabur-plan.json")]
    plan: PathBuf,
    /// Apply without asking. Without a terminal, a plan is applied only with this flag: show the
    /// person the plan first, and pass it after a clear yes.
    #[arg(short, long)]
    yes: bool,
}

/// A plan file: what was asked, where, and what the API planned.
#[derive(Debug, Serialize, Deserialize)]
struct PlanFile {
    project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<String>,
    changes: Vec<Change>,
    plan: PlanResponse,
}

pub(crate) async fn plan(args: &PlanArgs, format: Format) -> Result<(), Failure> {
    let changes = read_changes(&args.filename)?;
    let api = connect(args.context.as_deref()).await?;
    let mut file = plan_changes(&api, &args.project, changes).await?;
    file.context.clone_from(&args.context);
    let json = serde_json::to_vec_pretty(&file).map_err(|e| Failure::failed(e.to_string()))?;
    std::fs::write(&args.out, json).map_err(|e| {
        Failure::failed(format!(
            "Cannot save the plan to {}: {e}",
            args.out.display()
        ))
    })?;
    match format {
        Format::Json => {
            let json =
                serde_json::to_string(&file.plan).map_err(|e| Failure::failed(e.to_string()))?;
            output::report(&format!("{json}\n"));
        }
        Format::Text => output::report(&summary(&file)),
    }
    output::info(&format!(
        "Saved the plan to {}. Apply it with: zeaburctl apply {}",
        args.out.display(),
        args.out.display()
    ));
    Ok(())
}

pub(crate) async fn apply(args: &ApplyArgs, format: Format) -> Result<(), Failure> {
    let bytes = std::fs::read(&args.plan).map_err(|e| {
        Failure::failed(format!("Cannot read the plan {}: {e}", args.plan.display()))
            .with_next("zeaburctl plan --project <project> -f <changes>")
    })?;
    let file: PlanFile = serde_json::from_slice(&bytes)
        .map_err(|e| Failure::failed(format!("{} is not a plan file: {e}", args.plan.display())))?;
    if !args.yes {
        let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
        if !interactive {
            return Err(Failure::needs_input(
                "Show the person the plan and apply it with --yes after a clear yes.",
            ));
        }
        output::info(&summary(&file));
        let answer = output::ask(&format!("Apply this plan to {}? [y/N] ", file.project));
        if !matches!(answer.as_deref(), Some("y" | "Y" | "yes")) {
            return Err(Failure::failed("Not applied."));
        }
    }
    let api = connect(file.context.as_deref()).await?;
    let applied = apply_plan(&api, &file).await?;
    match format {
        Format::Json => {
            let json =
                serde_json::to_string(&applied).map_err(|e| Failure::failed(e.to_string()))?;
            output::report(&format!("{json}\n"));
        }
        Format::Text => {
            for object in &applied.applied {
                output::report(&format!(
                    "{} {} written\n",
                    object.target.kind, object.target.name
                ));
            }
        }
    }
    Ok(())
}

async fn plan_changes(
    api: &InProcess,
    project: &str,
    changes: Vec<Change>,
) -> Result<PlanFile, Failure> {
    let plan: PlanResponse = api
        .post(
            &format!("/api/v1/projects/{project}/plan"),
            &PlanRequest {
                changes: changes.clone(),
            },
        )
        .await
        .map_err(|problem| Failure::from_problem(&problem))?;
    Ok(PlanFile {
        project: project.to_owned(),
        context: None,
        changes,
        plan,
    })
}

/// Writes the plan's reviewed writes; they fail when an object changed after the plan.
async fn apply_plan(api: &InProcess, file: &PlanFile) -> Result<ApplyResponse, Failure> {
    api.post(
        &format!("/api/v1/projects/{}/apply", file.project),
        &ApplyRequest {
            changes: file.changes.clone(),
            writes: reviewed(&file.plan.plan),
            via: None,
        },
    )
    .await
    .map_err(|problem| {
        Failure::from_problem(&problem).with_next(format!(
            "zeaburctl plan --project {} -f <changes>",
            file.project
        ))
    })
}

async fn connect(context: Option<&str>) -> Result<InProcess, Failure> {
    let settings = in_process::settings(None, None).map_err(Failure::failed)?;
    InProcess::from_kubeconfig(context, settings)
        .await
        .map_err(Failure::cannot_check)
}

fn read_changes(path: &PathBuf) -> Result<Vec<Change>, Failure> {
    let text = if path.as_os_str() == "-" {
        std::io::read_to_string(std::io::stdin())
    } else {
        std::fs::read_to_string(path)
    }
    .map_err(|e| Failure::failed(format!("Cannot read {}: {e}", path.display())))?;
    serde_saphyr::from_str(&text).map_err(|e| {
        Failure::failed(format!("{} is not a list of changes: {e}", path.display()))
            .with_next("zeaburctl explain change")
    })
}

/// The plan as the person reviews it: each write with the fields it changes, then the warnings
/// and the risk.
fn summary(file: &PlanFile) -> String {
    let mut lines = vec![format!("Plan for project {}:", file.project)];
    for object in &file.plan.plan.objects {
        let verb = match object.write {
            Write::Create { .. } => "create",
            Write::Patch { .. }
            | Write::MergePatch { .. }
            | Write::Apply { .. }
            | Write::EphemeralContainers { .. } => "change",
            Write::Delete { .. } => "delete",
        };
        lines.push(format!(
            "  {verb} {} {}",
            object.target.kind, object.target.name
        ));
        lines.extend(object.changes.iter().map(|field| {
            let before = field.before.as_deref().unwrap_or("(none)");
            let after = field.after.as_deref().unwrap_or("(removed)");
            format!("      {}: {before} -> {after}", field.path)
        }));
    }
    let warnings = file.plan.plan.warnings.len();
    if warnings > 0 {
        lines.push(format!(
            "{warnings} warning(s); read them with --output json."
        ));
    }
    let risk = serde_json::to_string(&file.plan.risk.level).unwrap_or_default();
    lines.push(format!("Risk: {}", risk.trim_matches('"')));
    lines.push(String::new());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use zeabur_api::access::SingleCluster;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects};

    use super::*;

    fn cluster() -> MemoryCluster {
        let deployment = serde_json::from_value(json!({
            "metadata": {"name": "api", "namespace": "shop", "uid": "u-1",
                "resourceVersion": "5", "generation": 1},
            "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "api"}},
                "template": {"metadata": {"labels": {"app": "api"}},
                    "spec": {"containers": [{"name": "api", "image": "nginx"}]}}}
        }))
        .unwrap();
        let namespace = serde_json::from_value(
            json!({"metadata": {"name": "shop", "labels": {"zeabur.com/project": "true"}}}),
        )
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                ..Identity::default()
            },
            namespaces: vec![namespace],
            objects: std::iter::once((
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![deployment],
                    ..NamespaceObjects::default()
                },
            ))
            .collect(),
            ..State::default()
        })
    }

    fn replicas(cluster: &MemoryCluster) -> Option<i32> {
        cluster
            .inspect(|s| s.objects["shop"].deployments[0].spec.as_ref()?.replicas)
            .flatten()
    }

    #[tokio::test]
    async fn a_saved_plan_applies_once_and_refuses_a_cluster_that_moved_on() {
        let cluster = cluster();
        let api = InProcess::new(zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster.clone()))),
            zeabur_api::Options::default(),
        ));
        let changes: Vec<Change> = serde_saphyr::from_str(
            "- op: scale\n  workload: {kind: Deployment, name: api}\n  replicas: 3\n",
        )
        .unwrap();
        let file = plan_changes(&api, "shop", changes).await.unwrap();
        let saved: PlanFile = serde_json::from_slice(&serde_json::to_vec(&file).unwrap()).unwrap();
        assert!(
            summary(&saved).contains("replicas: 1 -> 3"),
            "{}",
            summary(&saved)
        );

        apply_plan(&api, &saved).await.unwrap();
        assert_eq!(replicas(&cluster), Some(3));

        let again = apply_plan(&api, &saved).await.unwrap_err();
        assert!(
            again.next.iter().any(|n| n.starts_with("zeaburctl plan")),
            "{again:?}"
        );
    }
}
