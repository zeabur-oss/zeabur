//! A Git repository's address as Zeabur Builder reads it, for the forms that take one.
//!
//! The web interface asks for each address the person types (after a short pause) and for each
//! address a service already builds from, so the rules stay in [`zeabur_plan::parse_repository`].

use axum::extract::RawQuery;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::Person;
use crate::projects::deploy_keys;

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

#[cfg(test)]
mod tests {
    use super::*;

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
