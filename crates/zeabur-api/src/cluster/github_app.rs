//! The cluster's GitHub App, which Zeabur Builder builds private GitHub repositories with: made
//! from the browser, installed on GitHub, and granted to projects.
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/github-app` | the App, its installations and their projects, and whether the person may change them |
//! | `POST /api/v1/cluster/github-app/manifest` | a sealed `state` for GitHub's manifest flow, bound to the person for an hour |
//! | `GET /api/v1/cluster/github-app/form` | where the page [`CONTINUE_PATH`] sends the manifest, and the manifest |
//! | `POST /api/v1/cluster/github-app/conversion` | turns the code GitHub sent back into the App, and plans storing it; writes nothing |
//! | `POST /api/v1/cluster/github-app/plan` | what granting an installation to projects writes; writes nothing |
//! | `POST /api/v1/cluster/github-app/apply` | sends the writes of a plan |
//! | `GET /api/v1/projects/{p}/github-app` | the installations granted to the project, and the repositories each can build |
//!
//! Zeabur Builder reads the App from the Secret [`SECRET`] in [`NAMESPACE`] (`app-id`,
//! `client-id`, `private-key`, `webhook-secret`, and `api-url` off github.com), and which
//! namespaces may use an installation from the ConfigMap [`GRANTS`] there: key the installation
//! ID, value the namespaces as `<namespace>/<UID>`, `,`-separated, or `*` for every namespace.
//! Zeabur writes both, as the person, through a plan, so RBAC in `builder-system` decides who may:
//! in practice a cluster administrator, with admin rights. Zeabur grants itself nothing.
//!
//! Builder reads UIDs from version [`GRANTS_BY_UID`]. While an older one runs, a plan that
//! grants anything is refused ([`BuilderUpdate`]).
//!
//! GitHub's manifest flow [gh-manifest] makes the App. The browser posts the manifest to GitHub
//! from the web interface's page [`CONTINUE_PATH`], which the server sends with GitHub's origin
//! in `form-action`; every other page keeps `'self'`. GitHub sends the browser back with a code and
//! the `state`; the conversion opens the `state`, checks it is the person's and fresh, and
//! exchanges the code once. The private key and the webhook secret travel only sealed to the
//! Secret, the person and ten minutes, and the plan shows the Secret with its values hidden.
//!
//! Project members cannot read `builder-system`, so a grant also writes what the project may
//! build into the project: the ConfigMap [`PROJECT_CONFIG_MAP`], one key per installation, with
//! the account and the repositories it could read when the grant was planned. Builder never
//! reads it; it only fills the repository picker. Granting again refreshes it.
//!
//! [gh-manifest]: https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{RawQuery, State};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::dns::is_dns_label;
use zeabur_core::message::Message;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Secret};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, DynamicObject, ResourceRef};
use zeabur_model::AccessReview;
use zeabur_plan::Write;

use crate::error::{ApiError, Problems, get_read, read_problem, to_json};
use crate::extract::{Json, Path};
use crate::github::{self, Conversion, GitHub};
use crate::handlers::{AppState, Person};
use crate::sealing as token;
use crate::writes::{self, ClusterWrite, Sealer, WriteTarget};

/// Zeabur Builder's namespace.
pub const NAMESPACE: &str = "builder-system";
/// The App's Secret, as Builder's chart names it (`githubApp.secretName`).
pub const SECRET: &str = "github-app";
/// Which namespaces may use which installation (`githubApp.grantsName`).
pub const GRANTS: &str = "github-app-installations";
/// The ConfigMap in a project with the installations granted to it.
pub const PROJECT_CONFIG_MAP: &str = "zeabur-github-app";
/// The label of [`PROJECT_CONFIG_MAP`].
pub const LABEL: &str = "zeabur.com/github-app";
/// The annotation Builder's own setup puts on the Secret: the App's page.
pub const PAGE_ANNOTATION: &str = "builder.zeabur.com/github-app";
/// Builder's Deployment, in [`NAMESPACE`].
const BUILDER: &str = "zeabur-builder";
/// The first version of Zeabur Builder that reads the UIDs of [`GRANTS`].
pub const GRANTS_BY_UID: Version = Version::new(0, 4, 0);
/// The web interface's page that sends the manifest to GitHub.
pub const CONTINUE_PATH: &str = "/cluster/github-app/continue";
const STATE_PREFIX: &str = "ghs1.";
/// How long the manifest flow may take, as long as GitHub keeps the code.
const STATE_SECONDS: i64 = 60 * 60;
const HIDDEN: &str = "(hidden)";

/// The cluster's GitHub App.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubApp {
    /// Zeabur Builder's namespace, where the App is kept.
    pub namespace: String,
    /// The App; absent when there is none, or when the person may not read its Secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<GitHubAppView>,
    /// Whether the person may make the App and grant its installations.
    pub can_change: AccessReview,
    /// The App's installations; absent when they could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installations: Option<Vec<GitHubInstallation>>,
    /// Why the installations could not be read: the Secret is unusable, or GitHub did not answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installations_problem: Option<Problem>,
    /// Set when the Zeabur Builder in the cluster is too old for the grants Zeabur writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builder_update: Option<BuilderUpdate>,
    /// Where people open GitHub, `https://github.com`.
    pub web_url: String,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// The update Zeabur Builder needs before an installation can be granted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuilderUpdate {
    /// The oldest version that reads the grants.
    pub needed: String,
}

/// The App, without its keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubAppView {
    /// Its page on GitHub, `https://github.com/apps/<slug>`; empty when not known.
    pub html_url: String,
    /// Where to install it on an account; empty when not known.
    pub install_url: String,
    /// Whether it receives push events; without, Builder asks for new commits every minute.
    pub webhook: bool,
}

/// One installation of the App, and the projects it is granted to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubInstallation {
    /// Its ID.
    pub id: i64,
    /// GitHub no longer lists this installation. Only its ID and grants are known.
    pub missing: bool,
    /// The user or organization it is installed on.
    pub account: String,
    /// `User` or `Organization`.
    pub account_type: String,
    /// `all` or `selected` repositories.
    pub repository_selection: String,
    /// Its settings page on GitHub.
    pub settings_url: String,
    /// The namespaces its grant names, by name.
    pub grants: Vec<GitHubGrant>,
    /// Every namespace may use it (`*`).
    pub every_namespace: bool,
}

/// A namespace that the grant of an installation names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubGrant {
    /// Its name.
    pub namespace: String,
    /// Whether it may use the installation.
    pub state: GitHubGrantState,
}

/// Whether a namespace that a grant names may use the installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum GitHubGrantState {
    /// It may.
    Granted,
    /// Not until the grant is saved again: it names the namespace without its UID.
    Unsaved,
    /// No: the grant is of an earlier namespace of this name.
    Recreated,
    /// No: the namespace is gone, or is being deleted.
    Gone,
}

impl GitHubGrantState {
    /// Whether the person who saved the grant meant the namespace of this name that exists now,
    /// as far as the grant tells.
    const fn holds(self) -> bool {
        matches!(self, Self::Granted | Self::Unsaved)
    }
}

/// What the manifest flow needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubManifestRequest {
    /// The App's name on GitHub, unique there, at most 34 characters.
    #[schema(min_length = 1, max_length = 34)]
    pub name: String,
    /// Where GitHub sends the browser back, `https://<zeabur>/settings/github-app`.
    pub redirect_url: String,
    /// Builder's webhook URL, `https://<host>/hooks/github-app`; empty when its receiver is off.
    #[serde(default)]
    pub webhook_url: String,
    /// The organization to make the App in; empty for the person's own account.
    #[serde(default)]
    pub organization: String,
}

/// The state of a manifest flow.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubManifest {
    /// Open this page, which sends the manifest to GitHub.
    pub form_url: String,
}

/// The form that sends the manifest to GitHub.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GitHubManifestForm {
    /// The App's name on GitHub.
    pub name: String,
    /// The organization the App is made in; empty for the person's own account.
    pub organization: String,
    /// Where the form posts: GitHub's new App page, with the `state`.
    pub action: String,
    /// The `manifest` field, JSON.
    pub manifest: String,
}

/// What GitHub sent back.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct GitHubConversionRequest {
    /// The `code` query parameter.
    pub code: String,
    /// The `state` query parameter.
    pub state: String,
}

/// An installation to grant to projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubGrantRequest {
    /// The installation.
    pub installation_id: i64,
    /// The namespaces that may use it, all of them; empty takes it from every namespace.
    pub namespaces: Vec<String>,
}

/// What the person should know before applying a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum GitHubAppWarning {
    /// The cluster has an App already; Builds of its installations stop working.
    ReplacesApp,
    /// The App receives no push events, so Builder asks GitHub for new commits every minute.
    NoWebhook,
    /// Every namespace could use the installation (`*`); afterwards only those chosen can.
    WasEveryNamespace,
    /// Namespaces lose the installation; their Builds of its repositories stop.
    RemovesNamespaces,
}

/// A plan: the writes to send to `apply`.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubAppPlan {
    /// The writes, in order; empty when nothing changes.
    pub writes: Vec<ClusterWrite>,
    /// When the sealed values of the writes stop opening; absent when none are sealed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
    /// What to know first.
    pub warnings: Vec<GitHubAppWarning>,
}

/// The writes of a plan to send.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct GitHubAppApply {
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// What an apply wrote.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GitHubAppApplied {
    /// The objects written, `Kind/name`.
    pub written: Vec<String>,
}

/// The installations granted to a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGitHubApp {
    /// The installations, by account.
    pub installations: Vec<ProjectInstallation>,
}

/// An installation granted to a project, as the grant left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInstallation {
    /// Its ID.
    pub id: i64,
    /// The user or organization it is installed on.
    pub account: String,
    /// The repositories it could read.
    pub repositories: Vec<ProjectRepository>,
    /// When the list was read from GitHub.
    pub refreshed_at: Timestamp,
}

/// A repository a project may build with an installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRepository {
    /// `owner/name`.
    pub full_name: String,
    /// Its default branch.
    pub default_branch: String,
    /// Whether it is private.
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FlowState {
    person: String,
    groups: Vec<String>,
    request: GitHubManifestRequest,
    expires_at: i64,
}

fn config_maps() -> ResourceRef {
    ResourceRef::of::<ConfigMap>()
}

fn secrets() -> ResourceRef {
    ResourceRef::of::<Secret>()
}

fn problem(kind: Kind, detail: impl Into<String>) -> ApiError {
    ApiError::from(Problem::new(kind, detail))
}

fn github_problem(error: &str) -> ApiError {
    let mut problem = Problem::new(Kind::Unavailable, format!("GitHub: {error}"));
    "GitHub did not answer as expected".clone_into(&mut problem.title);
    problem.summary = Message::new("problem.summary.github").with("detail", error);
    problem.fix_for_occasion(
        "Try again. If it keeps failing, check that the cluster can reach GitHub.",
        Message::new("problem.github.fix"),
    );
    ApiError::from(problem)
}

async fn permission(cluster: &dyn Cluster, plural: &str) -> AccessReview {
    let right = Denied::new("create", "", plural, Some(NAMESPACE), None);
    AccessReview::from(cluster.review_access(&right).await)
}

#[expect(
    clippy::disallowed_types,
    reason = "the object as the cluster port answers it, for its `data` and version"
)]
async fn find(
    cluster: &dyn Cluster,
    resource: &ResourceRef,
    namespace: &str,
    name: &str,
) -> Result<Option<DynamicObject>, ApiError> {
    let namespace = (resource.kind != "Namespace").then_some(namespace);
    cluster
        .find_object(resource, namespace, name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("{} {name}", resource.kind),
                get_read("", &resource.resource, namespace, name),
            )
        })
}

/// The `data` of a ConfigMap or a Secret, as the object holds it.
#[derive(Deserialize)]
struct DataView {
    #[serde(default)]
    data: BTreeMap<String, String>,
}

#[expect(
    clippy::disallowed_types,
    reason = "the object as the cluster port answers it, for its `data` and version"
)]
fn data_of(object: Option<&DynamicObject>) -> BTreeMap<String, String> {
    object
        .and_then(|o| DataView::deserialize(&o.data).ok())
        .map_or_default(|view| view.data)
}

/// The namespaces of a grant, by name, and whether it is for every namespace. `uids` are the
/// namespaces that exist. With `by_name`, Builder is too old for UIDs, and a name alone counts.
fn grant_of(
    value: &str,
    uids: &BTreeMap<String, String>,
    by_name: bool,
) -> (Vec<GitHubGrant>, bool) {
    let mut every = false;
    let mut found: BTreeMap<&str, GitHubGrantState> = BTreeMap::new();
    for entry in value
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|n| !n.is_empty())
    {
        if entry == "*" {
            every = true;
            continue;
        }
        let (name, uid) = entry.split_once('/').unwrap_or((entry, ""));
        let state = match uids.get(name) {
            None => GitHubGrantState::Gone,
            Some(_) if uid.is_empty() && by_name => GitHubGrantState::Granted,
            Some(_) if uid.is_empty() => GitHubGrantState::Unsaved,
            Some(live) if live == uid => GitHubGrantState::Granted,
            Some(_) => GitHubGrantState::Recreated,
        };
        let kept = found.entry(name).or_insert(state);
        *kept = state.min(*kept);
    }
    let grants = found
        .into_iter()
        .map(|(namespace, state)| GitHubGrant {
            namespace: namespace.to_owned(),
            state,
        })
        .collect();
    (grants, every)
}

/// The UIDs of the namespaces that exist and are not being deleted, by name.
async fn uids(cluster: &dyn Cluster) -> Result<BTreeMap<String, String>, ApiError> {
    let namespaces = cluster.namespaces().await.map_err(|e| {
        read_problem(
            e,
            "the namespaces",
            crate::error::list_read("", "namespaces", None),
        )
    })?;
    Ok(namespaces
        .into_iter()
        .filter(|n| n.metadata.deletion_timestamp.is_none())
        .filter_map(|n| n.metadata.name.zip(n.metadata.uid))
        .collect())
}

/// The update Builder needs before it reads UIDs. Its Deployment says which version runs: a chart
/// of [`GRANTS_BY_UID`] or later labels it.
async fn builder_update(cluster: &dyn Cluster) -> Result<Option<BuilderUpdate>, ApiError> {
    let found = cluster
        .find::<Deployment>(Some(NAMESPACE), BUILDER)
        .await
        .map_err(|e| {
            let read = get_read("apps", "deployments", Some(NAMESPACE), BUILDER);
            read_problem(e, "Zeabur Builder's Deployment", read)
        })?;
    let Some(deployment) = found else {
        return Ok(None);
    };
    let labels = deployment.metadata.labels.unwrap_or_default();
    let version = labels.get("app.kubernetes.io/version");
    let outdated = version.is_none_or(|v| older(v));
    Ok(outdated.then(|| BuilderUpdate {
        needed: GRANTS_BY_UID.to_string(),
    }))
}

/// Whether `version` is older than [`GRANTS_BY_UID`]. A pre-release of that version is not.
fn older(version: &str) -> bool {
    Version::parse(version).is_ok_and(|v| {
        (v.major, v.minor, v.patch)
            < (
                GRANTS_BY_UID.major,
                GRANTS_BY_UID.minor,
                GRANTS_BY_UID.patch,
            )
    })
}

fn builder_too_old(BuilderUpdate { needed }: &BuilderUpdate) -> ApiError {
    let mut refused = Problem::new(
        Kind::Conflict,
        "This version of Zeabur Builder does not read the UIDs of projects.",
    );
    refused.summary = Message::new("problem.summary.githubGrantBuilder").with("needed", needed);
    refused.fix_for_occasion(
        format!("Update Zeabur Builder to {needed} or later, then save again."),
        Message::new("problem.githubGrantBuilder.fix").with("needed", needed),
    );
    ApiError::from(refused)
}

fn project_gone(project: &str) -> ApiError {
    let mut refused = Problem::new(
        Kind::Invalid,
        format!("There is no project {project}, or it is being deleted."),
    );
    refused.summary = Message::new("problem.summary.githubGrantGone").with("project", project);
    refused.fix_for_occasion(
        "Open the list again and choose from the projects it shows.",
        Message::new("problem.githubGrantGone.fix"),
    );
    ApiError::from(refused)
}

/// Builder's message for an `api-url` that is not https.
const API_URL_NOT_HTTPS: &str = "`api-url` must be an https URL";

/// Why the Secret's `api-url` is refused, in Builder's words. The address of Zeabur's own
/// settings is the administrator's and is not checked.
fn api_url_problem(api_url: &str, configured: &str) -> Option<&'static str> {
    if api_url == configured {
        return None;
    }
    match api_url.strip_prefix("https://") {
        None => Some(API_URL_NOT_HTTPS),
        Some(rest) if rest.split('/').next().is_none_or(str::is_empty) => {
            Some("`api-url` has no host")
        }
        Some(_) => None,
    }
}

/// The App's credentials from its Secret, read as the person: `(issuer, private key, API)`.
async fn credentials(
    cluster: &dyn Cluster,
    default_api: &str,
) -> Result<(String, String, String), ApiError> {
    let values = cluster
        .reveal_secret(NAMESPACE, SECRET)
        .await
        .map_err(|e| {
            read_problem(
                e,
                "the GitHub App's private key",
                get_read("", "secrets", Some(NAMESPACE), SECRET),
            )
        })?;
    let value = |key: &str| {
        values
            .get(key)
            .and_then(|v| std::str::from_utf8(v).ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let issuer = value("client-id").or_else(|| value("app-id"));
    let (Some(issuer), Some(key)) = (issuer, value("private-key")) else {
        return Err(problem(
            Kind::Invalid,
            format!("The Secret {SECRET} in {NAMESPACE} has no app-id or private-key."),
        ));
    };
    let api = value("api-url").map(|v| v.trim_end_matches('/').to_owned());
    if let Some(why) = api
        .as_deref()
        .and_then(|api| api_url_problem(api, default_api.trim_end_matches('/')))
    {
        let mut refused = Problem::new(Kind::Invalid, why);
        refused.summary = Message::new("problem.summary.githubApiUrl");
        refused.fix_for_occasion(
            "Set `api-url` in the Secret to the https address of GitHub's API.",
            Message::new("problem.githubApiUrl.fix"),
        );
        return Err(ApiError::from(refused));
    }
    Ok((issuer, key, api.unwrap_or_else(|| default_api.to_owned())))
}

fn client(state: &AppState) -> Result<&zeabur_http::Https, ApiError> {
    state.github.as_ref().ok_or_else(|| {
        problem(
            Kind::Internal,
            "Zeabur could not set up TLS when it started, so it cannot reach GitHub.",
        )
    })
}

/// The reads of `GET /cluster/github-app` that decide whether the page opens: the App's Secret
/// and its installations' ConfigMap.
pub(crate) fn reads() -> Vec<Denied> {
    vec![
        get_read("", "secrets", Some(NAMESPACE), SECRET),
        get_read("", "configmaps", Some(NAMESPACE), GRANTS),
    ]
}

/// Whether the person may open GitHub App: see [`crate::head`].
#[utoipa::path(head, path = "/api/v1/cluster/github-app", tag = "cluster",
    operation_id = "checkGitHubApp", responses((status = 200, description = "The person may open the page."), (status = 403, description = "None of its reads is allowed."), (status = 503, description = "Whether it is allowed could not be checked.")))]
pub(crate) async fn head(Person(cluster): Person) -> axum::http::StatusCode {
    crate::head::status(cluster.as_ref(), &reads()).await
}

/// The App, its installations and their projects. The installations are read from GitHub with
/// the App's private key, read as the person; a person who may not read it sees the App without
/// them.
#[utoipa::path(get, path = "/api/v1/cluster/github-app", tag = "cluster",
    operation_id = "getGitHubApp",
    responses((status = 200, body = GitHubApp),
              Problems<401>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<GitHubApp>, ApiError> {
    let cluster = cluster.as_ref();
    crate::head::require(cluster, &reads(), "the GitHub App").await?;
    let mut unreadable = Vec::new();
    let mut read = async |resource: ResourceRef, name: &str| match cluster
        .find_object(&resource, Some(NAMESPACE), name)
        .await
    {
        Ok(object) => Ok(object),
        Err(error) => {
            let refusal = error
                .into_unreadable(resource.got(Some(NAMESPACE), name))
                .map_err(|e| ApiError::from(e.into_problem("the GitHub App")))?;
            unreadable.push(zeabur_kube::Unreadable::into_status(refusal));
            Ok::<_, ApiError>(None)
        }
    };
    let secret = read(secrets(), SECRET).await?;
    let grants = read(config_maps(), GRANTS).await?;
    let app = secret.as_ref().map(|s| {
        let html_url = s
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get(PAGE_ANNOTATION))
            .map_or("", String::as_str)
            .trim_end_matches('/')
            .to_owned();
        GitHubAppView {
            install_url: if html_url.is_empty() {
                String::new()
            } else {
                format!("{html_url}/installations/new")
            },
            html_url,
            webhook: data_of(Some(s)).contains_key("webhook-secret"),
        }
    });
    let can_change = permission(cluster, "secrets")
        .await
        .and(permission(cluster, "configmaps").await);
    // A plan that grants something says what could not be read.
    let builder_update = builder_update(cluster).await.ok().flatten();
    let (installations, installations_problem) = if app.is_some() {
        match listed(&state, cluster, grants.as_ref(), builder_update.is_some()).await {
            Ok(list) => (Some(list), None),
            Err(why) => (None, Some(*why.0)),
        }
    } else {
        (None, None)
    };
    Ok(Json(GitHubApp {
        namespace: NAMESPACE.to_owned(),
        app,
        can_change,
        installations,
        installations_problem,
        builder_update,
        web_url: state.settings.github.web_url.clone(),
        errors: unreadable,
    }))
}

#[expect(
    clippy::disallowed_types,
    reason = "the object as the cluster port answers it, for its `data` and version"
)]
async fn listed(
    state: &AppState,
    cluster: &dyn Cluster,
    grants: Option<&DynamicObject>,
    by_name: bool,
) -> Result<Vec<GitHubInstallation>, ApiError> {
    let (issuer, key, api) = credentials(cluster, &state.settings.github.api_url).await?;
    let http = client(state)?;
    let jwt =
        github::jwt(&issuer, &key, (state.clock)().as_second()).map_err(|e| github_problem(&e))?;
    let found = GitHub { http, api: &api }
        .installations(&jwt)
        .await
        .map_err(|e| github_problem(&e))?;
    let uids = uids(cluster).await?;
    let mut granted = data_of(grants);
    let mut installations: Vec<_> = found
        .into_iter()
        .map(|i| {
            let grant = granted.remove(&i.id.to_string()).unwrap_or_default();
            let (grants, every_namespace) = grant_of(&grant, &uids, by_name);
            GitHubInstallation {
                id: i.id,
                missing: false,
                account: i.account.login,
                account_type: i.account.kind,
                repository_selection: i.repository_selection,
                settings_url: i.html_url,
                grants,
                every_namespace,
            }
        })
        .collect();
    for (key, grant) in granted {
        let Ok(id) = key.parse::<i64>() else { continue };
        if id <= 0 || key != id.to_string() {
            continue;
        }
        let (grants, every_namespace) = grant_of(&grant, &uids, by_name);
        installations.push(GitHubInstallation {
            id,
            missing: true,
            account: String::new(),
            account_type: String::new(),
            repository_selection: String::new(),
            settings_url: String::new(),
            grants,
            every_namespace,
        });
    }
    Ok(installations)
}

/// The `state` GitHub sent back is expired, altered, or from another server.
fn flow_problem() -> ApiError {
    problem(
        Kind::BadRequest,
        "This link expired, or it is not from this server. Start again from the \
         cluster page.",
    )
}

fn person_mismatch() -> ApiError {
    problem(
        Kind::Forbidden,
        "Someone else started this, or you started it with other group memberships.",
    )
}

fn sealed<T: Serialize>(state: &AppState, prefix: &str, claims: &T) -> Result<String, ApiError> {
    token::sign_as(&*writes::plan_key(state)?, prefix, claims).map_err(|_random| {
        problem(
            Kind::Internal,
            "The system random number generator failed, so Zeabur could not seal the state.",
        )
    })
}

/// The longest name GitHub takes for an App.
pub const NAME_MAX: usize = 34;

/// What is wrong with a manifest request, in words for the person. The redirect URL must have
/// the origin (scheme, host and port) of `public_url`, when the server was started with one.
fn manifest_problem(
    request: &GitHubManifestRequest,
    public_url: Option<&str>,
) -> Option<&'static str> {
    let name = request.name.trim();
    let redirect = url::Url::parse(&request.redirect_url)
        .ok()
        .filter(|u| matches!(u.scheme(), "https" | "http"));
    let foreign = |public: &str| {
        let public = url::Url::parse(public).ok().map(|u| u.origin());
        public.is_none() || public != redirect.as_ref().map(url::Url::origin)
    };
    if name.is_empty() || name.chars().count() > NAME_MAX {
        Some("A GitHub App's name has 1 to 34 characters.")
    } else if redirect.is_none() || public_url.is_some_and(foreign) {
        Some("GitHub sends you back to Zeabur's own address only.")
    } else if !request.webhook_url.is_empty() && !request.webhook_url.starts_with("https://") {
        Some("The webhook URL starts with https://.")
    } else if !request.organization.is_empty()
        && !request
            .organization
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        Some("An organization's name has letters, digits and -.")
    } else {
        None
    }
}

/// The manifest of the App [gh-manifest-params]: read the repositories, set commit statuses,
/// and receive pushes when Builder's receiver has a URL.
///
/// [gh-manifest-params]: https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest#github-app-manifest-parameters
fn manifest_of(request: &GitHubManifestRequest) -> Manifest<'_> {
    let hooked = !request.webhook_url.is_empty();
    Manifest {
        name: request.name.trim(),
        url: "https://github.com/zeabur-oss/builder",
        description: "Builds container images of pushed commits with Zeabur Builder.",
        redirect_url: &request.redirect_url,
        public: false,
        default_permissions: AppPermissions {
            contents: "read",
            metadata: "read",
            statuses: "write",
        },
        hook_attributes: hooked.then_some(HookAttributes {
            url: &request.webhook_url,
            active: true,
        }),
        default_events: hooked.then_some(["push"]),
    }
}

#[derive(Serialize)]
struct Manifest<'a> {
    name: &'a str,
    url: &'static str,
    description: &'static str,
    redirect_url: &'a str,
    public: bool,
    default_permissions: AppPermissions,
    #[serde(skip_serializing_if = "Option::is_none")]
    hook_attributes: Option<HookAttributes<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_events: Option<[&'static str; 1]>,
}

#[derive(Serialize)]
struct AppPermissions {
    contents: &'static str,
    metadata: &'static str,
    statuses: &'static str,
}

#[derive(Serialize)]
struct HookAttributes<'a> {
    url: &'a str,
    active: bool,
}

/// Starts GitHub's manifest flow: a `state` sealed for the person, valid for an hour, and the
/// page that sends the manifest to GitHub. Writes nothing. A person who may not write Builder's
/// Secret, and a cluster without Zeabur Builder, are refused here, before GitHub makes an App
/// that Zeabur could not store.
#[utoipa::path(post, path = "/api/v1/cluster/github-app/manifest", tag = "cluster",
    operation_id = "startGitHubAppManifest", request_body = GitHubManifestRequest,
    responses((status = 200, body = GitHubManifest),
              Problems<403>,
              Problems<422>))]
pub(crate) async fn manifest(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<GitHubManifestRequest>,
) -> Result<Json<GitHubManifest>, ApiError> {
    if let Some(why) = manifest_problem(&request, state.settings.public_url.as_deref()) {
        return Err(problem(Kind::Invalid, why));
    }
    let can_change = permission(cluster.as_ref(), "secrets")
        .await
        .and(permission(cluster.as_ref(), "configmaps").await);
    if can_change.is_denied() {
        return Err(problem(
            Kind::Forbidden,
            format!(
                "Only a cluster admin can set up the GitHub App: the cluster does not let you \
                 create Secrets and ConfigMaps in {NAMESPACE}."
            ),
        ));
    }
    builder_installed(cluster.as_ref()).await?;
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let claims = FlowState {
        person: identity.username,
        groups: identity.groups,
        request,
        expires_at: (state.clock)().as_second().saturating_add(STATE_SECONDS),
    };
    let sealed = sealed(&state, STATE_PREFIX, &claims)?;
    let query: String = form_urlencoded::Serializer::new(String::new())
        .append_pair("state", &sealed)
        .finish();
    Ok(Json(GitHubManifest {
        form_url: format!("{CONTINUE_PATH}?{query}"),
    }))
}

/// Where the page [`CONTINUE_PATH`] sends the manifest, and the manifest. Anyone with the
/// `state` may read them; the conversion checks the person.
#[utoipa::path(get, path = "/api/v1/cluster/github-app/form", tag = "cluster",
    operation_id = "getGitHubAppForm",
    params(("state" = String, Query, description = "The state `manifest` answered")),
    responses((status = 200, body = GitHubManifestForm),
              Problems<400>))]
pub(crate) async fn form(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
) -> Result<Json<GitHubManifestForm>, ApiError> {
    let sealed = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(k, _)| k == "state")
        .map_or_default(|(_, v)| v.into_owned());
    let claims = writes::plan_key(&state)
        .ok()
        .and_then(|key| token::open_as::<FlowState>(&key, STATE_PREFIX, &sealed).ok())
        .filter(|c| (state.clock)().as_second() < c.expires_at)
        .ok_or_else(flow_problem)?;
    let web = state.settings.github.web_url.trim_end_matches('/');
    let organization = claims.request.organization.as_str();
    let path = if organization.is_empty() {
        "/settings/apps/new".to_owned()
    } else {
        format!("/organizations/{organization}/settings/apps/new")
    };
    let query: String = form_urlencoded::Serializer::new(String::new())
        .append_pair("state", &sealed)
        .finish();
    Ok(Json(GitHubManifestForm {
        name: claims.request.name.clone(),
        organization: organization.to_owned(),
        action: format!("{web}{path}?{query}"),
        manifest: serde_json::to_string(&manifest_of(&claims.request)).unwrap_or_default(),
    }))
}

/// Turns the code GitHub sent back into the App, and plans storing it in Builder's Secret;
/// writes nothing. The private key and the webhook secret travel only sealed.
#[utoipa::path(post, path = "/api/v1/cluster/github-app/conversion", tag = "cluster",
    operation_id = "convertGitHubApp", request_body = GitHubConversionRequest,
    responses((status = 200, body = GitHubAppPlan),
              Problems<400>,
              Problems<403>,
              Problems<503>))]
pub(crate) async fn conversion(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<GitHubConversionRequest>,
) -> Result<Json<GitHubAppPlan>, ApiError> {
    let opened: FlowState =
        token::open_as(&*writes::plan_key(&state)?, STATE_PREFIX, &request.state)
            .map_err(|_error| flow_problem())?;
    if (state.clock)().as_second() >= opened.expires_at {
        return Err(flow_problem());
    }
    let sealer = writes::sealer(&state, cluster.as_ref()).await?;
    let person = sealer.person();
    if (person.username.as_str(), person.groups.as_slice())
        != (opened.person.as_str(), opened.groups.as_slice())
    {
        return Err(person_mismatch());
    }
    // GitHub takes the code only once.
    builder_installed(cluster.as_ref()).await?;
    let api = state.settings.github.api_url.clone();
    let app = GitHub {
        http: client(&state)?,
        api: &api,
    }
    .convert(&request.code)
    .await
    .map_err(|e| github_problem(&e))?;
    let (writes, warnings) = save(cluster.as_ref(), &sealer, &app, &api).await?;
    Ok(Json(GitHubAppPlan {
        writes,
        expires_at: Some(sealer.expires_at()),
        warnings,
    }))
}

/// Plans granting an installation to projects: Builder's grant, and the repositories it can read
/// in each project; writes nothing. Only additions and refreshes need GitHub.
#[utoipa::path(post, path = "/api/v1/cluster/github-app/plan", tag = "cluster",
    operation_id = "planGitHubApp", request_body = GitHubGrantRequest,
    responses((status = 200, body = GitHubAppPlan),
              Problems<403>,
              Problems<422>,
              Problems<503>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<GitHubGrantRequest>,
) -> Result<Json<GitHubAppPlan>, ApiError> {
    let namespaces: BTreeSet<String> = request
        .namespaces
        .iter()
        .map(|n| n.trim().to_owned())
        .collect();
    if request.installation_id <= 0
        || namespaces.len() > 500
        || !namespaces.iter().all(|n| is_dns_label(n))
    {
        return Err(problem(
            Kind::Invalid,
            "Choose an installation and projects by their names.",
        ));
    }
    let namespaces: Vec<String> = namespaces.into_iter().collect();
    let (writes, warnings) = grant(
        &state,
        cluster.as_ref(),
        request.installation_id,
        &namespaces,
    )
    .await?;
    Ok(Json(GitHubAppPlan {
        writes,
        expires_at: None,
        warnings,
    }))
}

async fn snapshot(
    state: &AppState,
    (issuer, key, api): (String, String, String),
    id: i64,
) -> Result<String, ApiError> {
    let now = (state.clock)();
    let jwt = github::jwt(&issuer, &key, now.as_second()).map_err(|e| problem(Kind::Invalid, e))?;
    let github = GitHub {
        http: client(state)?,
        api: &api,
    };
    let found = github
        .installation(&jwt, id)
        .await
        .map_err(|e| github_problem(&e))?;
    let repositories = github
        .repositories(&jwt, id)
        .await
        .map_err(|e| github_problem(&e))?;
    let installation = ProjectInstallation {
        id: found.id,
        account: found.account.login,
        repositories: repositories
            .into_iter()
            .map(|r| ProjectRepository {
                full_name: r.full_name,
                default_branch: r.default_branch,
                private: r.private,
            })
            .collect(),
        refreshed_at: now,
    };
    Ok(to_json(&installation)?.to_string())
}

#[expect(
    clippy::disallowed_types,
    reason = "the object as the cluster port answers it, for its `data` and version"
)]
fn version(object: Option<&DynamicObject>) -> String {
    object
        .and_then(|o| o.metadata.resource_version.clone())
        .unwrap_or_default()
}

/// The write that makes `after` exist at `target`: its creation, or a patch of `before` that
/// replaces `/data` with `data`. `shown` is what the plan shows.
#[expect(
    clippy::disallowed_types,
    reason = "the object as the cluster port answers it, for its `data` and version"
)]
fn put(
    target: WriteTarget,
    before: Option<&DynamicObject>,
    after: Value,
    data: &impl Serialize,
    shown: &Value,
) -> Result<ClusterWrite, ApiError> {
    Ok(match before {
        None => ClusterWrite::create(target, after, shown),
        Some(before) => {
            let operations = vec![
                json!({"op": "test", "path": "/metadata/resourceVersion", "value": version(Some(before))}),
                json!({"op": "add", "path": "/data", "value": to_json(data)?}),
            ];
            let write = Write::patch(before.metadata.uid.as_deref(), operations);
            let before = (target.kind != "Secret")
                .then(|| to_json(before))
                .transpose()?;
            ClusterWrite::new(target, write, before.as_ref(), Some(shown))
        }
    })
}

/// Refuses a cluster without Zeabur Builder's namespace, where the App is kept.
async fn builder_installed(cluster: &dyn Cluster) -> Result<(), ApiError> {
    let namespace = ResourceRef::new("", "v1", "namespaces", "Namespace");
    if find(cluster, &namespace, "", NAMESPACE).await?.is_none() {
        return Err(problem(
            Kind::Invalid,
            format!("Zeabur Builder is not installed: the cluster has no namespace {NAMESPACE}."),
        ));
    }
    Ok(())
}

async fn save(
    cluster: &dyn Cluster,
    sealer: &Sealer,
    app: &Conversion,
    api_url: &str,
) -> Result<(Vec<ClusterWrite>, Vec<GitHubAppWarning>), ApiError> {
    let before = find(cluster, &secrets(), NAMESPACE, SECRET).await?;
    // The private key and the webhook secret were never shown, so they travel sealed.
    let mut unseen = BTreeMap::from([("private-key", app.pem.clone())]);
    if let Some(secret) = app.webhook_secret.as_ref().filter(|s| !s.is_empty()) {
        unseen.insert("webhook-secret", secret.clone());
    }
    let mut values = BTreeMap::from([
        ("app-id", app.id.to_string()),
        ("client-id", app.client_id.clone()),
    ]);
    if api_url.trim_end_matches('/') != crate::settings::GITHUB_API {
        values.insert("api-url", api_url.to_owned());
    }
    let string_data = |value: &dyn Fn(&str) -> String| -> BTreeMap<String, String> {
        values
            .iter()
            .map(|(k, v)| ((*k).to_owned(), value(v)))
            .chain(
                unseen
                    .keys()
                    .map(|k| ((*k).to_owned(), value(zeabur_plan::FILLED_AT_APPLY))),
            )
            .collect()
    };
    let secret = |string_data: BTreeMap<String, String>| Secret {
        metadata: ObjectMeta {
            name: Some(SECRET.to_owned()),
            namespace: Some(NAMESPACE.to_owned()),
            annotations: Some(BTreeMap::from([(
                PAGE_ANNOTATION.to_owned(),
                app.html_url.clone(),
            )])),
            ..ObjectMeta::default()
        },
        type_: Some("Opaque".to_owned()),
        string_data: Some(string_data),
        ..Secret::default()
    };
    let shown = to_json(&secret(string_data(&|_| HIDDEN.to_owned())))?;
    let written = string_data(&str::to_owned);
    let target = WriteTarget::of(&secrets(), NAMESPACE, SECRET);
    let mut write = match before.as_ref() {
        None => ClusterWrite::create(target, to_json(&secret(written))?, &shown),
        Some(before) => {
            let mut kept = before.metadata.annotations.clone().unwrap_or_default();
            kept.insert(PAGE_ANNOTATION.to_owned(), app.html_url.clone());
            // `data` empties first, so keys this App does not have go.
            let operations = vec![
                json!({"op": "test", "path": "/metadata/resourceVersion", "value": version(Some(before))}),
                json!({"op": "add", "path": "/data", "value": {}}),
                json!({"op": "add", "path": "/stringData", "value": written}),
                json!({"op": "add", "path": "/metadata/annotations", "value": kept}),
            ];
            let write = Write::patch(before.metadata.uid.as_deref(), operations);
            ClusterWrite::new(target, write, None, Some(&shown))
        }
    };
    let mut warnings = Vec::new();
    if before.is_some() {
        warnings.push(GitHubAppWarning::ReplacesApp);
    }
    if !unseen.contains_key("webhook-secret") {
        warnings.push(GitHubAppWarning::NoWebhook);
    }
    sealer.seal(
        &mut write,
        unseen.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    )?;
    Ok((vec![write], warnings))
}

async fn grant(
    state: &AppState,
    cluster: &dyn Cluster,
    id: i64,
    namespaces: &[String],
) -> Result<(Vec<ClusterWrite>, Vec<GitHubAppWarning>), ApiError> {
    let app = credentials(cluster, &state.settings.github.api_url).await?;
    // Taking an installation from every project writes no UID, so any version reads the result.
    if !namespaces.is_empty()
        && let Some(update) = builder_update(cluster).await?
    {
        return Err(builder_too_old(&update));
    }
    let uids = uids(cluster).await?;
    let entries = namespaces
        .iter()
        .map(|n| {
            let uid = uids.get(n).ok_or_else(|| project_gone(n))?;
            Ok(format!("{n}/{uid}"))
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let key = id.to_string();
    let grants = find(cluster, &config_maps(), NAMESPACE, GRANTS).await?;
    let mut data = data_of(grants.as_ref());
    let (old, every) = grant_of(data.get(&key).map_or("", String::as_str), &uids, false);
    let old: BTreeSet<&str> = old
        .iter()
        .filter(|g| g.state.holds())
        .map(|g| g.namespace.as_str())
        .collect();
    let mut warnings = Vec::new();
    if every {
        warnings.push(GitHubAppWarning::WasEveryNamespace);
    }
    let chosen: BTreeSet<&str> = namespaces.iter().map(String::as_str).collect();
    let removed: Vec<&str> = old.difference(&chosen).copied().collect();
    if !removed.is_empty() {
        warnings.push(GitHubAppWarning::RemovesNamespaces);
    }
    if namespaces.is_empty() {
        data.remove(&key);
    } else {
        data.insert(key.clone(), entries.join(", "));
    }
    let mut writes = Vec::new();
    let after = to_json(&config_map(GRANTS, NAMESPACE, None, &data))?;
    if data_of(grants.as_ref()) != data || grants.is_none() && !namespaces.is_empty() {
        writes.push(put(
            WriteTarget::of(&config_maps(), NAMESPACE, GRANTS),
            grants.as_ref(),
            after.clone(),
            &data,
            &after,
        )?);
    }
    // Revoking a grant must still work after uninstall. Leave retained snapshots alone.
    let removing_only = namespaces.is_empty() || (!removed.is_empty() && chosen.is_subset(&old));
    let snapshot = if removing_only {
        None
    } else {
        Some(snapshot(state, app, id).await?)
    };
    let refresh = if removing_only { &[][..] } else { namespaces };
    for namespace in refresh.iter().map(String::as_str).chain(removed) {
        let before = find(cluster, &config_maps(), namespace, PROJECT_CONFIG_MAP).await?;
        let mut data = data_of(before.as_ref());
        if let Some(snapshot) = snapshot.as_ref().filter(|_| chosen.contains(namespace)) {
            data.insert(key.clone(), snapshot.clone());
        } else if data.remove(&key).is_none() {
            continue;
        }
        let labels = BTreeMap::from([(LABEL.to_owned(), "true".to_owned())]);
        let after = to_json(&config_map(
            PROJECT_CONFIG_MAP,
            namespace,
            Some(labels),
            &data,
        ))?;
        writes.push(put(
            WriteTarget::of(&config_maps(), namespace, PROJECT_CONFIG_MAP),
            before.as_ref(),
            after.clone(),
            &data,
            &after,
        )?);
    }
    Ok((writes, warnings))
}

fn config_map(
    name: &str,
    namespace: &str,
    labels: Option<BTreeMap<String, String>>,
    data: &BTreeMap<String, String>,
) -> ConfigMap {
    ConfigMap {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(namespace.to_owned()),
            labels,
            ..ObjectMeta::default()
        },
        data: Some(data.clone()),
        ..ConfigMap::default()
    }
}

/// Whether a GitHub App plan makes `write`: Builder's Secret and grants, and a project's
/// installations.
fn out_of_scope(write: &ClusterWrite) -> Option<&'static str> {
    let target = &write.target;
    let ours = match (target.plural.as_str(), target.name.as_str()) {
        ("secrets", SECRET) | ("configmaps", GRANTS) => target.namespace == NAMESPACE,
        ("configmaps", PROJECT_CONFIG_MAP) => !target.namespace.is_empty(),
        _ => false,
    };
    let made = matches!(write.write, Write::Create { .. } | Write::Patch { .. });
    (!(target.group().is_empty() && ours && made))
        .then_some("the GitHub App does not make that write")
}

/// Sends the writes of a GitHub App plan as the person: dry-runs every write, then writes.
#[utoipa::path(post, path = "/api/v1/cluster/github-app/apply", tag = "cluster",
    operation_id = "applyGitHubApp", request_body = GitHubAppApply,
    responses((status = 200, body = GitHubAppApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(apply): Json<GitHubAppApply>,
) -> Result<Json<GitHubAppApplied>, ApiError> {
    writes::in_scope(&apply.writes, out_of_scope)?;
    let written = writes::apply(&state, &cluster, apply.writes).await?;
    crate::used::tell(&state, zeabur_telemetry::Feature::GithubAppConnected);
    Ok(Json(GitHubAppApplied { written }))
}

/// The installations granted to the project, and the repositories each could read when it was
/// granted; read as the person from the project's ConfigMap [`PROJECT_CONFIG_MAP`].
#[utoipa::path(get, path = "/api/v1/projects/{project}/github-app", tag = "projects",
    operation_id = "getProjectGitHubApp",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectGitHubApp),
              Problems<403>))]
pub(crate) async fn project(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectGitHubApp>, ApiError> {
    let object = find(
        cluster.as_ref(),
        &config_maps(),
        &project,
        PROJECT_CONFIG_MAP,
    )
    .await?;
    let mut installations: Vec<ProjectInstallation> = data_of(object.as_ref())
        .values()
        .filter_map(|v| serde_json::from_str(v).ok())
        .collect();
    installations.sort_by(|a, b| a.account.cmp(&b.account).then(a.id.cmp(&b.id)));
    Ok(Json(ProjectGitHubApp { installations }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(webhook: &str) -> GitHubManifestRequest {
        GitHubManifestRequest {
            name: "Zeabur shop-prod".to_owned(),
            redirect_url: "https://zeabur.example.com/settings/github-app".to_owned(),
            webhook_url: webhook.to_owned(),
            organization: String::new(),
        }
    }

    #[test]
    fn the_manifest_asks_for_pushes_only_with_a_webhook() {
        let json_of =
            |r: &GitHubManifestRequest| serde_json::to_value(manifest_of(r)).unwrap_or_default();
        let without = json_of(&request(""));
        assert_eq!(without["default_permissions"]["contents"], "read");
        assert!(without.get("hook_attributes").is_none());
        assert!(without.get("default_events").is_none());
        let with = json_of(&request("https://hooks.example.com/hooks/github-app"));
        assert_eq!(with["default_events"], json!(["push"]));
        assert_eq!(
            with["hook_attributes"]["url"],
            "https://hooks.example.com/hooks/github-app"
        );
    }

    #[test]
    fn github_sends_people_back_to_zeabur_only() {
        let public = Some("https://zeabur.example.com");
        assert_eq!(manifest_problem(&request(""), public), None);
        let redirect_to = |url: &str| GitHubManifestRequest {
            redirect_url: url.to_owned(),
            ..request("")
        };
        for (url, same) in [
            ("https://zeabur.example.com:443/settings/github-app", true),
            ("https://evil.example.com/settings/github-app", false),
            ("http://zeabur.example.com/settings/github-app", false),
            ("https://zeabur.example.com:8443/settings/github-app", false),
            ("https://zeabur.example.com.evil.example/settings", false),
            ("ftp://zeabur.example.com/settings/github-app", false),
        ] {
            assert_eq!(
                manifest_problem(&redirect_to(url), public).is_none(),
                same,
                "{url}"
            );
        }
        assert!(manifest_problem(&request("http://hooks.example.com"), public).is_some());
        // Without a public URL any http or https address is taken.
        assert_eq!(
            manifest_problem(&redirect_to("http://127.0.0.1:8080/settings"), None),
            None
        );
    }

    #[test]
    fn the_secrets_api_url_must_be_https_as_in_builder() {
        let own = "http://127.0.0.1:9";
        assert_eq!(
            api_url_problem("http://ghe.example.com/api/v3", "https://api.github.com"),
            Some("`api-url` must be an https URL")
        );
        assert_eq!(
            api_url_problem("https:///api", "https://api.github.com"),
            Some("`api-url` has no host")
        );
        assert_eq!(
            api_url_problem("https://ghe.example.com/api/v3", "https://api.github.com"),
            None
        );
        assert_eq!(api_url_problem(own, own), None);
    }

    #[test]
    fn a_grant_names_a_namespace_by_its_uid() {
        use GitHubGrantState::{Gone, Granted, Recreated, Unsaved};
        let uids = BTreeMap::from(
            [("shop", "u-shop"), ("blog", "u-blog"), ("docs", "u-docs")]
                .map(|(name, uid)| (name.to_owned(), uid.to_owned())),
        );
        let states = |value: &str, by_name: bool| {
            let (grants, every) = grant_of(value, &uids, by_name);
            let states: Vec<_> = grants.into_iter().map(|g| (g.namespace, g.state)).collect();
            (states, every)
        };
        let named = |all: &[(&str, GitHubGrantState)]| -> Vec<(String, GitHubGrantState)> {
            all.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect()
        };
        let value = "shop/u-shop, blog docs/u-old,old/u-gone gone";
        let all = [
            ("blog", Unsaved),
            ("docs", Recreated),
            ("gone", Gone),
            ("old", Gone),
            ("shop", Granted),
        ];
        assert_eq!(states(value, false), (named(&all), false));
        assert_eq!(
            states("blog", true),
            (named(&[("blog", Granted)]), false),
            "a Builder that does not read UIDs counts the name"
        );
        assert_eq!(
            states("shop shop/u-shop", false),
            (named(&[("shop", Granted)]), false)
        );
        assert_eq!(states("*", false), (Vec::new(), true));
    }

    #[test]
    fn a_builder_before_0_4_0_does_not_read_uids() {
        for (version, is_older) in [
            ("0.3.10", true),
            ("0.4.0-beta.1", false),
            ("0.4.0", false),
            ("1.0.0", false),
            ("not a version", false),
        ] {
            assert_eq!(older(version), is_older, "{version}");
        }
    }
}
