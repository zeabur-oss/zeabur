//! Review or save the AI builder through the in-process API.

use std::collections::BTreeSet;
use std::io::{IsTerminal as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use zeabur_api::cluster::ai_builder::{
    AiBuilderApplied, AiBuilderPlan, AiBuilderSettings, AiChange, AiIssue, AiOutcome, AiState,
};
use zeabur_api::page::Lang;

use crate::failure::Failure;
use crate::in_process::InProcess;
use crate::output::{self, Format};

const PATH: &str = "/api/v1/cluster/ai-builder";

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
        /// A project that can use the AI builder. Repeat it for each one; all others are turned
        /// off.
        #[arg(long, required_unless_present_any = ["file", "no_projects"])]
        project: Vec<String>,
        /// Turn off every project.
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Apply {
    request: Request,
    plan_id: String,
}

fn language() -> Lang {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    let mut headers = http::HeaderMap::new();
    if let Ok(value) = locale
        .split('.')
        .next()
        .unwrap_or_default()
        .replace('_', "-")
        .parse()
    {
        headers.insert(http::header::ACCEPT_LANGUAGE, value);
    }
    Lang::of(&headers)
}

const fn text(lang: Lang, en: &'static str, tw: &'static str, cn: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::ZhTw => tw,
        Lang::ZhCn => cn,
    }
}

fn key(path: &Path, lang: Lang) -> Result<String, Failure> {
    let failed = || {
        Failure::needs_input(text(
            lang,
            "Couldn't read the API key. Use a file or pipe the key to --key-file -.",
            "無法讀取 API 金鑰。請指定檔案，或用管線傳給 --key-file -。",
            "无法读取 API 密钥。请指定文件，或通过管道传给 --key-file -。",
        ))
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
    fn request(self, lang: Lang) -> Result<Option<(Request, bool)>, Failure> {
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
                        Failure::needs_input(text(
                            lang,
                            "Couldn't read the settings. Check the file and give the key separately with --key-file.",
                            "無法讀取設定。請檢查檔案，金鑰請另外用 --key-file 指定。",
                            "无法读取设置。请检查文件，用 --key-file 单独指定密钥。",
                        ))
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
                        key: key_file
                            .as_deref()
                            .map(|path| key(path, lang))
                            .transpose()?,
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

fn settings(read: &AiBuilderSettings, lang: Lang) -> Vec<String> {
    let mut lines = Vec::new();
    if read.error.is_some() {
        lines.push(
            text(
                lang,
                "Can't read the AI builder settings.",
                "無法檢視 AI 建置設定。",
                "无法查看 AI 构建设置。",
            )
            .to_owned(),
        );
    } else if read.installed == Some(false) {
        lines.push(
            text(
                lang,
                "Zeabur Builder isn't installed.",
                "還沒安裝 Zeabur Builder。",
                "还没安装 Zeabur Builder。",
            )
            .to_owned(),
        );
    } else if let Some(agent) = &read.agent {
        lines.push(format!(
            "{}  {}  {}  {}",
            agent.provider.as_deref().unwrap_or_default(),
            agent.model.as_deref().unwrap_or_default(),
            read.base_url.as_deref().unwrap_or_default(),
            read.sign_in.as_deref().unwrap_or_default()
        ));
        if !agent
            .conditions
            .iter()
            .any(|condition| condition.type_ == "Ready")
        {
            lines.push(text(lang, "Checking…", "正在檢查…", "正在检查…").to_owned());
        }
        for c in &agent.conditions {
            lines.push(format!(
                "{}  {}  {}",
                c.type_,
                c.status,
                c.reason.as_deref().unwrap_or_default()
            ));
        }
    } else {
        lines.push(
            text(
                lang,
                "The AI builder isn't set up.",
                "還沒設定 AI 建置。",
                "还没设置 AI 构建。",
            )
            .to_owned(),
        );
    }
    if !read.can_change {
        lines.push(format!(
            "{}  {}",
            text(lang, "Read only", "唯讀", "只读"),
            read.managed_by.map_or("", |tool| tool.name())
        ));
    }
    for p in &read.projects {
        let state = match p.state {
            AiState::On => text(lang, "On", "已開啟", "已开启"),
            AiState::Off => text(lang, "Off", "已關閉", "已关闭"),
            AiState::NotSetUp => text(lang, "Not set up", "還沒設定", "还没设置"),
            AiState::Unknown => text(lang, "Unknown", "無法確認", "无法确认"),
        };
        lines.push(format!("{}  {state}", p.project));
    }
    lines
}

fn review(plan: &AiBuilderPlan, lang: Lang, apply: bool) -> Vec<String> {
    let mut lines = vec![if apply {
        text(lang, "Changes to apply", "即將套用的變更", "即将应用的变更").to_owned()
    } else {
        text(
            lang,
            "Review the changes. Add --apply to save.",
            "請檢查變更，加上 --apply 才會儲存。",
            "请检查变更，加上 --apply 才会保存。",
        )
        .to_owned()
    }];
    for w in &plan.writes {
        if w.target.namespace.is_empty() {
            lines.push(w.after_yaml.clone().unwrap_or_else(|| {
                text(
                    lang,
                    "Remove the AI builder",
                    "移除 AI 建置設定",
                    "移除 AI 构建设置",
                )
                .to_owned()
            }));
        }
    }
    for row in &plan.projects {
        let change = match row.change {
            AiChange::Enable => text(lang, "Turn on", "開啟", "开启"),
            AiChange::Disable => text(
                lang,
                "Turn off and delete the key",
                "關閉並刪除金鑰",
                "关闭并删除密钥",
            ),
            AiChange::Replace => text(lang, "Replace the key", "更換金鑰", "替换密钥"),
            AiChange::CleanUp => text(
                lang,
                "Delete unused keys",
                "刪除不再使用的金鑰",
                "删除不再使用的密钥",
            ),
            AiChange::KeepOn => text(lang, "Keep on", "維持開啟", "保持开启"),
            AiChange::KeepOff => text(lang, "Keep off", "維持關閉", "保持关闭"),
            AiChange::Unknown => "",
        };
        lines.push(format!(
            "{}  {}",
            row.project,
            row.problem.map_or(change, |e| e.message(lang))
        ));
    }
    for (name, services) in &plan.services {
        lines.push(format!(
            "{name}  {}  {}",
            text(
                lang,
                "Can't build after removal",
                "移除後無法建置",
                "移除后无法构建"
            ),
            services.iter().cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    for name in &plan.unread_projects {
        lines.push(format!(
            "{name}  {}",
            text(
                lang,
                "Couldn't check all the services.",
                "無法確認所有受影響的服務。",
                "无法确认所有受影响的服务。"
            )
        ));
    }
    lines
}

fn results(done: &AiBuilderApplied, lang: Lang, removing: bool) -> Vec<String> {
    let mut lines = Vec::new();
    match done.builder_problem {
        Some(issue) => {
            if removing {
                lines.push(
                    text(
                        lang,
                        "Project keys were kept.",
                        "已保留專案金鑰。",
                        "项目密钥已保留。",
                    )
                    .to_owned(),
                );
            } else if !matches!(
                issue,
                AiIssue::Unknown | AiIssue::StagingFailed | AiIssue::Changed
            ) {
                lines.push(
                    text(
                        lang,
                        "The AI builder hasn't changed.",
                        "AI 建置設定沒有變更。",
                        "AI 构建设置没有变更。",
                    )
                    .to_owned(),
                );
            }
            lines.push(issue.message(lang).to_owned());
        }
        None => {
            lines.push(
                if removing {
                    text(
                        lang,
                        "AI builder removed.",
                        "已移除 AI 建置設定。",
                        "已移除 AI 构建设置。",
                    )
                } else {
                    text(
                        lang,
                        "AI builder settings saved.",
                        "已儲存 AI 建置設定。",
                        "已保存 AI 构建设置。",
                    )
                }
                .to_owned(),
            );
            if done.projects.iter().any(|row| {
                row.problem
                    .is_some_and(|e| !matches!(e, AiIssue::ForeignSecret))
            }) {
                lines.push(
                    if removing {
                        text(
                            lang,
                            "Run remove again to finish deleting keys.",
                            "請再執行一次 remove，刪除剩下的金鑰。",
                            "请重新运行 remove 删除剩余密钥。",
                        )
                    } else {
                        text(
                            lang,
                            "Run set again without --key-file to finish deleting unused keys.",
                            "請再執行一次 set，不用加 --key-file，就會刪除不再使用的金鑰。",
                            "请再运行一次 set，不用加 --key-file，就会删除不再使用的密钥。",
                        )
                    }
                    .to_owned(),
                );
            }
        }
    }
    for row in &done.projects {
        let result = match row.outcome {
            AiOutcome::Staged => text(
                lang,
                "New key stored, but it may not be in use yet. Run get before you try again.",
                "已存入新金鑰，但可能還沒開始使用。重試前請先執行 get。",
                "已存入新密钥，但可能还没开始使用。重试前请先运行 get。",
            ),
            AiOutcome::Kept => text(lang, "Key kept", "已保留金鑰", "已保留密钥"),
            AiOutcome::Updated => text(lang, "Key updated", "已更新金鑰", "已更新密钥"),
            AiOutcome::OldKey => text(
                lang,
                "Still has an unused key",
                "還有不再使用的金鑰",
                "还有不再使用的密钥",
            ),
            AiOutcome::StillOff => text(lang, "Still off", "仍未開啟", "仍未开启"),
            AiOutcome::TurnedOff => text(lang, "Turned off", "已關閉", "已关闭"),
            AiOutcome::StillOn => text(lang, "Still on", "仍然開啟", "仍然开启"),
            AiOutcome::Unknown => text(lang, "Unknown", "無法確認", "无法确认"),
        };
        lines.push(format!(
            "{}  {result}  {}",
            row.project,
            row.problem.map_or("", |e| e.message(lang))
        ));
    }
    lines
}

pub(crate) async fn run(args: AiBuilderArgs, format: Format) -> Result<ExitCode, Failure> {
    let lang = language();
    let request = args.action.request(lang)?;
    let api = InProcess::from_kubeconfig(args.context.as_deref(), zeabur_api::Settings::default())
        .await
        .map_err(Failure::cannot_check)?
        .with_language(lang);
    execute(&api, request, format, lang).await
}

async fn execute(
    api: &InProcess,
    request: Option<(Request, bool)>,
    format: Format,
    lang: Lang,
) -> Result<ExitCode, Failure> {
    let Some((request, apply)) = request else {
        let read: AiBuilderSettings = api.get(PATH).await.map_err(|e| Failure::from_problem(&e))?;
        report(&read, format, &settings(&read, lang))?;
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
    let lines = review(&plan, lang, apply);
    if !apply {
        report(&plan, format, &lines)?;
        return Ok(ExitCode::SUCCESS);
    }
    output::info(&lines.join("\n"));
    let removing = matches!(request, Request::Remove);
    let input = Apply {
        request,
        plan_id: plan.id,
    };
    let done: AiBuilderApplied = api
        .post(&format!("{PATH}/apply"), &input)
        .await
        .map_err(|e| Failure::from_problem(&e))?;
    report(&done, format, &results(&done, lang, removing))?;
    Ok(if done.builder_problem.is_some() {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    })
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
        let error = action.request(Lang::En).unwrap_err();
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
        let (request, apply) = action.request(Lang::En).unwrap().unwrap();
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

    #[tokio::test]
    async fn only_the_saved_secret_gets_the_key() {
        let (cluster, api) = api();
        let request = |model: &str| {
            Some((
                Request::Set {
                    settings: Settings {
                        provider: "openai".into(),
                        model: model.into(),
                        base_url: None,
                        projects: ["blog".to_owned()].into(),
                        use_api_key: false,
                    },
                    key: Some("private-key".into()),
                },
                true,
            ))
        };
        let refused = execute(&api, request(""), Format::Json, Lang::En)
            .await
            .unwrap_err();
        assert!(
            !serde_json::to_string(&refused)
                .unwrap()
                .contains("private-key")
        );
        assert_eq!(
            execute(&api, request("example"), Format::Text, Lang::En)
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
        let command = |args: Vec<&str>| {
            Cli::parse_from(args)
                .args
                .action
                .request(Lang::ZhTw)
                .unwrap()
        };
        assert_eq!(
            execute(&api, command(args.to_vec()), Format::Json, Lang::ZhTw)
                .await
                .unwrap(),
            ExitCode::SUCCESS
        );
        assert!(cluster.inspect(|s| s.dynamic.is_empty()).unwrap());
        let mut apply = args.to_vec();
        apply.push("--apply");
        assert_eq!(
            execute(&api, command(apply), Format::Text, Lang::ZhTw)
                .await
                .unwrap(),
            ExitCode::SUCCESS
        );
        let read: AiBuilderSettings = api.get(PATH).await.unwrap();
        assert!(settings(&read, Lang::ZhCn).join(" ").contains("example"));
        assert_eq!(
            execute(
                &api,
                command(vec!["ai-builder", "remove", "--apply"]),
                Format::Json,
                Lang::En,
            )
            .await
            .unwrap(),
            ExitCode::SUCCESS
        );
        assert!(cluster.inspect(|s| s.dynamic.is_empty()).unwrap());
    }
}
