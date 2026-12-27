//! Read a component plan or export its installation instructions.

mod status;
use clap::{Subcommand, ValueEnum};
pub(crate) use status::{finding, read};
use zeabur_catalog::api::Snapshot;
use zeabur_catalog::install::{InstallError, InstallFormat, guide};

use crate::failure::{Failure, Kind};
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
    /// Inspect the current plan without applying it (cluster administrators only).
    Status(status::Args),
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

pub(crate) async fn run(args: &ComponentsArgs, format: output::Format) -> Result<(), Failure> {
    let export = match &args.command {
        ComponentsCommand::Status(args) => return status::run(args, format).await,
        ComponentsCommand::Export(export) => export,
    };
    let (snapshot, _) = crate::catalog::read(false)
        .await
        .map_err(Failure::unreachable)?;
    let text = text(export, &snapshot).map_err(|error| {
        let kind = if matches!(error, InstallError::UnknownComponent(_)) {
            Kind::InvalidCommandLine
        } else {
            Kind::Failed
        };
        Failure::new(kind, error.to_string())
    })?;
    output::report(&text);
    Ok(())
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
        let text = guide(file)?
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
        let ComponentsCommand::Export(export) = cli.command else {
            unreachable!()
        };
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
    fn exported_commands_warn_before_updating_velero() {
        for format in ["helm", "helmchart", "flux", "argocd"] {
            let commands = text_of(&export(&["velero", "--format", format])).unwrap();
            assert!(
                commands.lines().any(|line| line.strip_prefix("# ")
                    == Some(zeabur_catalog::install::VELERO_LOCATION))
            );
        }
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
        let script = text_of(&export(&["victoria-metrics", "--format", "helm"])).unwrap();
        assert!(script.contains("kubectl apply --server-side"), "{script}");
        assert!(script.contains("kind: VMRule"), "{script}");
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
