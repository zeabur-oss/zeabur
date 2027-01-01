//! Review or save the AI builder through the in-process API.

use std::collections::BTreeSet;
use std::io::{IsTerminal as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use zeabur_api::cluster::ai_builder::{AiBuilderPlan, AiBuilderSettings, AiChange, AiState};
use zeabur_api::cluster::setting_writes::{
    ClusterSetting, ClusterSettingApplied, ClusterSettingApply,
};

use crate::failure::Failure;
use crate::in_process::InProcess;
use crate::output::{self, Format};

const PATH: &str = "/api/v1/cluster/ai-builder";
const APPLY: &str = "/api/v1/cluster/settings/apply";

#[derive(Debug, Args)]
pub(crate) struct AiBuilderArgs {
    /// The kubeconfig context.
    #[arg(long, global = true)]
    context: Option<String>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Show the settings and projects.
    #[command(alias = "read")]
    Get,
    /// Review the complete list of projects and settings.
    Set {
        /// Read provider, model, baseUrl, projects and useApiKey from YAML or JSON.
        #[arg(short, long, conflicts_with_all = ["provider","model","base_url","project","no_projects","use_api_key"])]
        file: Option<PathBuf>,
        #[arg(long, required_unless_present = "file")]
        provider: Option<String>,
        #[arg(long, required_unless_present = "file")]
        model: Option<String>,
        #[arg(long)]
        base_url: Option<String>,
        /// A project that can use the AI builder. Repeat for each project you want to turn on.
        #[arg(long, required_unless_present_any = ["file", "no_projects"])]
        project: Vec<String>,
        /// Turn off the AI builder in every project.
        #[arg(long, conflicts_with = "project")]
        no_projects: bool,
        /// Read a new API key from this file or from a pipe with -.
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// Replace another sign-in method with an API key.
        #[arg(long)]
        use_api_key: bool,
        /// Save the settings.
        #[arg(long)]
        apply: bool,
    },
    /// Review removal of the AI builder and project keys.
    Remove {
        /// Remove the settings.
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    provider: String,
    model: String,
    base_url: Option<String>,
    projects: BTreeSet<String>,
    #[serde(default)]
    use_api_key: bool,
}

#[derive(Serialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    Set {
        #[serde(flatten)]
        settings: Settings,
        key: Option<String>,
    },
    Remove,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Request { .. }")
    }
}

fn key(path: &Path) -> Result<String, Failure> {
    let failed = || {
        Failure::needs_input(
            "Couldn't read the API key. Use a file or pipe the key to --key-file -.",
        )
    };
    let mut value = String::new();
    if path == Path::new("-") {
        if std::io::stdin().is_terminal() {
            return Err(failed());
        }
        std::io::stdin()
            .take(65539)
            .read_to_string(&mut value)
            .map_err(|_error| failed())?;
    } else {
        std::fs::File::open(path)
            .map_err(|_error| failed())?
            .take(65539)
            .read_to_string(&mut value)
            .map_err(|_error| failed())?;
    }
    if value.len() >= 65539 {
        return Err(failed());
    }
    Ok(value.trim_end_matches(['\r', '\n']).to_owned())
}

impl Action {
    fn request(self) -> Result<Option<(Request, bool)>, Failure> {
        let (request, apply) = match self {
            Self::Get => return Ok(None),
            Self::Remove { apply } => (Request::Remove, apply),
            Self::Set {
                file,
                provider,
                model,
                base_url,
                project,
                key_file,
                use_api_key,
                apply,
                ..
            } => {
                let settings = if let Some(path) = file {
                    let invalid = || {
                        Failure::needs_input(
                            "Couldn't read the settings. Check the file and give the key separately with --key-file.",
                        )
                    };
                    serde_saphyr::from_str(
                        &std::fs::read_to_string(path).map_err(|_error| invalid())?,
                    )
                    .map_err(|_error| invalid())?
                } else {
                    Settings {
                        provider: provider.unwrap_or_default(),
                        model: model.unwrap_or_default(),
                        base_url,
                        projects: project.into_iter().collect(),
                        use_api_key,
                    }
                };
                (
                    Request::Set {
                        settings,
                        key: key_file.as_deref().map(key).transpose()?,
                    },
                    apply,
                )
            }
        };
        Ok(Some((request, apply)))
    }
}

fn report(value: &impl Serialize, format: Format, lines: &[String]) -> Result<(), Failure> {
    let body = match format {
        Format::Json => {
            serde_json::to_string_pretty(value).map_err(|e| Failure::failed(e.to_string()))?
        }
        Format::Text => lines.join("\n"),
    };
    output::report(&format!("{body}\n"));
    Ok(())
}

fn settings(read: &AiBuilderSettings) -> Vec<String> {
    let mut lines = Vec::new();
    if read.error.is_some() {
        lines.push("Can't read the AI builder settings.".to_owned());
    } else if read.installed == Some(false) {
        lines.push("Zeabur Builder isn't installed.".to_owned());
    } else if let Some(agent) = &read.agent {
        lines.push(format!(
            "{}  {}  {}  {}",
            agent.provider.as_deref().unwrap_or_default(),
            agent.model.as_deref().unwrap_or_default(),
            read.base_url.as_deref().unwrap_or_default(),
            read.sign_in.as_deref().unwrap_or_default()
        ));
    } else {
        lines.push("The AI builder isn't set up.".to_owned());
    }
    if !read.keys_left.is_empty() {
        let label = "The previous API key is still in";
        lines.push(format!("{label}  {}", read.keys_left.join(", ")));
    }
    if !read.can_change {
        lines.push(format!(
            "Read only  {}",
            read.managed_by.map_or("", |tool| tool.name())
        ));
    }
    for p in &read.projects {
        let state = state_text(p.state);
        lines.push(format!("{}  {state}", p.project));
    }
    lines
}

const fn state_text(state: AiState) -> &'static str {
    match state {
        AiState::On => "On",
        AiState::Off => "Off",
        AiState::NotSetUp => "Not set up",
        AiState::Unknown => "Unknown",
    }
}

fn review(plan: &AiBuilderPlan, apply: bool) -> Vec<String> {
    if plan.writes.is_empty() {
        return vec!["Nothing to change.".to_owned()];
    }
    let mut lines = vec![
        if apply {
            "Changes to apply"
        } else {
            "Review the changes. Add --apply to save."
        }
        .to_owned(),
    ];
    for w in plan.writes.iter().filter(|w| w.target.namespace.is_empty()) {
        let after = w.after_yaml.as_deref();
        lines.push(after.unwrap_or("Remove the AI builder").to_owned());
    }
    for row in &plan.projects {
        let change = match row.change {
            AiChange::Enable => "Turn on",
            AiChange::Disable => "Turn off and delete the key",
            AiChange::Replace => "Replace the key",
            AiChange::CleanUp => "Delete unused keys",
        };
        lines.push(format!("{}  {change}", row.project));
    }
    for (name, services) in &plan.services {
        let services = services.iter().cloned().collect::<Vec<_>>().join(", ");
        lines.push(format!("{name}  Can't build after removal  {services}"));
    }
    for name in &plan.unread_projects {
        lines.push(format!("{name}  Couldn't check all the services."));
    }
    lines
}

pub(crate) async fn run(args: AiBuilderArgs, format: Format) -> Result<ExitCode, Failure> {
    let request = args.action.request()?;
    let api = InProcess::from_kubeconfig(args.context.as_deref(), zeabur_api::Settings::default())
        .await
        .map_err(Failure::cannot_check)?;
    execute(&api, request, format).await
}

async fn execute(
    api: &InProcess,
    request: Option<(Request, bool)>,
    format: Format,
) -> Result<ExitCode, Failure> {
    let Some((request, apply)) = request else {
        let read: AiBuilderSettings = api.get(PATH).await.map_err(|e| Failure::from_problem(&e))?;
        report(&read, format, &settings(&read))?;
        return Ok(if read.error.is_some() {
            ExitCode::from(3)
        } else {
            ExitCode::SUCCESS
        });
    };
    let plan: AiBuilderPlan = api
        .post(&format!("{PATH}/plan"), &request)
        .await
        .map_err(|e| Failure::from_problem(&e))?;
    let lines = review(&plan, apply);
    if !apply {
        report(&plan, format, &lines)?;
        return Ok(ExitCode::SUCCESS);
    }
    output::info(&lines.join("\n"));
    let apply = ClusterSettingApply {
        setting: ClusterSetting::AiBuilder,
        writes: plan.writes,
    };
    let done: ClusterSettingApplied = api
        .post(APPLY, &apply)
        .await
        .map_err(|e| Failure::from_problem(&e))?;
    let saved = match request {
        Request::Set { .. } => "AI builder settings saved.",
        Request::Remove => "AI builder removed.",
    };
    report(&done, format, &[saved.to_owned()])?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::*;

    #[derive(clap::Parser)]
    struct Cli {
        #[command(flatten)]
        args: AiBuilderArgs,
    }

    #[test]
    fn a_key_is_never_an_argument_or_a_setting() {
        assert!(
            Cli::try_parse_from([
                "ai-builder",
                "set",
                "--provider",
                "a",
                "--model",
                "b",
                "--project",
                "c",
                "--key",
                "private"
            ])
            .is_err()
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.yaml");
        std::fs::write(&file, "provider: a\nmodel: b\nprojects: [c]\nkey: private").unwrap();
        let action = Cli::parse_from(["ai-builder", "set", "-f", file.to_str().unwrap()])
            .args
            .action;
        let error = action.request().unwrap_err();
        assert!(!error.detail.contains("private"));
        std::fs::write(&file, "provider: a\nmodel: b\nprojects: [c]").unwrap();
        let path = dir.path().join("credential");
        std::fs::write(&path, "private\n").unwrap();
        let action = Cli::parse_from([
            "ai-builder",
            "set",
            "-f",
            file.to_str().unwrap(),
            "--key-file",
            path.to_str().unwrap(),
        ])
        .args
        .action;
        let (request, apply) = action.request().unwrap().unwrap();
        assert!(!apply);
        assert!(!format!("{request:?}").contains("private"));
        assert!(matches!(request,Request::Set { key:Some(k), .. } if k == "private"));
    }

    fn api() -> (zeabur_kube::memory::MemoryCluster, InProcess) {
        use std::sync::Arc;

        use zeabur_kube::memory::{MemoryCluster, State};

        let cluster = MemoryCluster::new(State {
            namespaces: vec![
                serde_json::from_value(serde_json::json!({
                    "metadata":{"name":"blog","labels":{"zeabur.com/project":"true"}}
                }))
                .unwrap(),
            ],
            served: vec![zeabur_kube::ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "clusterbuilders",
                "ClusterBuilder",
                false,
            )],
            ..State::default()
        });
        let api = InProcess::new(zeabur_api::router(Arc::new(
            zeabur_api::access::SingleCluster(Arc::new(cluster.clone())),
        )));
        (cluster, api)
    }

    fn change(model: &str, enabled: bool) -> (Request, bool) {
        let settings = Settings {
            provider: "openai".into(),
            model: model.into(),
            base_url: None,
            projects: enabled.then(|| "blog".to_owned()).into_iter().collect(),
            use_api_key: false,
        };
        let key = enabled.then(|| "private-key".to_owned());
        (Request::Set { settings, key }, true)
    }

    #[tokio::test]
    async fn only_the_saved_secret_gets_the_key() {
        let (cluster, api) = api();
        let refused = execute(&api, Some(change("", true)), Format::Json)
            .await
            .unwrap_err();
        assert!(
            !serde_json::to_string(&refused)
                .unwrap()
                .contains("private-key")
        );
        assert_eq!(
            execute(&api, Some(change("example", true)), Format::Text)
                .await
                .unwrap(),
            ExitCode::SUCCESS
        );
        cluster
            .inspect(|s| {
                assert!(
                    s.secret_values
                        .values()
                        .any(|values| values.values().any(|v| v == b"private-key"))
                );
            })
            .unwrap();
    }

    #[tokio::test]
    async fn a_refused_save_writes_nothing_and_can_be_repeated() {
        let (cluster, api) = api();
        let saved = execute(&api, Some(change("a", true)), Format::Text).await;
        assert_eq!(saved.unwrap(), ExitCode::SUCCESS);
        cluster.update(|s| {
            s.admission_refusals.insert(
                "ClusterBuilder/agent".to_owned(),
                zeabur_core::problem::Status::new(403, "Forbidden", "no"),
            );
        });
        let before = cluster.inspect(|s| s.writes.len());
        let refused = execute(&api, Some(change("b", true)), Format::Text)
            .await
            .unwrap_err();
        assert_eq!(refused.kind, crate::failure::Kind::Failed);
        assert!(
            refused.detail.contains("ClusterBuilder agent"),
            "{}",
            refused.detail
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), before);
        cluster.update(|s| s.admission_refusals.clear());
        for enabled in [true, false] {
            let saved = execute(&api, Some(change("b", enabled)), Format::Text).await;
            assert_eq!(saved.unwrap(), ExitCode::SUCCESS);
            let keys = cluster.inspect(|s| s.secret_values.len()).unwrap();
            assert_eq!(keys == 0, !enabled);
        }
    }

    #[tokio::test]
    async fn only_apply_changes_the_cluster() {
        let (cluster, api) = api();
        let args = [
            "ai-builder",
            "set",
            "--provider",
            "openai",
            "--model",
            "example",
            "--no-projects",
        ];
        let command = |args: Vec<&str>| Cli::parse_from(args).args.action.request().unwrap();
        assert_eq!(
            execute(&api, command(args.to_vec()), Format::Json)
                .await
                .unwrap(),
            ExitCode::SUCCESS
        );
        assert!(cluster.inspect(|s| s.dynamic.is_empty()).unwrap());
        let mut apply = args.to_vec();
        apply.push("--apply");
        assert_eq!(
            execute(&api, command(apply), Format::Text).await.unwrap(),
            ExitCode::SUCCESS
        );
        let read: AiBuilderSettings = api.get(PATH).await.unwrap();
        assert!(settings(&read).join(" ").contains("example"));
        assert_eq!(
            execute(
                &api,
                command(vec!["ai-builder", "remove", "--apply"]),
                Format::Json,
            )
            .await
            .unwrap(),
            ExitCode::SUCCESS
        );
        assert!(cluster.inspect(|s| s.dynamic.is_empty()).unwrap());
    }
}
