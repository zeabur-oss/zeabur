//! `zeaburctl templates export`: what deploying a Zeabur Catalog template into a project writes,
//! the same objects the web interface's plan writes ([`zeabur_catalog::Catalog::export`]), from the
//! templates of Zeabur Catalog's API. The cluster is read only to say which components the
//! template needs and the cluster lacks.

use std::collections::BTreeMap;

use clap::Subcommand;
use serde::Deserialize;
use zeabur_api::cluster::templates::{Requirement, RequirementState};
use zeabur_catalog::{Catalog, RenderError, RenderOptions};

use crate::failure::{Failure, Kind};
use crate::in_process::InProcess;
use crate::output;

/// What to do with the catalogue's templates.
#[derive(Debug, clap::Args)]
pub(crate) struct TemplatesArgs {
    #[command(subcommand)]
    command: TemplatesCommand,
}

#[derive(Debug, Subcommand)]
enum TemplatesCommand {
    /// Print the objects that deploying a template into a project writes, the same ones the web
    /// interface writes, as YAML for `kubectl apply --server-side`.
    ///
    /// Give each required input with `--set`, `domain` and `clusterIssuer` included. Each run
    /// generates new values for the template's generated Secrets, so save one export and apply
    /// that file.
    Export(ExportArgs),
}

#[derive(Debug, clap::Args)]
struct ExportArgs {
    /// The template, by id, such as `miniflux`.
    template: String,
    /// The project to deploy into: its namespace.
    #[arg(long)]
    project: String,
    /// An input's value, as `<name>=<value>`; repeat it for each input. A template that routes a
    /// domain takes it as `domain`, and the cert-manager `ClusterIssuer` as `clusterIssuer`.
    #[arg(long = "set", value_parser = input)]
    inputs: Vec<(String, String)>,
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
}

fn input(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .ok_or_else(|| format!("{text} is not <name>=<value>"))
}

/// The part of `GET /api/v1/cluster/templates/{id}` this command reads.
#[derive(Debug, Deserialize)]
struct Requires {
    requires: Vec<Requirement>,
}

pub(crate) async fn run(args: &TemplatesArgs) -> Result<(), Failure> {
    let TemplatesCommand::Export(export) = &args.command;
    let (_, catalog) = crate::catalog::read(true)
        .await
        .map_err(Failure::unreachable)?;
    let text = text(export, &catalog).map_err(|error| failure(&error))?;
    warn_missing(export).await;
    output::report(&text);
    Ok(())
}

fn text(args: &ExportArgs, catalog: &Catalog) -> Result<String, RenderError> {
    let inputs: BTreeMap<String, String> = args.inputs.iter().cloned().collect();
    let objects = catalog.export(
        &args.template,
        &RenderOptions {
            namespace: &args.project,
            inputs: &inputs,
        },
    )?;
    objects
        .iter()
        .map(serde_saphyr::to_string)
        .collect::<Result<Vec<_>, _>>()
        .map(|documents| documents.join("---\n"))
        .map_err(|e| RenderError::Broken {
            template: args.template.clone(),
            detail: e.to_string(),
        })
}

/// The error: an input not given needs the person, and names the option that gives it.
fn failure(error: &RenderError) -> Failure {
    match error {
        RenderError::NoDomain | RenderError::NoClusterIssuer | RenderError::Missing(_) => {
            let name = error.input().unwrap_or_default();
            Failure::needs_input(format!("{error} Give it with --set {name}=<value>."))
        }
        RenderError::UnknownTemplate(_)
        | RenderError::UnknownInput(_)
        | RenderError::Namespace(_) => Failure::new(Kind::InvalidCommandLine, error.to_string()),
        RenderError::Generated(_) | RenderError::Invalid { .. } | RenderError::Broken { .. } => {
            Failure::failed(error.to_string())
        }
    }
}

/// Says on stderr which components the template needs that the cluster does not serve, with the
/// command that prints what installs each, and which ones it could not check.
async fn warn_missing(args: &ExportArgs) {
    let read = async {
        let api =
            InProcess::from_kubeconfig(args.context.as_deref(), zeabur_api::Settings::default())
                .await?;
        api.get::<Requires>(&format!("/api/v1/cluster/templates/{}", args.template))
            .await
            .map_err(|problem| problem.detail.clone())
    };
    match read.await {
        Ok(view) => {
            for line in missing(&view.requires) {
                output::info(&line);
            }
        }
        Err(error) => output::info(&format!(
            "zeaburctl: Could not read the requirements for {}. Check the cluster context and retry the export before installing. {error}",
            args.template
        )),
    }
}

fn missing(requires: &[Requirement]) -> Vec<String> {
    requires
        .iter()
        .filter_map(|r| match r.state {
            RequirementState::Installed => None,
            RequirementState::Missing => {
                let install = r.component.as_ref().map_or_else(
                    || {
                        format!(
                            "a component of {} (open Components in zeaburctl ui)",
                            r.capability
                        )
                    },
                    |id| format!("zeaburctl components export {id}"),
                );
                Some(format!(
                    "zeaburctl: this template needs {}, which the cluster does not have. Install \
                     it first: {install}",
                    r.name
                ))
            }
            RequirementState::Unknown => Some(format!(
                "zeaburctl: This template needs {}. The cluster API didn't report its installation status. Open Components in zeaburctl ui before installing.",
                r.name
            )),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Debug, Parser)]
    struct Cli {
        #[command(subcommand)]
        command: TemplatesCommand,
    }

    fn fixture() -> Catalog {
        Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0
    }

    fn text_of(args: &ExportArgs) -> Result<String, RenderError> {
        text(args, &fixture())
    }

    fn export(args: &[&str]) -> ExportArgs {
        let cli = Cli::try_parse_from(["templates", "export"].iter().chain(args)).unwrap();
        let TemplatesCommand::Export(export) = cli.command;
        export
    }

    #[test]
    fn export_refuses_a_missing_input_and_prints_the_given_ones() {
        let missing = text_of(&export(&["wordpress", "--project", "blog"])).unwrap_err();
        assert_eq!(missing, RenderError::NoDomain);
        let failure = failure(&missing);
        assert_eq!(failure.kind, Kind::NeedsInput);
        assert!(
            failure
                .detail
                .ends_with("Give it with --set domain=<value>."),
            "{}",
            failure.detail
        );
        let given = text_of(&export(&[
            "wordpress",
            "--project",
            "blog",
            "--set",
            "domain=blog.example.com",
            "--set",
            "clusterIssuer=letsencrypt",
            "--set",
            "adminEmail=me@example.com",
        ]))
        .unwrap();
        assert!(given.contains("namespace: blog"), "{given}");
        assert!(given.contains("blog.example.com"), "{given}");
        assert!(given.contains("me@example.com"), "{given}");
    }

    #[test]
    fn export_refuses_an_unknown_template_or_a_bad_input() {
        assert!(matches!(
            text_of(&export(&["nope", "--project", "blog"])),
            Err(RenderError::UnknownTemplate(_))
        ));
        assert!(
            Cli::try_parse_from(["templates", "export", "wordpress", "--set", "adminEmail"])
                .is_err()
        );
    }

    #[test]
    fn a_missing_component_names_its_install_and_an_unchecked_one_says_so() {
        let requires = [
            Requirement {
                capability: "certificates".to_owned(),
                component: Some("cert-manager".to_owned()),
                name: "cert-manager".to_owned(),
                state: RequirementState::Missing,
            },
            Requirement {
                capability: "ingress".to_owned(),
                component: Some("traefik".to_owned()),
                name: "Traefik".to_owned(),
                state: RequirementState::Installed,
            },
            Requirement {
                capability: "postgres".to_owned(),
                component: Some("cloudnative-pg".to_owned()),
                name: "CloudNativePG".to_owned(),
                state: RequirementState::Unknown,
            },
        ];
        let lines = missing(&requires);
        assert!(
            lines[0].contains("zeaburctl components export cert-manager"),
            "{lines:?}"
        );
        assert!(
            lines[1].contains("CloudNativePG")
                && lines[1].contains("zeaburctl ui")
                && lines[1].contains("API"),
            "{lines:?}"
        );
        assert!(!lines.iter().any(|l| l.contains("Traefik")), "{lines:?}");
    }
}
