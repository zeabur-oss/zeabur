//! `zeaburctl`: the command-line tool for people using a cluster.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

mod ai_builder;
mod answer;
mod catalog;
mod components;
mod doctor;
mod failure;
mod forward;
mod in_process;
mod lint;
mod output;
mod pack;
mod page;
mod sentences;
mod telemetry;
mod templates;
mod ui;
mod up;
mod update;

use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{Parser, Subcommand};

use crate::failure::{Failure, Kind};
use crate::output::Format;

/// Kubernetes made simple and secure by default.
#[derive(Debug, Parser)]
#[command(
    version,
    after_help = "Docs, as Markdown for agents: https://oss.zeabur.com/llms.txt"
)]
struct Args {
    /// How to print the result and errors. `json`: one JSON document on stdout, and an error as
    /// one JSON object on stderr.
    #[arg(long, global = true, value_enum, default_value_t = Format::Text)]
    output: Format,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// View, set or remove the AI builder.
    AiBuilder(ai_builder::AiBuilderArgs),
    /// Open the web interface on this machine, with your current kubeconfig context.
    Ui(ui::UiArgs),
    /// Check the cluster version, the Zeabur Identity setup and the components Zeabur Catalog
    /// recommends.
    ///
    /// Exit codes, as monitoring plugins (Nagios) use them: 0 when all is well, 1 for a warning,
    /// 2 for something critical, 3 when the cluster cannot be reached or a check cannot run. An
    /// invalid command line also exits 2.
    Doctor(doctor::DoctorArgs),
    /// List what a namespace and the cluster are missing, and why services fail.
    ///
    /// Reads one namespace, or every namespace you can read, with your kubeconfig. It changes
    /// nothing. Zeabur doesn't need to be installed, and a namespace doesn't need to be a project.
    ///
    /// Exit codes: 0 when there is at most advice, 1 for a warning, 2 when a service fails, 3 when
    /// the cluster can't be reached or nothing could be read, 4 when you can't list namespaces and
    /// name none, 5 when nothing worse than advice was found but not everything was checked. An
    /// invalid command line also exits 2.
    Lint(lint::LintArgs),
    /// Upload a folder to a service that builds one, and build it.
    ///
    /// The files `.gitignore` and `.dockerignore` leave out are not sent. The service is made when
    /// it does not exist. zeaburctl acts with your kubeconfig through the Kubernetes API, and
    /// forwards a port to the registry when only the cluster reaches it, which needs `get
    /// services`, `list endpointslices` and `get` and `create` on `pods/portforward` in the
    /// registry's namespace.
    Up(up::UpArgs),
    /// Inspect a component or print its installation instructions.
    ///
    /// To change the values of a component Zeabur installed, set them under Values in its
    /// Manage dialog, or in `spec.values` of the `HelmChartConfig` with the chart's name in
    /// `kube-system`. Zeabur keeps that `HelmChartConfig`. Don't edit the `HelmChart`: Zeabur
    /// writes it again on the next install or upgrade.
    Components(components::ComponentsArgs),
    /// Print what deploying a Zeabur Catalog template into a project writes.
    Templates(templates::TemplatesArgs),
    /// Manage the ID that zeaburctl ui keeps for the experience program.
    Telemetry(telemetry::TelemetryArgs),
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(error) => return usage_failure(&error, json_requested(std::env::args())),
    };
    // Every command holds the kubeconfig's credential in memory.
    if let Err(error) = zeabur_core::secret::forbid_core_dumps() {
        output::error(&format!("core dumps stay possible: {error}"));
    }
    let format = args.output;
    // A notice would follow the one JSON object an agent reads on stderr.
    let check = (format == Format::Text)
        .then(update::Check::start)
        .flatten();
    let page = page_of(&args.command);
    let code = run(args.command, format).await.unwrap_or_else(|failure| {
        let failure = match page {
            Some(page) => failure.with_next(page),
            None => failure,
        };
        failure.report(format)
    });
    if let Some(check) = check {
        check.finish();
    }
    code
}

async fn run(command: Command, format: Format) -> Result<ExitCode, Failure> {
    let done = match command {
        Command::AiBuilder(args) => return ai_builder::run(args, format).await,
        Command::Ui(ui_args) => ui::run(&ui_args).await,
        Command::Doctor(doctor_args) => return doctor::run(&doctor_args, format).await,
        Command::Lint(lint_args) => return lint::run(&lint_args, format).await,
        Command::Up(up_args) => up::run(&up_args, format).await,
        Command::Components(components_args) => components::run(&components_args, format).await,
        Command::Templates(templates_args) => templates::run(&templates_args).await,
        Command::Telemetry(telemetry_args) => telemetry::run(&telemetry_args),
    };
    done.map(|()| ExitCode::SUCCESS)
}

/// The docs page that explains `command`, named in `next` when it fails.
const fn page_of(command: &Command) -> Option<&'static str> {
    match command {
        Command::Doctor(_) | Command::Lint(_) => Some(page::KUBECTL),
        Command::Up(_) => Some(page::UPLOAD),
        Command::Components(_) => Some(page::COMPONENTS),
        Command::Templates(_) => Some(page::TEMPLATES),
        Command::Ui(_) | Command::Telemetry(_) | Command::AiBuilder(_) => None,
    }
}

/// Reports a command line clap rejects. Help and version go to stdout with exit code 0; a missing
/// required value needs the person (exit code 4); anything else is an invalid command line.
fn usage_failure(error: &clap::Error, json: bool) -> ExitCode {
    if !error.use_stderr() {
        error.exit();
    }
    let kind = if error.kind() == ErrorKind::MissingRequiredArgument {
        Kind::NeedsInput
    } else {
        Kind::InvalidCommandLine
    };
    if !json {
        output::info(error.to_string().trim_end());
        return ExitCode::from(kind.exit_code());
    }
    let message = error.to_string();
    let detail = message
        .lines()
        .take_while(|line| !line.is_empty())
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ");
    let detail = detail.strip_prefix("error: ").unwrap_or(&detail);
    Failure::new(kind, detail)
        .with_next(page::ZEABURCTL)
        .report(Format::Json)
}

/// Whether the arguments ask for `--output json`; clap cannot say when parsing failed.
fn json_requested(args: impl Iterator<Item = String>) -> bool {
    let mut previous_is_output = false;
    for arg in args {
        if arg == "--output=json" || (previous_is_output && arg == "json") {
            return true;
        }
        previous_is_output = arg == "--output";
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> impl Iterator<Item = String> {
        line.split(' ')
            .map(str::to_owned)
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn json_is_requested_in_either_spelling() {
        assert!(json_requested(args("zeaburctl up --output json")));
        assert!(json_requested(args("zeaburctl --output=json up")));
        assert!(!json_requested(args("zeaburctl up --service json")));
        assert!(!json_requested(args("zeaburctl doctor")));
    }

    #[test]
    fn output_is_one_flag_for_every_command() {
        let parsed = Args::try_parse_from(args(
            "zeaburctl components status cert-manager --action remove --output json",
        ))
        .unwrap();
        assert_eq!(parsed.output, Format::Json);
        let parsed = Args::try_parse_from(args("zeaburctl doctor --output json")).unwrap();
        assert_eq!(parsed.output, Format::Json);
        let parsed = Args::try_parse_from(args("zeaburctl --output json up")).unwrap();
        assert_eq!(parsed.output, Format::Json);
    }
}
