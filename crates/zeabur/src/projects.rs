//! `zeabur projects label`: brings the labels of existing project namespaces to what a new project
//! gets, as the pod's service account. The chart's Job runs it on every install and upgrade, with
//! a `ClusterRole` that may only list and patch namespaces and delete its own binding.

use std::path::Path;

use zeabur_kube::{ClusterEndpoint, UserClient};

use crate::components::{TOKEN_FILE, revoke};

/// Project namespaces.
#[derive(Debug, clap::Parser)]
#[command(version)]
pub(crate) struct ProjectsArgs {
    #[command(subcommand)]
    command: ProjectsCommand,
}

#[derive(Debug, clap::Subcommand)]
enum ProjectsCommand {
    /// Moves each project namespace's Pod Security `warn` label from `baseline`, which Zeabur
    /// wrote before, to `restricted`, acting as this pod's service account.
    Label(LabelArgs),
}

#[derive(Debug, clap::Args)]
struct LabelArgs {
    /// The `ClusterRoleBinding` that gives this pod its rights, deleted once every namespace is
    /// labelled.
    #[arg(long, value_name = "NAME")]
    revoke: Option<String>,
}

pub(crate) async fn run(args: &ProjectsArgs) -> Result<(), String> {
    let ProjectsCommand::Label(args) = &args.command;
    let endpoint = ClusterEndpoint::in_cluster().map_err(|e| e.to_string())?;
    let cluster =
        UserClient::with_token_file(&endpoint, Path::new(TOKEN_FILE)).map_err(|e| e.to_string())?;
    let changed = zeabur_api::projects::namespace::warn_restricted(&cluster)
        .await
        .map_err(|e| e.to_string())?;
    for namespace in &changed {
        tracing::info!(event = "projects.label", namespace, "warns at restricted");
    }
    if let Some(binding) = &args.revoke {
        revoke(&cluster, binding).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::{ProjectsArgs, ProjectsCommand};

    #[test]
    fn label_takes_the_binding_to_revoke_and_nothing_else() {
        let args =
            ProjectsArgs::try_parse_from(["zeabur projects", "label", "--revoke=zeabur-labels"])
                .unwrap();
        let ProjectsCommand::Label(label) = args.command;
        assert_eq!(label.revoke.as_deref(), Some("zeabur-labels"));
        assert!(
            ProjectsArgs::try_parse_from(["zeabur projects", "label", "cert-manager"]).is_err()
        );
    }
}
