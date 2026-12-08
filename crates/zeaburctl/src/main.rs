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

mod answer;
mod catalog;
mod components;
mod doctor;
mod forward;
mod in_process;
mod output;
mod pack;
mod plan;
mod telemetry;
mod templates;
mod ui;
mod up;
mod update;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Kubernetes made simple and secure by default.
#[derive(Debug, Parser)]
#[command(version)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Open the web interface on this machine, with your current kubeconfig context.
    Ui(ui::UiArgs),
    /// Check the cluster version, the Zeabur Identity setup and the components Zeabur Catalog
    /// recommends.
    ///
    /// Exit codes, as monitoring plugins (Nagios) use them: 0 when
    /// all is well, 1 for a warning, 2 for something critical, 3 when the cluster cannot be
    /// reached or a check cannot run. An invalid command line also exits 2.
    Doctor(doctor::DoctorArgs),
    /// Upload a folder to a service that builds one, and build it.
    ///
    /// The files `.gitignore` and `.dockerignore` leave out are not sent. The service is made when
    /// it does not exist. zeaburctl acts with your kubeconfig through the Kubernetes API, and
    /// forwards a port to the registry when only the cluster reaches it, which needs `get
    /// services`, `list endpointslices` and `get` and `create` on `pods/portforward` in the
    /// registry's namespace.
    Up(up::UpArgs),
    /// Print Zeabur Catalog components' manifests or Helm commands, to install them on a
    /// cluster.
    ///
    /// To change the values of a component Zeabur installed, set them under Values in its
    /// Manage dialog, or in `spec.values` of the `HelmChartConfig` with the chart's name in
    /// `kube-system`. Zeabur keeps that `HelmChartConfig`. Don't edit the `HelmChart`: Zeabur
    /// writes it again on the next install or upgrade.
    Components(components::ComponentsArgs),
    /// Print what deploying a Zeabur Catalog template into a project writes.
    Templates(templates::TemplatesArgs),
    /// Plan a change to a project and save it: the writes it makes, as the web interface shows
    /// them before it applies. Nothing is written.
    Plan(plan::PlanArgs),
    /// Apply a plan `zeaburctl plan` saved: send its writes back unchanged. The server refuses a
    /// plan that no longer matches the cluster; plan again then.
    Apply(plan::ApplyArgs),
    /// Manage the ID that zeaburctl ui keeps for the experience program.
    Telemetry(telemetry::TelemetryArgs),
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    // Every command holds the kubeconfig's credential in memory.
    if let Err(error) = zeabur_core::secret::forbid_core_dumps() {
        output::error(&format!("core dumps stay possible: {error}"));
    }
    let check = update::Check::start();
    let code = match args.command {
        Command::Ui(ui_args) => ui::run(&ui_args).await,
        Command::Doctor(doctor_args) => doctor::run(&doctor_args).await,
        Command::Up(up_args) => up::run(&up_args).await,
        Command::Components(components_args) => components::run(&components_args).await,
        Command::Templates(templates_args) => templates::run(&templates_args).await,
        Command::Plan(plan_args) => plan::plan(&plan_args).await,
        Command::Apply(apply_args) => plan::apply(&apply_args).await,
        Command::Telemetry(telemetry_args) => telemetry::run(&telemetry_args),
    };
    if let Some(check) = check {
        check.finish();
    }
    code
}
