//! `zeaburctl guide`: the steps and rules for an agent, compiled into the binary so they match its
//! version.

use std::process::ExitCode;

use clap::ValueEnum;

use crate::output;

/// Options of `zeaburctl guide`.
#[derive(Debug, clap::Args)]
pub(crate) struct GuideArgs {
    /// The topic to print. Without one, print the topics and the rules.
    #[arg(value_enum)]
    topic: Option<Topic>,
}

/// A topic of the guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Topic {
    /// Install Zeabur OSS on a new server or in an existing cluster.
    Install,
    /// Deploy a Zeabur Catalog template or a YAML file into a project.
    Deploy,
    /// Upload a folder to a service and build it.
    Upload,
    /// Install a cluster component, such as cert-manager.
    Components,
    /// Change an object that you did not deploy.
    Change,
    /// Check the cluster's health and the versions.
    Check,
    /// What the commands print, and their exit codes.
    Output,
}

impl Topic {
    /// The topic's Markdown.
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Install => include_str!("../guide/install.md"),
            Self::Deploy => include_str!("../guide/deploy.md"),
            Self::Upload => include_str!("../guide/upload.md"),
            Self::Components => include_str!("../guide/components.md"),
            Self::Change => include_str!("../guide/change.md"),
            Self::Check => include_str!("../guide/check.md"),
            Self::Output => include_str!("../guide/output.md"),
        }
    }
}

/// The rules for every task, printed by `zeaburctl guide`.
pub(crate) const RULES: &str = include_str!("../guide/rules.md");

pub(crate) fn run(args: &GuideArgs) -> ExitCode {
    match args.topic {
        Some(topic) => output::report(topic.text()),
        None => output::report(&index()),
    }
    ExitCode::SUCCESS
}

/// The version, the topics with one line each, and the rules.
fn index() -> String {
    let topics: Vec<String> = Topic::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|value| {
            let help = value.get_help().map_or_default(ToString::to_string);
            format!("  {:<11} {help}", value.get_name())
        })
        .collect();
    format!(
        "zeaburctl {}: deploy, change and check Zeabur OSS on a Kubernetes cluster, with the \
         person's own kubeconfig.\n\nTopics (zeaburctl guide <topic>):\n{}\n\n{RULES}",
        env!("CARGO_PKG_VERSION"),
        topics.join("\n"),
    )
}
