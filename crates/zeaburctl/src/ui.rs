//! `zeaburctl ui`: the web interface on this machine, acting with the person's kubeconfig.

use zeabur_local::telemetry::{Connection, Local};
use zeabur_local::{ServiceError, Settings};

use crate::failure::{Failure, Kind};
use crate::output;

/// Options of `zeaburctl ui`.
#[derive(Debug, clap::Args)]
pub(crate) struct UiArgs {
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
    /// Print the link instead of opening a browser.
    #[arg(long)]
    no_browser: bool,
    /// The metrics store history is read from: a Service port serving the Prometheus HTTP API,
    /// as `namespace/name:port` (default: where Zeabur Catalog installs
    /// VictoriaMetrics).
    #[arg(long, env = "ZEABUR_METRICS_SERVICE")]
    metrics_service: Option<String>,
    /// The log store log history is read from: a Service port serving VictoriaLogs' HTTP API, as
    /// `namespace/name:port` (default: where Zeabur Catalog installs VictoriaLogs).
    #[arg(long, env = "ZEABUR_LOGS_SERVICE")]
    logs_service: Option<String>,
}

pub(crate) async fn run(args: &UiArgs) -> Result<(), Failure> {
    let settings = crate::in_process::settings(
        args.metrics_service.as_deref(),
        args.logs_service.as_deref(),
    )
    .map_err(|message| Failure::new(Kind::InvalidCommandLine, message))?;
    let telemetry = crate::telemetry::local();
    let served = serve(args, settings, &telemetry).await;
    telemetry.close().await;
    served
}

async fn serve(args: &UiArgs, settings: Settings, telemetry: &Local) -> Result<(), Failure> {
    let started = zeabur_local::start(args.context.as_deref(), settings, telemetry).await;
    telemetry.connected(
        started
            .as_ref()
            .map_or_else(ServiceError::connection, |_| Connection::Connected),
    );
    let running = started.map_err(|error| match error {
        ServiceError::Kubeconfig(_) => Failure::cannot_check(error.to_string()),
        ServiceError::Identity(_) => Failure::unreachable(error.to_string()),
        ServiceError::Listen(_) | ServiceError::Random(_) | ServiceError::Serve(_) => {
            Failure::failed(error.to_string())
        }
    })?;
    let url = running.url();
    output::info(&format!(
        "Zeabur is running on this machine as {}.\nOpen {url}\nPress Ctrl-C to stop.",
        running.username()
    ));
    if !args.no_browser {
        open_browser(url);
    }
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
    running
        .stop()
        .await
        .map_err(|error| Failure::failed(error.to_string()))
}

/// Opens `url` in the default browser; failing that, the printed link is enough.
fn open_browser(url: &str) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let opened = std::process::Command::new(program)
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok();
    if !opened {
        output::info("Could not open a browser. Open the link above.");
    }
}
