//! A Git repository's address as Zeabur Builder reads it, for the forms that take one.
//!
//! The web interface asks for each address the person types (after a short pause) and for each
//! address a service already builds from, so the rules stay in [`zeabur_plan::parse_repository`].
//!
//! `POST /projects/{p}/git/inspect` says whether a public repository on GitHub has a `Dockerfile`,
//! so the form can choose how to build it. Only a person who may create Deployments in the project
//! makes Zeabur ask, and Zeabur asks only the GitHub it is set up with
//! ([`GitHubSettings`](crate::settings::GitHubSettings)), never the address the person typed. A
//! repository Zeabur cannot look into is an answer, not an error: the person then chooses.

use axum::extract::{RawQuery, State};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::github::GitHub;
use crate::handlers::{AppState, Person};
use crate::images::{ExposedPort, may_deploy};
use crate::projects::deploy_keys;
use crate::settings::GitHubSettings;

/// The query of [`repository`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct RepositoryQuery {
    /// `https://host/owner/repo(.git)`, `git@host:owner/repo.git` or
    /// `ssh://git@host/owner/repo.git`.
    url: String,
}

/// A repository address, read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitRepository {
    /// The host, lowercase, with `:port` when the address names one.
    pub host: String,
    /// `owner/repo`, or deeper for GitLab groups.
    pub path: String,
    /// The SSH host a deploy key for the repository is for, with `:port` from an `ssh://` URL.
    pub deploy_key_host: String,
    /// Zeabur pins the host keys of `deployKeyHost`, so the person need not give them.
    pub pinned_host_keys: bool,
    /// The command that prints the host keys of `deployKeyHost` in the types Zeabur Builder takes.
    pub keyscan_command: String,
    /// Where the host takes a deploy key for the repository, for GitHub and GitLab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deploy_key_page: Option<String>,
    /// The user name the host takes with an access token as the password, for GitHub and GitLab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_user: Option<String>,
}

/// What the forms show of an address, or nothing for an address Zeabur Builder does not take.
#[must_use]
pub fn read(url: &str) -> Option<GitRepository> {
    let repository = zeabur_plan::parse_repository(url)?;
    let deploy_key_host = zeabur_plan::deploy_key_host(url)?;
    let (name, port) = deploy_keys::split_port(&deploy_key_host)?;
    let keyscan_command = match port {
        22 => format!("ssh-keyscan -t ed25519,ecdsa {name}"),
        port => format!("ssh-keyscan -t ed25519,ecdsa -p {port} {name}"),
    };
    let (deploy_key_page, token_user) = match repository.host.as_str() {
        "github.com" => (
            Some(format!(
                "https://github.com/{}/settings/keys/new",
                repository.path
            )),
            Some("x-access-token"),
        ),
        "gitlab.com" => (
            Some(format!(
                "https://gitlab.com/{}/-/settings/repository#js-deploy-keys-settings",
                repository.path
            )),
            Some("oauth2"),
        ),
        _ => (None, None),
    };
    Some(GitRepository {
        pinned_host_keys: deploy_keys::pinned(&deploy_key_host),
        host: repository.host,
        path: repository.path,
        deploy_key_host,
        keyscan_command,
        deploy_key_page,
        token_user: token_user.map(str::to_owned),
    })
}

/// Reads a repository address as Zeabur Builder does: its host and path, and what a deploy key or
/// an access token for it needs. Nothing is fetched; `422` for an address Zeabur Builder does not
/// take.
#[utoipa::path(get, path = "/api/v1/git/repository", tag = "projects",
    operation_id = "inspectGitRepository",
    params(RepositoryQuery),
    responses((status = 200, body = GitRepository), Problems<422>))]
pub(crate) async fn repository(
    Person(_): Person,
    RawQuery(query): RawQuery,
) -> Result<Json<GitRepository>, ApiError> {
    let url = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(name, _)| name == "url")
        .map_or_else(String::new, |(_, value)| value.into_owned());
    read(&url).map(Json).ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Invalid,
            "The address is not a repository such as https://github.com/owner/repo or \
             git@github.com:owner/repo.git.",
        ))
    })
}

/// The part of a repository to look into.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct InspectSourceRequest {
    /// The repository's address, as [`RepositoryQuery`] takes it.
    pub url: String,
    /// The branch; the default one without it.
    #[serde(default)]
    pub branch: Option<String>,
    /// The folder to build, from the repository's root.
    #[serde(default)]
    pub directory: Option<String>,
}

/// What the folder of a repository says about building it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceInspection {
    /// Whether the folder has a `Dockerfile`. Absent when Zeabur could not look: the repository is
    /// private or not on GitHub, or GitHub did not answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dockerfile: Option<bool>,
    /// The ports the `Dockerfile` declares with `EXPOSE` in its last stage; empty when it declares
    /// none or was not read.
    pub exposed_ports: Vec<ExposedPort>,
}

/// Looks for a `Dockerfile` in a public repository on GitHub, and reads the ports it declares.
/// Refused with `403` unless the person may create Deployments in the project.
#[utoipa::path(post, path = "/api/v1/projects/{project}/git/inspect", tag = "projects",
    operation_id = "inspectGitSource",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = InspectSourceRequest,
    responses((status = 200, body = SourceInspection), Problems<403>))]
pub(crate) async fn inspect(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
    Json(request): Json<InspectSourceRequest>,
) -> Result<Json<SourceInspection>, ApiError> {
    may_deploy(cluster.as_ref(), &project).await?;
    let settings = &state.settings.github;
    let (Some(http), Some(source)) = (&state.github, Source::of(&request, settings)) else {
        return Ok(Json(SourceInspection::default()));
    };
    let github = GitHub {
        http,
        api: &settings.api_url,
    };
    let read = github
        .dockerfile(&source.repository, &source.branch, &source.folder)
        .await;
    Ok(Json(match read {
        Ok(dockerfile) => SourceInspection {
            dockerfile: Some(dockerfile.is_some()),
            exposed_ports: dockerfile.as_deref().map_or_default(exposed_ports),
        },
        Err(error) => {
            tracing::debug!(repository = %source.repository, %error, "no look into the repository");
            SourceInspection::default()
        }
    }))
}

/// A folder of a repository on the GitHub Zeabur is set up with, in parts a URL takes as they are.
#[derive(Debug, PartialEq, Eq)]
struct Source {
    /// `owner/repo`.
    repository: String,
    branch: String,
    folder: String,
}

impl Source {
    fn of(request: &InspectSourceRequest, settings: &GitHubSettings) -> Option<Self> {
        let origin = settings.web_origin()?;
        let (_, host) = origin.split_once("://")?;
        let repository = zeabur_plan::parse_repository(&request.url)?;
        let part = |text: &Option<String>| text.as_deref().unwrap_or_default().trim().to_owned();
        let branch = part(&request.branch);
        let folder = part(&request.directory);
        let folder = folder.trim_start_matches("./").trim_matches('/').to_owned();
        let on_github = repository.host == host && repository.path.split('/').count() == 2;
        let plain = |path: &str| path.is_empty() || path.split('/').all(is_plain);
        (on_github && plain(&repository.path) && plain(&branch) && plain(&folder)).then_some(Self {
            repository: repository.path,
            branch,
            folder,
        })
    }
}

/// Whether a segment of a path means itself in a URL, and is not `.` or `..`.
fn is_plain(segment: &str) -> bool {
    segment.bytes().any(|b| b != b'.')
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The ports `EXPOSE` declares in the last stage of a Dockerfile [expose]; one written with a
/// variable is left out.
///
/// [expose]: https://docs.docker.com/reference/dockerfile/#expose
fn exposed_ports(dockerfile: &str) -> Vec<ExposedPort> {
    let mut ports: Vec<ExposedPort> = Vec::new();
    for line in dockerfile.lines() {
        let mut words = line.split_whitespace();
        let instruction = words.next().unwrap_or_default();
        if instruction.eq_ignore_ascii_case("FROM") {
            ports.clear();
        } else if instruction.eq_ignore_ascii_case("EXPOSE") {
            ports.extend(words.map_while(exposed_port));
        }
    }
    ports.sort_by_key(|p| p.port);
    ports.dedup();
    ports
}

/// `80` or `80/udp`.
fn exposed_port(word: &str) -> Option<ExposedPort> {
    let (port, protocol) = word.split_once('/').unwrap_or((word, "tcp"));
    Some(ExposedPort {
        port: port.parse().ok().filter(|p| *p > 0)?,
        protocol: protocol.to_ascii_uppercase(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(url: &str, branch: &str, directory: &str) -> Option<Source> {
        let request = InspectSourceRequest {
            url: url.to_owned(),
            branch: Some(branch.to_owned()),
            directory: Some(directory.to_owned()),
        };
        Source::of(&request, &GitHubSettings::default())
    }

    #[test]
    fn only_a_plain_path_on_the_github_set_up_is_looked_into() {
        assert_eq!(
            source("git@github.com:acme/site.git", "feat/new", "./apps/web/"),
            Some(Source {
                repository: "acme/site".to_owned(),
                branch: "feat/new".to_owned(),
                folder: "apps/web".to_owned(),
            })
        );
        for (url, branch, directory) in [
            ("https://gitlab.com/acme/site", "", ""),
            ("https://github.com.example.com/acme/site", "", ""),
            ("https://169.254.169.254/latest/meta-data", "", ""),
            ("https://github.com/acme/..", "", ""),
            ("https://github.com/acme/site", "main&x=1", ""),
            ("https://github.com/acme/site", "", "../../user"),
            ("https://github.com/acme/site", "", "a?ref=b"),
        ] {
            assert_eq!(
                source(url, branch, directory),
                None,
                "{url} {branch} {directory}"
            );
        }
    }

    #[test]
    fn a_dockerfile_declares_the_ports_of_its_last_stage() {
        let ports = |text| {
            exposed_ports(text)
                .into_iter()
                .map(|p| format!("{}/{}", p.port, p.protocol))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ports("FROM node AS build\nEXPOSE 9229\nFROM nginx\nexpose 8080 53/udp # web\n"),
            ["53/UDP", "8080/TCP"]
        );
        assert_eq!(ports("FROM node\nEXPOSE $PORT\n"), Vec::<String>::new());
    }

    #[test]
    fn an_address_of_each_shape_reads_as_one_repository() {
        for url in [
            "https://github.com/acme/site",
            "https://github.com/acme/site.git/",
            "git@github.com:acme/site.git",
            "ssh://git@github.com/acme/site.git",
        ] {
            let repository = read(url).unwrap();
            assert_eq!(
                (repository.host.as_str(), repository.path.as_str()),
                ("github.com", "acme/site"),
                "{url}"
            );
        }
        assert_eq!(
            read("https://gitlab.com/group/sub/app").unwrap().path,
            "group/sub/app"
        );
    }

    #[test]
    fn an_address_the_build_does_not_take_reads_as_nothing() {
        for url in [
            "",
            "github.com/acme/site",
            "https://github.com/acme",
            "ftp://example.com/a/b",
            "https://github.com/acme/site#readme",
            "https://github.com/acme/site?tab=readme-ov-file",
            "https://me:ghp_secret@github.com/acme/site",
        ] {
            assert_eq!(read(url), None, "{url}");
        }
    }

    #[test]
    fn a_deploy_key_is_for_the_ssh_host_and_its_port() {
        let host = |url| read(url).unwrap().deploy_key_host;
        assert_eq!(host("https://github.com/acme/site"), "github.com");
        assert_eq!(
            host("https://git.example.com:8443/acme/site"),
            "git.example.com"
        );
        assert_eq!(
            host("ssh://git@git.example.com:2222/acme/site.git"),
            "git.example.com:2222"
        );
        assert_eq!(host("git@git.example.com:acme/site.git"), "git.example.com");
    }

    #[test]
    fn only_github_and_gitlab_on_port_22_have_pinned_host_keys() {
        let pinned = |url| read(url).unwrap().pinned_host_keys;
        assert!(pinned("https://github.com/acme/site"));
        assert!(pinned("ssh://git@github.com:22/acme/site.git"));
        assert!(pinned("git@gitlab.com:g/app.git"));
        assert!(!pinned("ssh://git@github.com:2222/acme/site.git"));
        assert!(!pinned("https://git.example.com/acme/site"));
    }

    #[test]
    fn the_keyscan_command_names_the_port_only_when_it_is_not_22() {
        let command = |url| read(url).unwrap().keyscan_command;
        assert_eq!(
            command("git@git.example.com:acme/site.git"),
            "ssh-keyscan -t ed25519,ecdsa git.example.com"
        );
        assert_eq!(
            command("ssh://git@git.example.com:2222/acme/site.git"),
            "ssh-keyscan -t ed25519,ecdsa -p 2222 git.example.com"
        );
    }

    #[test]
    fn github_and_gitlab_name_their_deploy_key_page_and_token_user() {
        let github = read("https://github.com/acme/site").unwrap();
        assert_eq!(
            github.deploy_key_page.as_deref(),
            Some("https://github.com/acme/site/settings/keys/new")
        );
        assert_eq!(github.token_user.as_deref(), Some("x-access-token"));
        let gitlab = read("git@gitlab.com:g/app.git").unwrap();
        assert_eq!(
            gitlab.deploy_key_page.as_deref(),
            Some("https://gitlab.com/g/app/-/settings/repository#js-deploy-keys-settings")
        );
        assert_eq!(gitlab.token_user.as_deref(), Some("oauth2"));
        let other = read("https://git.example.com/acme/site").unwrap();
        assert_eq!((other.deploy_key_page, other.token_user), (None, None));
    }
}
