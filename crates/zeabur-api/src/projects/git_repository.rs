//! What a typed Git repository URL names: `POST /projects/{p}/git-repository`.
//!
//! The forms that build from Git send the URL as it is typed and show this answer: the host and
//! path, the SSH host a deploy key is for with the command that prints its keys, the page that
//! takes the key, and the user name a token goes with. The URL goes in the body, since it may
//! carry a token the person pasted; such a URL is not a repository, and is not answered.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_plan::{deploy_key_host, parse_repository};

use super::deploy_keys::{is_pinned, split_port};
use crate::error::ApiError;
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// The URL to read.
#[derive(Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryRequest {
    /// `https://host/owner/repo(.git)`, `git@host:owner/repo.git` or `ssh://git@host/owner/repo.git`.
    pub url: String,
}

impl std::fmt::Debug for RepositoryRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepositoryRequest").finish_non_exhaustive()
    }
}

/// A repository a URL names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitRepository {
    /// The host, with `:port` when the URL names one.
    pub host: String,
    /// `owner/repo`, or deeper for GitLab groups; no `.git`.
    pub path: String,
    /// The SSH host a deploy key for the repository is for, with `:port` from an `ssh://` URL.
    pub deploy_key_host: String,
    /// Whether Zeabur pins the deploy key host's keys, so the person need not give them.
    pub pinned: bool,
    /// The command that prints the deploy key host's keys in the types Zeabur Builder takes.
    pub keyscan_command: String,
    /// Where the host takes a deploy key for the repository; left out for any host but GitHub
    /// and GitLab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deploy_key_page: Option<String>,
    /// The user name the host takes with an access token as the password; empty for any host but
    /// GitHub and GitLab.
    pub token_user: String,
}

/// The answer: the repository, or none when the URL is not one Zeabur Builder can read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RepositoryReading {
    /// What the URL names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<GitRepository>,
}

fn keyscan(host: &str) -> String {
    let (name, port) = split_port(host).unwrap_or((host, 22));
    if port == 22 {
        format!("ssh-keyscan -t ed25519,ecdsa {name}")
    } else {
        format!("ssh-keyscan -t ed25519,ecdsa -p {port} {name}")
    }
}

/// What `url` names, or nothing when it is not a repository URL.
fn read(url: &str) -> Option<GitRepository> {
    let repository = parse_repository(url)?;
    let key_host = deploy_key_host(url)?;
    let deploy_key_page = match repository.host.as_str() {
        "github.com" => Some(format!(
            "https://github.com/{}/settings/keys/new",
            repository.path
        )),
        "gitlab.com" => Some(format!(
            "https://gitlab.com/{}/-/settings/repository#js-deploy-keys-settings",
            repository.path
        )),
        _ => None,
    };
    let token_user = match repository.host.as_str() {
        "github.com" => "x-access-token",
        "gitlab.com" => "oauth2",
        _ => "",
    };
    Some(GitRepository {
        pinned: is_pinned(&key_host),
        keyscan_command: keyscan(&key_host),
        deploy_key_host: key_host,
        host: repository.host,
        path: repository.path,
        deploy_key_page,
        token_user: token_user.to_owned(),
    })
}

/// What a typed repository URL names, for the forms that build from Git. Reads nothing from the
/// cluster or the network.
#[utoipa::path(post, path = "/api/v1/projects/{project}/git-repository", tag = "projects",
    operation_id = "inspectGitRepository",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = RepositoryRequest,
    responses((status = 200, body = RepositoryReading)))]
pub(crate) async fn get(
    Person(_): Person,
    Path(_project): Path<String>,
    Json(request): Json<RepositoryRequest>,
) -> Result<Json<RepositoryReading>, ApiError> {
    Ok(Json(RepositoryReading {
        repository: read(&request.url),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_github_url_names_the_pinned_host_and_where_its_deploy_key_goes() {
        let found = read("git@github.com:acme/site.git").expect("a repository");
        assert_eq!(
            (found.host.as_str(), found.path.as_str()),
            ("github.com", "acme/site")
        );
        assert!(found.pinned);
        assert_eq!(
            found.deploy_key_page.as_deref(),
            Some("https://github.com/acme/site/settings/keys/new")
        );
        assert_eq!(found.token_user, "x-access-token");
        assert_eq!(
            found.keyscan_command,
            "ssh-keyscan -t ed25519,ecdsa github.com"
        );
    }

    #[test]
    fn a_gitlab_group_path_keeps_its_depth() {
        let found = read("https://gitlab.com/group/sub/app").expect("a repository");
        assert_eq!(found.path, "group/sub/app");
        assert_eq!(
            found.deploy_key_page.as_deref(),
            Some("https://gitlab.com/group/sub/app/-/settings/repository#js-deploy-keys-settings")
        );
        assert_eq!(found.token_user, "oauth2");
    }

    #[test]
    fn another_host_is_not_pinned_and_keeps_the_ssh_port() {
        let found = read("ssh://git@git.example.com:2222/acme/site.git").expect("a repository");
        assert_eq!(found.deploy_key_host, "git.example.com:2222");
        assert!(!found.pinned);
        assert_eq!(
            found.keyscan_command,
            "ssh-keyscan -t ed25519,ecdsa -p 2222 git.example.com"
        );
        assert_eq!(found.deploy_key_page, None);
        assert_eq!(found.token_user, "");
        let https = read("https://git.example.com:8443/acme/site").expect("a repository");
        assert_eq!(https.host, "git.example.com:8443");
        assert_eq!(https.deploy_key_host, "git.example.com");
    }

    #[test]
    fn anything_else_or_a_password_in_the_address_names_nothing() {
        for url in [
            "",
            "github.com/acme/site",
            "https://github.com/acme",
            "ftp://example.com/a/b",
            "https://me:ghp_secret@github.com/acme/site",
        ] {
            assert_eq!(read(url), None, "{url}");
        }
    }
}
