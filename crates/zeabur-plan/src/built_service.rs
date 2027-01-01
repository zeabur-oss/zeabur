//! A service whose image Zeabur Builder builds: its `Build`, from an uploaded folder or a Git
//! repository, and the objects of the image service that runs what it builds.
//!
//! Every change that writes a `Build` takes one [`BuildInput`], whatever its source, and goes
//! through one check and one `Build` object.
//!
//! - [`crate::Change::CreateBuiltService`] makes a new service, sent by the web interface and
//!   `zeaburctl up`. The objects are created as a `create` of each is: the credentials and build
//!   variables first, the `Build` last. The Deployment names the `Build`'s repository with a tag no
//!   build makes, and Keel moves it to each image the `Build` pushes.
//! - [`crate::Change::SetBuild`] gives a running service its `Build`, named after the workload. A
//!   service without one gets one, and its container moves to the `Build`'s repository with Keel's
//!   policy, as a new service has. A service with one keeps it, and its source, method and paths
//!   become the new ones: an uploaded folder becomes a repository, a repository another one or an
//!   uploaded folder, and an uploaded folder is uploaded again.
//! - [`crate::Change::RemoveBuild`] stops building a service: its `Build` goes, with the Secrets of
//!   its credentials and variables that only it reads, each container that runs what it built keeps
//!   the image it runs, pinned to its digest, and Keel stops when no other `Build` makes the
//!   service's images.
//!
//! With an uploaded folder's `Build` the plan creates a `BuildRun` that waits for the folder. The
//! client uploads it after the plan.
//!
//! When Zeabur has a public URL, a `Build` that reads GitHub through an App names the service's
//! Builds tab in `commitStatus.targetURL`: Zeabur Builder links its commit statuses to it.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeabur_builder_api::build::{
    Build, BuildSpec, BuildStatus, CommitStatus, Concurrency, EnvVar, EnvVarSource,
    GitHubAppSource, GitSource, NotifyTarget, NotifyType, OutputSpec, SourceKind, SourceSpec,
    TriggerSpec,
};
use zeabur_builder_api::common::{SecretKeyRef, SecretRef};
use zeabur_builder_api::labels;
use zeabur_graph::Workload;
use zeabur_graph::builds::{CHOICES, PENDING_TAG, repository};
use zeabur_model::adapters::{images, label};
use zeabur_model::{LocalObjectRef, PodSecurityLevel, StartCommand, WorkloadKind, WorkloadRef};

use crate::builds::{KEEL_FORCE, KEEL_POLICY, build_path, builds};
use crate::change::{
    BuildMethod, CachePolicy, DataEdit, DataKind, FILLED_AT_APPLY, Fill, NameValue, PlannedObject,
    Update,
};
use crate::checks::ResourceRef;
use crate::image_service::{
    ImageServiceChange, check_host, check_name, check_variable_names, image_objects, labels_of,
    opaque_secret, plain_variables, refused,
};
use crate::json::{add, pointer, replace, test};
use crate::owned::Owned;
use crate::plan::{ErrorKind, PlanError, Planner, error, to_json, workload_json, workload_target};
use crate::rules::{EnvEdit, EnvSet, EnvSource, LABEL_SERVICE, SecretValueFrom};

/// The webhook Keel is told of a new image at.
pub const KEEL_WEBHOOK: &str = "http://keel.keel.svc.cluster.local:9300/v1/webhooks/native";
/// The ref Zeabur Builder takes for the repository's default branch.
const DEFAULT_BRANCH_REF: &str = "HEAD";
/// The Keel policy that leaves a workload alone.
const KEEL_NEVER: &str = "never";
/// A branch as the form takes it, for the API's description. Kubernetes' regular expressions
/// have no lookahead, so a branch ending in `.lock` is refused by the server only.
pub const BRANCH_PATTERN: &str = r"^(\.?[A-Za-z0-9_-])+\.?(/(\.?[A-Za-z0-9_-])+\.?)*$";

/// One `Build`'s settings, whatever its source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct BuildInput {
    /// What it builds.
    pub source: BuildSource,
    /// How the folder is built.
    pub method: BuildMethod,
    /// The folder inside the repository or upload to build. Left out: its root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "openapi",
        schema(
            max_length = 1024,
            pattern = "^([A-Za-z0-9_@+-][A-Za-z0-9._@+-]*(/[A-Za-z0-9_@+-][A-Za-z0-9._@+-]*)*)?$"
        )
    )]
    pub directory: Option<String>,
    /// The Dockerfile, relative to the directory, for [`BuildMethod::Dockerfile`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "openapi",
        schema(
            max_length = 1024,
            pattern = "^([A-Za-z0-9_@+-][A-Za-z0-9._@+-]*(/[A-Za-z0-9_@+-][A-Za-z0-9._@+-]*)*)?$"
        )
    )]
    pub dockerfile: Option<String>,
    /// Variables of the build, kept in the Secret `<name>-build-env`. A `Build` that exists keeps
    /// the variables it has; these are set beside them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub build_variables: Vec<NameValue>,
}

/// What a `Build` builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BuildSource {
    /// A Git repository.
    #[serde(rename_all = "camelCase")]
    Git {
        /// The repository: `https://host/owner/repo(.git)`, `git@host:owner/repo.git` or
        /// `ssh://git@host/owner/repo.git`.
        url: String,
        /// The branch. Left out: the repository's default branch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(
            feature = "openapi",
            schema(pattern = r"^(\.?[A-Za-z0-9_-])+\.?(/(\.?[A-Za-z0-9_-])+\.?)*$")
        )]
        branch: Option<String>,
        /// How Zeabur Builder reads the repository.
        access: GitAccess,
    },
    /// A folder the client uploads after the plan, for the `BuildRun` the plan creates (see
    /// [`crate::Change::Upload`]).
    Upload,
}

/// A [`crate::Change::CreateBuiltService`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct BuiltServiceChange {
    /// The service's name, which its `Build`, workload and Service share.
    #[cfg_attr(
        feature = "openapi",
        schema(max_length = 40, pattern = "^[a-z]([-a-z0-9]*[a-z0-9])?$")
    )]
    pub name: String,
    /// The port the app listens on. Left out: a worker, which takes no connections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(minimum = 1))]
    pub port: Option<u16>,
    /// A public hostname for the port, with HTTPS where the cluster has an issuer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Variables of the app, kept in the Secret `<name>-env`. `PORT` is added from `port`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<NameValue>,
    /// `restricted` or `baseline`. Left out: `restricted` for Railpack, whose images run as a
    /// regular user, and `baseline` for a Dockerfile, which often runs as root, and for the
    /// agent, which builds the folder's own Dockerfile when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<PodSecurityLevel>,
    /// What the container runs; absent for the image's own command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_command: Option<StartCommand>,
    /// Its `Build`.
    pub build: BuildInput,
}

/// A [`crate::Change::SetBuild`]. The `Build` is named after the workload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct SetBuildChange {
    /// The service: a Deployment, StatefulSet or DaemonSet.
    pub workload: WorkloadRef,
    /// The container that runs what the `Build` makes; may be left out when the workload has
    /// only one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// The `Build`.
    pub build: BuildInput,
}

/// How Zeabur Builder reads a repository. Credentials go in the Secret `<name>-git`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum GitAccess {
    /// A public repository, over HTTPS.
    Public,
    /// A user name and an access token, over HTTPS.
    #[serde(rename_all = "camelCase")]
    Token {
        /// The user name the host takes with a token.
        username: String,
        /// The token.
        token: String,
    },
    /// An SSH deploy key the apply makes, over SSH. The person adds its public key to the
    /// repository on the Git host.
    #[serde(rename_all = "camelCase")]
    DeployKey {
        /// The host's `known_hosts` lines, as `ssh-keyscan` prints them; needed for any host but
        /// `github.com` and `gitlab.com`, whose keys Zeabur pins.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        known_hosts: Option<String>,
    },
    /// The cluster's GitHub App, through an installation granted to the project.
    #[serde(rename_all = "camelCase")]
    GithubApp {
        /// The installation.
        installation_id: u64,
    },
}

impl std::fmt::Debug for GitAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Public => f.write_str("Public"),
            Self::Token { username, .. } => f
                .debug_struct("Token")
                .field("username", username)
                .finish_non_exhaustive(),
            Self::DeployKey { .. } => f.write_str("DeployKey"),
            Self::GithubApp { installation_id } => f
                .debug_struct("GithubApp")
                .field("installation_id", installation_id)
                .finish(),
        }
    }
}

/// A repository's host, with `:port` when it names one, and its path without `.git`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// The host.
    pub host: String,
    /// `owner/repo`, or deeper for GitLab groups.
    pub path: String,
}

fn segment(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn git_host(host: &str) -> bool {
    let (name, port) = host
        .split_once(':')
        .map_or((host, None), |(name, port)| (name, Some(port)));
    let bytes = name.as_bytes();
    let edge = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    edge(bytes.first())
        && edge(bytes.last())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
        && port.is_none_or(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The host and path of `https://host/owner/repo(.git)`, `git@host:owner/repo.git` or
/// `ssh://git@host/owner/repo.git`; nothing for anything else.
#[must_use]
pub fn parse_repository(url: &str) -> Option<Repository> {
    let url = url.trim();
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        let scheme = scheme.to_ascii_lowercase();
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = match (scheme.as_str(), authority.rsplit_once('@')) {
            ("ssh", Some((_, host))) => host,
            ("ssh" | "https" | "http", None) => authority,
            _ => return None,
        };
        (host, path)
    } else {
        let (user, rest) = url.split_once('@')?;
        let (host, path) = rest.split_once(':')?;
        if !segment(user) || host.contains('/') || path.starts_with('/') {
            return None;
        }
        (host, path)
    };
    let host = host.to_ascii_lowercase();
    let path = path.trim_start_matches('/').trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let segments: Vec<&str> = path.split('/').collect();
    (git_host(&host) && segments.len() >= 2 && segments.iter().all(|s| segment(s))).then(|| {
        Repository {
            host,
            path: path.to_owned(),
        }
    })
}

fn over_https(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    url.starts_with("https:") || url.starts_with("http:")
}

fn without_port(host: &str) -> &str {
    host.split_once(':').map_or(host, |(name, _)| name)
}

/// The SSH host a deploy key for `url` is for, with `:port` from an `ssh://` URL.
#[must_use]
pub fn deploy_key_host(url: &str) -> Option<String> {
    let repository = parse_repository(url)?;
    Some(if over_https(url) {
        without_port(&repository.host).to_owned()
    } else {
        repository.host
    })
}

/// Whether `branch` is a branch the form takes: [`BRANCH_PATTERN`], and not ending in `.lock`.
fn is_branch(branch: &str) -> bool {
    let lock = branch
        .rsplit_once('.')
        .is_some_and(|(_, extension)| extension == "lock");
    !lock
        && branch.split('/').all(|part| {
            part.bytes().any(|b| b != b'.')
                && !part.contains("..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

fn trimmed(path: Option<&str>) -> Option<String> {
    let path = path?
        .trim()
        .trim_start_matches("./")
        .trim_start_matches('/')
        .trim_end_matches('/');
    (!path.is_empty()).then(|| path.to_owned())
}

fn check_git(url: &str, branch: Option<&str>, access: &GitAccess) -> Result<Repository, PlanError> {
    let repository = parse_repository(url).ok_or_else(|| {
        refused(
            "invalid_repository",
            "Use a repository URL like https://github.com/acme/web.",
            "build.source.url",
        )
    })?;
    if let Some(branch) = branch.map(str::trim)
        && !branch.is_empty()
        && !is_branch(branch)
    {
        return Err(refused(
            "invalid_branch",
            "A branch is letters, digits, dots, dashes, underscores and slashes.",
            "build.source.branch",
        ));
    }
    if let GitAccess::Token { username, token } = access
        && (username.trim().is_empty() || token.trim().is_empty())
    {
        return Err(refused(
            "invalid_token",
            "A token needs the user name the host takes with it.",
            "build.source.access",
        ));
    }
    Ok(repository)
}

/// A `Build` the plan read.
#[derive(Deserialize)]
#[serde(transparent)]
struct BuildRead(Build);

impl BuildRead {
    /// The repository it pushes to: `spec.output.image`, else its newest image's.
    fn repository(&self) -> Option<&str> {
        self.pushes_to().or_else(|| {
            self.0
                .status
                .as_ref()
                .and_then(newest_image)
                .map(images::repository)
        })
    }

    /// `spec.output.image`, when set.
    fn pushes_to(&self) -> Option<&str> {
        self.0
            .spec
            .output
            .as_ref()
            .and_then(|o| o.image.as_deref())
            .filter(|i| !i.is_empty())
    }

    /// The Secret it reads the repository's credentials from.
    fn credentials(&self) -> Option<&str> {
        self.0
            .spec
            .source
            .credentials_ref()
            .map(|r| r.name.as_str())
    }

    /// Whether it reads the Secret `name`, for its repository or its variables.
    fn reads(&self, name: &str) -> bool {
        self.credentials() == Some(name) || self.variable_keys(name).next().is_some()
    }

    /// The keys of the Secret `name` that its variables read.
    fn variable_keys(&self, name: &str) -> impl Iterator<Item = &String> {
        let sources = self.0.spec.env.iter().filter_map(|e| e.value_from.as_ref());
        sources
            .map(|from| &from.secret_key_ref)
            .filter(move |from| from.name == name)
            .map(|from| &from.key)
    }

    /// Whether a container of `spec`, init containers too, runs what it pushes.
    fn feeds(&self, spec: Option<&k8s_openapi::api::core::v1::PodSpec>) -> bool {
        let Some(repository) = self.repository() else {
            return false;
        };
        spec.into_iter()
            .flat_map(|s| s.init_containers.iter().flatten().chain(&s.containers))
            .any(|c| c.image.as_deref().is_some_and(|i| runs_from(i, repository)))
    }

    fn latest(&self) -> Option<&str> {
        newest_image(self.0.status.as_ref()?)
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan reads each object as the cluster has it"
)]
fn build_read(object: &Value) -> Result<BuildRead, PlanError> {
    BuildRead::deserialize(object)
        .map_err(|e| error(ErrorKind::Invalid, "unreadable_object", e.to_string()))
}

/// Puts the Secret of a `Build`'s variables right after the `Build`, before a build starts.
pub(crate) fn secrets_beside_builds(objects: &mut Vec<PlannedObject>) {
    let builds = objects.iter().filter(|o| o.target.kind == "Build");
    let names: Vec<String> = builds.map(|o| o.target.name.clone()).collect();
    for name in names {
        let secret = variables_name(&name);
        let at = |kind: &str, name: &str| {
            let mut targets = objects.iter().map(|o| &o.target);
            targets.position(|t| t.kind == kind && t.name == name)
        };
        if let (Some(build), Some(from)) = (at("Build", &name), at("Secret", &secret))
            && from > build
        {
            let secret = objects.remove(from);
            objects.insert(build.saturating_add(1), secret);
        }
    }
}

/// The image of the newest successful run.
fn newest_image(status: &BuildStatus) -> Option<&str> {
    status.last_successful_run.as_ref()?.image.as_deref()
}

/// Resolve from the same evidence as the service page.
fn sources(
    workload: Workload<'_>,
    snapshot: &zeabur_graph::Snapshot,
    builds: &[(String, BuildRead)],
    runs: Option<&[zeabur_builder_api::build_run::BuildRun]>,
) -> BTreeMap<String, zeabur_model::BuildSourceMatch> {
    zeabur_graph::builds::Sources::new(
        snapshot,
        builds
            .iter()
            .filter_map(|(name, b)| Some((name.as_str(), b.repository()?, b.latest()))),
        runs.map(|runs| {
            runs.iter().filter_map(|r| {
                Some((
                    r.spec.build_ref.as_str(),
                    r.status.as_ref()?.image_digest.as_deref()?,
                ))
            })
        }),
    )
    .resolve(workload)
}

/// The values the changes so far set for the variables of a `Build`, by key, and the last of these
/// changes.
#[derive(Default)]
pub(crate) struct BuildEnv {
    change: usize,
    values: BTreeMap<String, String>,
}

/// The code of a plan that needs the project's Secrets, which could not be listed.
pub const SECRETS_UNREAD: &str = "secrets_unread";

/// The Secret Zeabur makes for a `Build`'s repository credentials.
fn credentials_name(build: &str) -> String {
    format!("{build}-git")
}

/// The Secret that holds a `Build`'s variables.
#[must_use]
pub fn variables_name(build: &str) -> String {
    format!("{build}-build-env")
}

fn secrets() -> ResourceRef {
    ResourceRef {
        group: String::new(),
        version: "v1".to_owned(),
        resource: "secrets".to_owned(),
    }
}

/// The credentials Secret `<name>-git` for `access`, if it needs one, and the Git source that
/// reads `repository` with them. A deploy key's Secret trusts the host's lines in `known_hosts`
/// and holds [`FILLED_AT_APPLY`] for its private key. The commit statuses of a GitHub App link to
/// `details`.
fn credentials(
    name: &str,
    url: &str,
    branch: Option<&str>,
    access: &GitAccess,
    known_hosts: &BTreeMap<String, String>,
    repository: &Repository,
    details: Option<String>,
) -> Result<(Option<Secret>, GitSource), PlanError> {
    let secret_name = credentials_name(name);
    let mut labels = labels_of(name);
    labels.insert(labels::GIT_CREDENTIALS.to_owned(), "true".to_owned());
    let secret = |kind: &str, values: [(&str, &str); 2]| Secret {
        metadata: ObjectMeta {
            name: Some(secret_name.clone()),
            labels: Some(labels.clone()),
            ..ObjectMeta::default()
        },
        type_: Some(kind.to_owned()),
        string_data: Some(
            values
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        ),
        ..Secret::default()
    };
    let https = format!("https://{}/{}.git", repository.host, repository.path);
    let (secret, url, github_app) = match access {
        GitAccess::Public => (None, https, None),
        GitAccess::GithubApp { installation_id } => (
            None,
            https,
            Some(GitHubAppSource {
                commit_status: details.map(|target_url| CommitStatus { target_url }),
                installation_id: i64::try_from(*installation_id).map_err(|_too_large| {
                    refused(
                        "invalid_installation",
                        "The GitHub App installation id is too large.",
                        "build.source.installationId",
                    )
                })?,
            }),
        ),
        GitAccess::Token { username, token } => (
            Some(secret(
                BASIC_AUTH,
                [("username", username.trim()), ("password", token.trim())],
            )),
            https,
            None,
        ),
        GitAccess::DeployKey { .. } => {
            let Some(lines) = deploy_key_host(url).and_then(|host| known_hosts.get(&host)) else {
                return Err(error(
                    ErrorKind::BadRequest,
                    "unchecked_host_keys",
                    "The API checks the host keys of a deploy key before planning; this host has none.",
                ));
            };
            let ssh = if over_https(url) {
                format!(
                    "git@{}:{}.git",
                    without_port(&repository.host),
                    repository.path
                )
            } else {
                url.trim().to_owned()
            };
            (
                Some(secret(
                    SSH_AUTH,
                    [
                        (SSH_PRIVATE_KEY, FILLED_AT_APPLY),
                        ("known_hosts", lines.as_str()),
                    ],
                )),
                ssh,
                None,
            )
        }
    };
    let source = GitSource {
        url,
        git_ref: branch
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .unwrap_or(DEFAULT_BRANCH_REF)
            .to_owned(),
        credentials_ref: secret.as_ref().map(|_| SecretRef { name: secret_name }),
        github_app,
    };
    Ok((secret, source))
}

const BASIC_AUTH: &str = "kubernetes.io/basic-auth";
const SSH_AUTH: &str = "kubernetes.io/ssh-auth";
/// The key of a deploy key's Secret that holds its private key.
pub const SSH_PRIVATE_KEY: &str = "ssh-privatekey";

impl BuildInput {
    /// Refuses what the `Build` would refuse.
    fn check(&self) -> Result<(), PlanError> {
        for (field, path) in [
            ("build.directory", self.directory.as_deref()),
            ("build.dockerfile", self.dockerfile.as_deref()),
        ] {
            if let Some(path) = trimmed(path)
                && !build_path(&path)
            {
                return Err(refused(
                    "invalid_path",
                    "A path in the build has no segment that starts with a dot.",
                    field,
                ));
            }
        }
        check_variable_names(
            self.build_variables.iter().map(|v| v.name.as_str()),
            "build.buildVariables",
        )?;
        match &self.source {
            BuildSource::Upload => Ok(()),
            BuildSource::Git {
                url,
                branch,
                access,
                ..
            } => check_git(url, branch.as_deref(), access).map(|_| ()),
        }
    }

    const fn builder_ref(&self) -> &'static str {
        self.method.builder_ref()
    }

    /// `spec.source` of the `Build` `name`, and the credentials Secret it reads, if any, with the
    /// checked host keys of a deploy key. GitHub's commit statuses link to `details`.
    fn source(
        &self,
        name: &str,
        known_hosts: &BTreeMap<String, String>,
        details: Option<String>,
    ) -> Result<(SourceSpec, Option<Secret>), PlanError> {
        let (kind, secret) = match &self.source {
            BuildSource::Upload => (SourceKind::Archive, None),
            BuildSource::Git {
                url,
                branch,
                access,
            } => {
                let repository = check_git(url, branch.as_deref(), access)?;
                let (secret, git) = credentials(
                    name,
                    url,
                    branch.as_deref(),
                    access,
                    known_hosts,
                    &repository,
                    details,
                )?;
                (SourceKind::Git { git }, secret)
            }
        };
        let spec = SourceSpec {
            kind,
            context_dir: trimmed(self.directory.as_deref()),
            dockerfile: (self.method == BuildMethod::Dockerfile)
                .then(|| trimmed(self.dockerfile.as_deref()))
                .flatten(),
        };
        Ok((spec, secret))
    }

    /// The new `Build` `name` that builds `source` and pushes to `repository`, its variables read
    /// from `<name>-build-env`.
    fn build(&self, name: &str, repository: String, source: SourceSpec) -> Build {
        let secret = variables_name(name);
        let env = self
            .build_variables
            .iter()
            .map(|v| EnvVar {
                name: v.name.clone(),
                value: None,
                value_from: Some(EnvVarSource {
                    secret_key_ref: SecretKeyRef {
                        name: secret.clone(),
                        key: v.name.clone(),
                    },
                }),
            })
            .collect();
        let mut build = Build::new(
            name,
            BuildSpec {
                source,
                builder_ref: self.builder_ref().to_owned(),
                output: Some(OutputSpec {
                    image: Some(repository),
                    ..OutputSpec::default()
                }),
                env,
                triggers: TriggerSpec::default(),
                concurrency: Concurrency::default(),
                history_limit: None,
                notify: vec![NotifyTarget {
                    kind: NotifyType::Keel,
                    url: KEEL_WEBHOOK.to_owned(),
                    secret_ref: None,
                }],
                suspend: false,
            },
        );
        build.metadata.labels = Some(labels_of(name));
        build
    }
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl<'a> Planner<'a> {
    /// The repository Zeabur Builder pushes the `Build` `name` to.
    fn repository(&self, name: &str) -> Result<String, PlanError> {
        let registry = self.input.settings.build_registry.filter(|r| !r.is_empty()).ok_or_else(|| {
            error(
                ErrorKind::Invalid,
                "no_registry",
                "Zeabur has no registry for Zeabur Builder to push to. Ask an administrator to set builds.registry.",
            )
        })?;
        let project = &self.input.snapshot.namespace;
        Ok(format!(
            "{}/{project}/{name}",
            registry.trim_end_matches('/')
        ))
    }

    /// The Deployments tab of the service `kind`/`name` in the project, when Zeabur has a public
    /// URL.
    fn deployments_tab(&self, kind: WorkloadKind, name: &str) -> Option<String> {
        self.input.settings.public_url.map(|base| {
            format!(
                "{}/projects/{}/services/{}/{name}?tab=deployments",
                base.trim_end_matches('/'),
                self.input.snapshot.namespace,
                kind.as_str(),
            )
        })
    }

    /// Starts the build that waits for the folder, when `build` takes one.
    fn await_upload(&mut self, name: &str, build: &BuildInput) -> Result<(), PlanError> {
        if build.source == BuildSource::Upload {
            self.start_run(name, None, CachePolicy::Use)?;
        }
        Ok(())
    }

    pub(crate) fn create_built_service(
        &mut self,
        change: &BuiltServiceChange,
        index: usize,
    ) -> Result<(), PlanError> {
        let name = change.name.as_str();
        check_name(name)?;
        check_host(change.host.as_deref(), change.port)?;
        change.build.check()?;
        let repository = self.repository(name)?;
        let details = self.deployments_tab(WorkloadKind::Deployment, name);
        let (source, credentials) =
            change
                .build
                .source(name, self.input.reads.known_hosts, details)?;
        if let Some(secret) = credentials {
            self.create_credentials(&secret, index)?;
        }
        self.build_variables(
            name,
            &change.build.build_variables,
            &BTreeSet::new(),
            false,
            index,
        )?;
        let mut variables = change.variables.clone();
        if let Some(port) = change.port
            && !variables.iter().any(|v| v.name == "PORT")
        {
            variables.push(NameValue {
                name: "PORT".to_owned(),
                value: port.to_string(),
            });
        }
        let service = ImageServiceChange {
            name: name.to_owned(),
            image: format!("{repository}:{PENDING_TAG}"),
            port: change.port,
            more_ports: Vec::new(),
            host: change.host.clone(),
            variables: plain_variables(&variables),
            secret_variables: true,
            volumes: Vec::new(),
            replicas: 1,
            pull: None,
            security: change.security.unwrap_or(match change.build.method {
                BuildMethod::Railpack => PodSecurityLevel::Restricted,
                // The plan does not see the folder. The agent builds the folder's own Dockerfile
                // as it is, which may run as root; the interface asks for `restricted` when the
                // folder has none, as Zeabur Builder then checks that the image runs as non-root.
                BuildMethod::Dockerfile | BuildMethod::Agent => PodSecurityLevel::Baseline,
            }),
            start_command: change.start_command.clone(),
            wait_for: None,
        };
        let keel = BTreeMap::from([
            (KEEL_POLICY.to_owned(), KEEL_FORCE.to_owned()),
            (
                CHOICES.to_owned(),
                to_json(&BTreeMap::from([(name, name)]))?.to_string(),
            ),
        ]);
        for object in image_objects(&service, self.input.settings.cluster_issuer, Some(keel))? {
            self.create_object(&object, index)?;
        }
        let build = change.build.build(name, repository, source);
        self.create_object(&to_json(&build)?, index)?;
        self.await_upload(name, &change.build)
    }

    pub(crate) fn choose_build(
        &mut self,
        reference: &WorkloadRef,
        container: &str,
        build: &str,
    ) -> Result<(), PlanError> {
        let workload = self.editable_workload(reference)?;
        let matches = sources(workload, self.input.snapshot, &self.builds_read()?, None);
        if !matches
            .get(container)
            .is_some_and(|m| m.candidates.len() > 1 && m.candidates.iter().any(|b| b == build))
        {
            return Err(error(
                ErrorKind::Invalid,
                "invalid_build_choice",
                "The available sources changed. Reload the service and choose again.",
            ));
        }
        self.record_build(workload, container, build)
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "read the working object after earlier choices in this plan"
    )]
    fn record_build(
        &mut self,
        workload: Workload<'_>,
        container: &str,
        build: &str,
    ) -> Result<(), PlanError> {
        let index = self.working(workload_target(workload), workload_json(workload)?);
        let value = self
            .current(index)
            .pointer(&pointer(&["metadata", "annotations", CHOICES]))
            .and_then(Value::as_str);
        let mut saved = zeabur_graph::builds::choices(value);
        if saved.get(container).is_some_and(|name| name == build) {
            return Ok(());
        }
        saved.insert(container.to_owned(), build.to_owned());
        self.set_annotation(index, CHOICES, &to_json(&saved)?.to_string())
    }

    pub(crate) fn set_build(
        &mut self,
        change: &SetBuildChange,
        index: usize,
    ) -> Result<(), PlanError> {
        let reference = &change.workload;
        let name = reference.name.as_str();
        change.build.check()?;
        let found = self.built_workload(reference)?;
        let container = self.container(found, reference, change.container.as_deref())?;
        let details = self.deployments_tab(reference.kind, name);
        let (source, credentials) =
            change
                .build
                .source(name, self.input.reads.known_hosts, details)?;
        let all = self.builds_read()?;
        let current = all.iter().find_map(|(n, read)| (n == name).then_some(read));
        let existing = current.is_some();
        // The image it made last, which the container runs until the next build.
        let latest = current.and_then(BuildRead::latest).map(str::to_owned);
        let (pushes_to, build_changed) = if existing {
            self.update_build(name, &change.build, &source, credentials, index)?
        } else {
            let pushes_to = self.repository(name)?;
            if let Some(secret) = credentials {
                self.create_credentials(&secret, index)?;
            }
            self.build_variables(
                name,
                &change.build.build_variables,
                &BTreeSet::new(),
                false,
                index,
            )?;
            let build = change.build.build(name, pushes_to.clone(), source);
            self.create_object(&to_json(&build)?, index)?;
            (pushes_to, true)
        };
        let moves = !container
            .spec
            .image
            .as_deref()
            .is_some_and(|i| runs_from(i, &pushes_to));
        if moves {
            let image = latest
                .filter(|i| runs_from(i, &pushes_to))
                .unwrap_or_else(|| format!("{pushes_to}:{PENDING_TAG}"));
            self.image(reference, Some(&container.name), &image)?;
        }
        let update = Update::NewBuilds {
            build: name.to_owned(),
            webhook: KEEL_WEBHOOK.to_owned(),
        };
        let policy_changed = self.write_keel(reference, &update)?;
        let notify_changed = current.is_some_and(|b| {
            !b.0.spec
                .notify
                .iter()
                .any(|target| target.kind == NotifyType::Keel)
        }) && self.notify_keel(name, KEEL_WEBHOOK)?;
        self.await_upload(name, &change.build)?;
        let uploads = change.build.source == BuildSource::Upload;
        if !build_changed && !moves && !policy_changed && !notify_changed && !uploads {
            return Err(error(
                ErrorKind::Unchanged,
                "unchanged",
                format!("{name} already builds this way."),
            ));
        }
        self.record_build(found, &container.name, name)
    }

    /// Gives the `Build` `name` that exists `build`'s source, method and paths, writing the
    /// credentials it reads; returns the repository it pushes to and whether it changes anything.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn update_build(
        &mut self,
        name: &str,
        build: &BuildInput,
        source: &SourceSpec,
        credentials: Option<Secret>,
        index: usize,
    ) -> Result<(String, bool), PlanError> {
        let at = self.build(name)?;
        let before = self.current(at).clone();
        let read = build_read(&before)?;
        let reads = read.credentials() == Some(credentials_name(name).as_str());
        let Some(pushes_to) = read.pushes_to().map(str::to_owned) else {
            return Err(error(
                ErrorKind::Invalid,
                "no_output",
                format!("Build {name} names no image to push."),
            ));
        };
        let mut operations = Vec::new();
        for (field, value) in [
            ("source", to_json(source)?),
            ("builderRef", json!(build.builder_ref())),
        ] {
            let path = format!("/spec/{field}");
            let was = before.pointer(&path).cloned();
            if was.as_ref() == Some(&value) {
                continue;
            }
            match was {
                Some(was) => operations.extend([test(&path, was), replace(&path, value)]),
                None => operations.push(add(&path, value)),
            }
        }
        self.patch(at, operations)?;
        let variables = build.build_variables.iter();
        let variables: Vec<_> = variables
            .map(|v| EnvEdit::set(&v.name, EnvSource::Value(v.value.clone())))
            .collect();
        self.edit_build_env(at, name, &variables, index)?;
        let wrote_credentials = self.write_credentials(name, credentials, reads, index)?;
        let changed =
            wrote_credentials || !build.build_variables.is_empty() || *self.current(at) != before;
        Ok((pushes_to, changed))
    }

    /// Creates the credentials Secret `secret`; the apply fills in a deploy key's private key.
    fn create_credentials(&mut self, secret: &Secret, index: usize) -> Result<(), PlanError> {
        self.create_object(&to_json(secret)?, index)?;
        if secret.type_.as_deref() == Some(SSH_AUTH) {
            self.fills
                .entry(self.objects.len().saturating_sub(1))
                .or_default()
                .push(Fill::DeployKey);
        }
        Ok(())
    }

    /// Writes the credentials Secret `<name>-git` the `Build` reads from now on, or deletes it when
    /// it reads none and no other `Build` reads it. A deploy key stays, so the key the person added
    /// to the Git host keeps working. A Secret of that name the `Build` does not read (`reads`) is
    /// not its own: it is left alone, and credentials are refused. Returns whether it writes the
    /// Secret.
    fn write_credentials(
        &mut self,
        name: &str,
        wanted: Option<Secret>,
        reads: bool,
        index: usize,
    ) -> Result<bool, PlanError> {
        let secret_name = credentials_name(name);
        let existing = self
            .input
            .snapshot
            .secret(&secret_name)
            .map(|s| s.type_.clone().unwrap_or_default());
        match (wanted, existing) {
            (Some(secret), None) => {
                self.create_credentials(&secret, index)?;
                Ok(true)
            }
            (Some(_), Some(_)) if !reads => Err(refused(
                "credentials_taken",
                &format!(
                    "Secret {secret_name} exists and Build {name} does not read it. Rename or delete the Secret, then connect the repository again."
                ),
                "build.source.access",
            )),
            (None, Some(_)) if !reads => Ok(false),
            (Some(secret), Some(kind)) if secret.type_.as_deref() == Some(kind.as_str()) => {
                let edits: Vec<DataEdit> = secret
                    .string_data
                    .into_iter()
                    .flatten()
                    .filter(|(key, _)| key != SSH_PRIVATE_KEY)
                    .map(|(key, value)| DataEdit::Set { key, value })
                    .collect();
                self.data(DataKind::Secret, &secret_name, &edits, None)?;
                Ok(true)
            }
            (Some(_), Some(kind)) => Err(refused(
                "credentials_kind_changed",
                &format!(
                    "Secret {secret_name} holds {kind} credentials. Stop building from source, then connect the repository again."
                ),
                "build.source.access",
            )),
            (None, Some(_)) => {
                if self
                    .builds_read()?
                    .iter()
                    .any(|(_, b)| b.reads(&secret_name))
                {
                    return Ok(false);
                }
                self.delete(&secrets(), &secret_name, None)?;
                Ok(true)
            }
            (None, None) => Ok(false),
        }
    }

    /// Edits `spec.env` of the `Build` `name`, whose working copy is at `at`. Values go in its
    /// Secret, which [`Self::write_build_env`] plans once. Returns whether it sets a value.
    pub(crate) fn edit_build_env(
        &mut self,
        at: usize,
        name: &str,
        edits: &[EnvEdit<SecretValueFrom>],
        index: usize,
    ) -> Result<bool, PlanError> {
        if edits.is_empty() {
            return Ok(false);
        }
        let secret = variables_name(name);
        let mut values = BTreeMap::new();
        for edit in edits {
            if let EnvEdit::Set(EnvSet {
                name: key,
                source: EnvSource::Value(value),
            }) = edit
            {
                let from = EnvSource::ValueFrom(SecretValueFrom::new(&secret, key));
                self.build_env(at, name, &EnvEdit::set(key, from))?;
                values.insert(key.clone(), value.clone());
            } else {
                self.build_env(at, name, edit)?;
            }
        }
        let sets = !values.is_empty();
        let planned = self.build_env.entry(name.to_owned()).or_default();
        planned.change = index;
        planned.values.extend(values);
        Ok(sets)
    }

    /// Plans the Secret of each `Build` whose variables changed, after all changes. A key the
    /// `Build` read goes when no `Build` reads it any more, and the Secret when no `Build` reads
    /// it.
    pub(crate) fn write_build_env(&mut self) -> Result<(), PlanError> {
        for (name, planned) in std::mem::take(&mut self.build_env) {
            let index = planned.change;
            self.write_build_secret(&name, planned)
                .map_err(|e| PlanError {
                    change: Some(index),
                    ..e
                })?;
        }
        Ok(())
    }

    fn write_build_secret(&mut self, name: &str, planned: BuildEnv) -> Result<(), PlanError> {
        let secret = variables_name(name);
        let before = build_read(self.served_build(name)?)?;
        let at = self.build(name)?;
        let after = build_read(self.current(at))?;
        let kept: BTreeSet<_> = after.variable_keys(&secret).collect();
        let values: Vec<NameValue> = planned
            .values
            .into_iter()
            .filter(|(key, _)| kept.contains(key))
            .map(|(name, value)| NameValue { name, value })
            .collect();
        let builds = self.builds_read()?;
        let read: BTreeSet<_> = builds
            .iter()
            .flat_map(|(_, b)| b.variable_keys(&secret))
            .collect();
        let unread: BTreeSet<_> = before
            .variable_keys(&secret)
            .filter(|key| !read.contains(key))
            .collect();
        let reads = before.reads(&secret);
        if builds.iter().any(|(_, b)| b.reads(&secret)) {
            self.build_variables(name, &values, &unread, reads, planned.change)?;
        } else if !unread.is_empty() && self.has_variables(name, reads)? {
            self.delete(&secrets(), &secret, None)?;
        }
        Ok(())
    }

    /// Whether the Secret of the variables of the `Build` `name` exists. One the `Build` does not
    /// read (`reads`) can still belong to the service.
    fn has_variables(&self, name: &str, reads: bool) -> Result<bool, PlanError> {
        let secret = variables_name(name);
        if let Some(found) = self.input.snapshot.secret(&secret) {
            let label = Some((LABEL_SERVICE, name));
            return Ok(reads || crate::made_for(&found.metadata, None, label));
        }
        let mut unread = self.input.reads.unreadable.iter();
        if reads && unread.any(|u| u.resource() == "secrets") {
            return Err(error(
                ErrorKind::Unavailable,
                SECRETS_UNREAD,
                format!("Zeabur could not read whether Secret {secret} exists."),
            ));
        }
        Ok(false)
    }

    /// Sets `variables` in the Secret of the `Build` `name` and removes the keys `unread`.
    fn build_variables(
        &mut self,
        name: &str,
        variables: &[NameValue],
        unread: &BTreeSet<&String>,
        reads: bool,
        index: usize,
    ) -> Result<(), PlanError> {
        if variables.is_empty() && unread.is_empty() {
            return Ok(());
        }
        let secret = variables_name(name);
        if self.has_variables(name, reads)? {
            let removed = unread.iter().map(|key| DataEdit::Remove {
                key: (*key).clone(),
            });
            let set = variables.iter().map(|v| DataEdit::Set {
                key: v.name.clone(),
                value: v.value.clone(),
            });
            let edits: Vec<DataEdit> = removed.chain(set).collect();
            return self.data(DataKind::Secret, &secret, &edits, None);
        }
        if variables.is_empty() {
            return Ok(());
        }
        let values = variables
            .iter()
            .map(|v| (v.name.as_str(), v.value.as_str()));
        let object = opaque_secret(&secret, &labels_of(name), values);
        self.create_object(&to_json(&object)?, index)
    }

    /// The `Build`s the plan read and creates, with edits so far.
    fn builds_read(&self) -> Result<Vec<(String, BuildRead)>, PlanError> {
        let resource = builds();
        let version = resource.api_version();
        let working = || {
            self.objects
                .iter()
                .filter(|w| w.target.api_version == version && w.target.plural == resource.resource)
        };
        let edited: BTreeMap<_, _> = working().map(|w| (&w.target.name, &w.current)).collect();
        let created = working().filter(|w| w.original.is_none());
        self.input
            .reads
            .objects
            .iter()
            .filter(|f| f.resource == resource)
            .map(|f| {
                let object = edited.get(&f.name).copied().unwrap_or(&f.object);
                (&f.name, object)
            })
            .chain(created.map(|w| (&w.target.name, &w.current)))
            .map(|(name, object)| Ok((name.clone(), build_read(object)?)))
            .collect()
    }

    /// The long-running service a `Build` feeds. A Job or CronJob runs to completion, so it has
    /// none.
    fn built_workload(&self, reference: &WorkloadRef) -> Result<Workload<'a>, PlanError> {
        let found = self.editable_workload(reference)?;
        if matches!(found.kind(), WorkloadKind::Job | WorkloadKind::CronJob) {
            return Err(error(
                ErrorKind::Invalid,
                "not_updatable",
                format!(
                    "{} {} runs to completion; only a long-running service is built.",
                    reference.kind.as_str(),
                    reference.name,
                ),
            ));
        }
        Ok(found)
    }

    /// Deletes `Build` `name` and the Secrets Zeabur made for its repository credentials and its
    /// variables. Each stays while another `Build` reads it.
    pub(crate) fn delete_build(&mut self, name: &str) -> Result<(), PlanError> {
        self.delete(&builds(), name, None)?;
        let read = self.builds_read()?;
        for secret in [credentials_name(name), variables_name(name)] {
            let own = read.iter().any(|(n, b)| n == name && b.reads(&secret));
            let shared = read.iter().any(|(n, b)| n != name && b.reads(&secret));
            if own && !shared && self.input.snapshot.secret(&secret).is_some() {
                self.delete(&secrets(), &secret, None)?;
            }
        }
        Ok(())
    }

    /// Offer every matching Build. Only the service label grants ownership.
    pub(crate) fn offer_builds(
        &self,
        workload: &WorkloadRef,
        owned: &mut Owned,
    ) -> Result<(), PlanError> {
        let all = self.workloads();
        let is_this = |w: &Workload<'_>| w.kind() == workload.kind && w.name() == workload.name;
        let this = self.workload(workload)?;
        let builds_read = self.builds_read()?;
        let runs = self.input.reads.build_runs.and_then(|objects| {
            objects
                .iter()
                .map(|f| serde_json::from_value(f.object.clone()).ok())
                .collect::<Option<Vec<_>>>()
        });
        let matches = sources(this, self.input.snapshot, &builds_read, runs.as_deref());
        for (name, build) in builds_read {
            let made_for = label(build.0.metadata.labels.as_ref(), LABEL_SERVICE);
            let made = made_for == Some(workload.name.as_str());
            if !made {
                if !matches.values().any(|m| m.candidates.contains(&name)) {
                    continue;
                }
                if !matches.values().any(|m| {
                    m.build.as_ref() == Some(&name)
                        && m.reason != Some(zeabur_model::BuildMatchReason::Repository)
                }) {
                    owned.repository_only.insert(name.clone());
                }
            }
            let users: Vec<WorkloadRef> = all
                .iter()
                .filter(|w| {
                    !is_this(w) && !self.deletes(&LocalObjectRef::of_workload(&w.reference()))
                })
                .filter(|w| build.feeds(w.pod_spec()) || !made && made_for == Some(w.name()))
                .map(|w| WorkloadRef {
                    kind: w.kind(),
                    name: w.name().to_owned(),
                })
                .collect();
            owned.offer(builds(), &build.0.metadata, &name, made, users);
        }
        Ok(())
    }

    pub(crate) fn remove_build(&mut self, reference: &WorkloadRef) -> Result<(), PlanError> {
        let name = reference.name.as_str();
        let found = self.built_workload(reference)?;
        let mut others = self.builds_read()?;
        let Some(at) = others.iter().position(|(n, _)| n == name) else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_build",
                format!("There is no Build named {name}."),
            ));
        };
        let (_, build) = others.swap_remove(at);
        let Some(repository) = build.repository().map(str::to_owned) else {
            return Err(error(
                ErrorKind::Invalid,
                "no_output",
                format!("Build {name} names no image to push."),
            ));
        };
        self.impact.extend(
            zeabur_graph::workloads(self.input.snapshot)
                .into_iter()
                .filter(|w| w.reference() != *reference && build.feeds(w.pod_spec()))
                .map(Workload::reference),
        );
        self.delete_build(name)?;
        let spec = self.pod_spec(found)?;
        let latest = build.latest();
        for container in &spec.containers {
            let Some(image) = container.image.as_deref() else {
                continue;
            };
            if !runs_from(image, &repository) {
                continue;
            }
            let pinned = pinned(image, latest);
            if pinned != image {
                self.image(reference, Some(&container.name), pinned)?;
            }
        }
        let keel = found
            .meta()
            .annotations
            .as_ref()
            .and_then(|a| a.get(KEEL_POLICY))
            .is_some_and(|p| p != KEEL_NEVER);
        if keel && !others.iter().any(|(_, other)| other.feeds(Some(&spec))) {
            self.auto_update(reference, &Update::Off)?;
        }
        Ok(())
    }
}

/// Whether `image` is in `repository`, whatever its tag or digest.
fn runs_from(image: &str, repo: &str) -> bool {
    repository(image) == repository(repo)
}

/// The image a container keeps once nothing builds it: the `Build`'s newest, `latest`, with its
/// digest when the container runs that tag; else what it runs.
fn pinned<'a>(image: &'a str, latest: Option<&'a str>) -> &'a str {
    match latest {
        Some(latest)
            if !image.contains('@')
                && images::tag(image).is_some_and(|t| images::tag(latest) == Some(t)) =>
        {
            latest
        }
        _ => image,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_branch_rule_is_the_described_pattern_and_no_lock_file() {
        let pattern = regex::Regex::new(BRANCH_PATTERN).unwrap();
        for branch in [
            "main",
            "release/1.4",
            "feature/a.b_c-d",
            "/main",
            "a//b",
            "a/",
            "a..b",
            "a b",
            ".",
        ] {
            assert_eq!(is_branch(branch), pattern.is_match(branch), "{branch}");
        }
        assert!(pattern.is_match("main.lock"));
        assert!(!is_branch("main.lock"));
    }

    #[test]
    fn a_repository_reads_from_each_url_form() {
        let repo = |host: &str, path: &str| {
            Some(Repository {
                host: host.to_owned(),
                path: path.to_owned(),
            })
        };
        assert_eq!(
            parse_repository("https://GitHub.com/acme/web.git/"),
            repo("github.com", "acme/web")
        );
        assert_eq!(
            parse_repository("git@gitlab.com:group/sub/web.git"),
            repo("gitlab.com", "group/sub/web")
        );
        assert_eq!(
            parse_repository("ssh://git@git.example.com:2222/acme/web.git"),
            repo("git.example.com:2222", "acme/web")
        );
        for bad in [
            "https://user:pw@github.com/acme/web",
            "ftp://github.com/acme/web",
            "https://github.com/acme",
            "git@github.com:/acme/web",
            "github.com/acme/web",
        ] {
            assert_eq!(parse_repository(bad), None, "{bad}");
        }
        assert_eq!(
            deploy_key_host("https://git.example.com:8443/acme/web").as_deref(),
            Some("git.example.com")
        );
        assert_eq!(
            deploy_key_host("ssh://git@git.example.com:2222/acme/web").as_deref(),
            Some("git.example.com:2222")
        );
    }
}
