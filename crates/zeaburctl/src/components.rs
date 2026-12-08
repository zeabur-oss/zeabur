//! `zeaburctl components export`: Zeabur Catalog components' manifests or Helm commands, to
//! install them on a cluster. The text comes from Zeabur Catalog's API
//! ([`zeabur_catalog::install`]), and ends with the objects Zeabur adds to the component; no
//! cluster is read.

use std::process::ExitCode;

use clap::{Subcommand, ValueEnum};
use zeabur_catalog::api::Snapshot;
use zeabur_catalog::install::{InstallError, InstallFormat, guide};
use zeabur_catalog::zeabur::Site;

use crate::output;

/// What to do with the catalogue's components.
#[derive(Debug, clap::Args)]
pub(crate) struct ComponentsArgs {
    #[command(subcommand)]
    command: ComponentsCommand,
}

#[derive(Debug, Subcommand)]
enum ComponentsCommand {
    /// Print what installs one or more components, with the catalogue's pinned versions and
    /// values. Apply it with kubectl, or commit it to the repository a GitOps tool watches.
    ///
    /// Values the component asks for show as `<name>` placeholders; replace them first. Zeabur's
    /// own objects for the component (its alert rules, Zeabur Proxy's access to the logs) come
    /// last; apply them once the component is installed.
    Export(ExportArgs),
}

#[derive(Debug, clap::Args)]
struct ExportArgs {
    /// The components, by id, such as `cert-manager`, printed one after another.
    #[arg(required = true)]
    components: Vec<String>,
    /// `helmchart`: K3s/RKE2 `HelmChart` objects, which helm-controller installs. `helm`: shell
    /// commands with `helm upgrade --install`. `flux`: Flux sources and `HelmRelease` objects.
    /// `argocd`: Argo CD `Application` objects.
    #[arg(long, value_enum, default_value_t = Format::Helmchart)]
    format: Format,
    /// The namespace Zeabur runs in, which Zeabur's objects admit.
    #[arg(long, default_value = "zeabur")]
    zeabur_namespace: String,
    /// The URL people open Zeabur at, such as `https://zeabur.example.com`, which the
    /// notifications in Zeabur's alert rules link to.
    #[arg(long, default_value = "")]
    public_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Helmchart,
    Helm,
    Flux,
    Argocd,
}

impl Format {
    const fn install(self) -> InstallFormat {
        match self {
            Self::Helmchart => InstallFormat::K3s,
            Self::Helm => InstallFormat::Helm,
            Self::Flux => InstallFormat::Flux,
            Self::Argocd => InstallFormat::ArgoCd,
        }
    }
}

pub(crate) async fn run(args: &ComponentsArgs) -> ExitCode {
    let ComponentsCommand::Export(export) = &args.command;
    let text = crate::catalog::read(false)
        .await
        .and_then(|(snapshot, _)| text(export, &snapshot).map_err(|e| e.to_string()));
    match text {
        Ok(text) => {
            output::report(&text);
            ExitCode::SUCCESS
        }
        Err(error) => {
            output::error(&error);
            ExitCode::FAILURE
        }
    }
}

fn text(args: &ExportArgs, snapshot: &Snapshot) -> Result<String, InstallError> {
    let format = args.format.install();
    let separator = if args.format == Format::Helm {
        "\n"
    } else {
        "---\n"
    };
    let mut out = String::new();
    for component in &args.components {
        let file = snapshot
            .components
            .get(component)
            .ok_or_else(|| InstallError::UnknownComponent(component.clone()))?;
        let site = Site {
            namespace: &args.zeabur_namespace,
            public_url: &args.public_url,
        };
        let text = guide(file, site)?
            .formats
            .into_iter()
            .find(|f| f.format == format)
            .map_or_default(|f| f.text);
        if !out.is_empty() && !out.ends_with(separator) {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(separator);
        }
        out.push_str(&text);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Debug, Parser)]
    struct Cli {
        #[command(subcommand)]
        command: ComponentsCommand,
    }

    fn fixture() -> Snapshot {
        zeabur_catalog::api::fixture().unwrap()
    }

    fn text_of(args: &ExportArgs) -> Result<String, InstallError> {
        text(args, &fixture())
    }

    fn export(args: &[&str]) -> ExportArgs {
        let cli = Cli::try_parse_from(["components", "export"].iter().chain(args)).unwrap();
        let ComponentsCommand::Export(export) = cli.command;
        export
    }

    #[test]
    fn export_prints_helm_charts_by_default_and_helm_commands_on_request() {
        let charts = text_of(&export(&["cert-manager"])).unwrap();
        assert!(charts.contains("kind: HelmChart"), "{charts}");
        let commands = text_of(&export(&["cert-manager", "--format", "helm"])).unwrap();
        assert!(commands.contains("helm upgrade --install"), "{commands}");
    }

    #[test]
    fn export_prints_each_component_named() {
        let both = text_of(&export(&["cert-manager", "keel"])).unwrap();
        let one = |c: &str| text_of(&export(&[c])).unwrap();
        assert!(both.contains(&one("cert-manager")), "{both}");
        assert!(both.contains(&one("keel")), "{both}");
        assert!(
            text_of(&export(&["cert-manager", "nope"])).is_err(),
            "an unknown one fails the whole export"
        );
    }

    #[test]
    fn export_adds_zeaburs_objects_in_each_format() {
        let rules = text_of(&export(&["victoria-metrics"])).unwrap();
        assert!(rules.contains("kind: VMRule"), "{rules}");
        let policy = text_of(&export(&[
            "victoria-logs",
            "--format",
            "helm",
            "--zeabur-namespace",
            "platform",
        ]))
        .unwrap();
        assert!(policy.contains("kubectl apply --server-side"), "{policy}");
        assert!(
            policy.contains("kubernetes.io/metadata.name: platform"),
            "{policy}"
        );
        let none = text_of(&export(&["cert-manager"])).unwrap();
        assert!(!none.contains("Zeabur's objects"), "{none}");
    }

    #[test]
    fn export_refuses_an_unknown_component_and_the_old_profile_flag() {
        assert!(matches!(
            text_of(&export(&["nope"])),
            Err(InstallError::UnknownComponent(_))
        ));
        assert!(
            Cli::try_parse_from(["components", "export", "cert-manager", "--profile", "huge"])
                .is_err()
        );
    }
}
