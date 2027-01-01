//! The cluster's AI builder: the `ClusterBuilder` [`AGENT`] and, in each project that can use it, a
//! Secret with the model's key.
//!
//! The name of the Secret follows from the provider and its address (`key_name`), so another
//! address never gets the key. Only the metadata of the Secrets is read; a new key travels sealed
//! in the plan.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the plan carries JSON patches"
)]

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use futures_util::future::join_all;
use json_patch::PatchOperation;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_SERVICE, never_a_project};
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::{Secret, ServiceAccount};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, ObjectTarget, ResourceRef};
use zeabur_model::adapters::images::repository;
use zeabur_model::adapters::provenance::detect_tool;
use zeabur_model::{ObjectReference, Tool};
use zeabur_modules::Reading;
use zeabur_modules::zeabur_builder::phases::BuildRun;
use zeabur_modules::zeabur_builder::{
    self, AGENT, AgentBuilder, AgentCredential, BUILD_RUNS, BUILDS, Build, CLUSTER_BUILDERS,
    ClusterBuilder, ModelAuth, ModelSpec, PlanReport, SecretKeyRef,
};
use zeabur_plan::json::{add, remove, test};
use zeabur_plan::{FILLED_AT_APPLY, Write};

use super::{backup_projects, github_app, modules};
use crate::error::{ApiError, Problems, list_read, missing, read_problem, review_refusal, unread};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::writes::{self, ClusterWrite, Sealer};

const PREFIX: &str = "zeabur-ai-builder-";
const KEY: &str = "api-key";
const HASH_LENGTH: usize = 32;
/// Marks project keys created by Zeabur.
pub const LABEL: &str = "zeabur.com/ai-builder";
const CONCURRENCY: usize = 8;

/// What the caller can see and change.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiBuilderSettings {
    /// Whether the Builder API is served.
    pub installed: Option<bool>,
    /// Why the settings could not be read.
    pub error: Option<Status>,
    /// Whether agent exists, absent when unreadable.
    pub exists: Option<bool>,
    /// The model and the credential it needs.
    pub agent: Option<AgentBuilder>,
    /// The optional model API address.
    pub base_url: Option<String>,
    /// The authentication method.
    pub sign_in: Option<String>,
    /// The tool that owns these settings.
    pub managed_by: Option<Tool>,
    /// May create or patch the builder.
    pub can_change: bool,
    /// May remove the builder.
    pub can_remove: bool,
    /// When the provider last said it does not have the current model, absent once another build
    /// asked it.
    pub model_unknown_at: Option<Timestamp>,
    /// The projects that still hold a key after the builder was removed.
    pub keys_left: Vec<String>,
    /// The projects in this request.
    pub projects: Vec<AiProject>,
}

/// One project.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiProject {
    /// The project namespace.
    pub origin: ObjectReference,
    /// The project name.
    pub project: String,
    /// Availability in this project.
    pub state: AiState,
    /// When a build here last had the current key refused, absent once one was accepted.
    pub refused_at: Option<Timestamp>,
}

/// Availability before a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AiState {
    /// The project has the required key or external sign-in.
    On,
    /// The required key or external sign-in is missing.
    Off,
    /// Could not confirm.
    Unknown,
    /// No AI builder.
    NotSetUp,
}

/// The AI builder in one project.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectAiBuilder {
    /// Availability in this project.
    pub state: AiState,
    /// What this project lacks when the builder is off.
    pub missing: Option<MissingCredential>,
    /// May configure the builder and write this credential.
    pub can_enable: bool,
}

struct Current {
    settings: AiBuilderSettings,
    builder: Option<ClusterBuilder>,
    other_keys: BTreeSet<String>,
}

impl AiBuilderSettings {
    fn external(&self) -> Option<&AgentCredential> {
        self.agent
            .as_ref()?
            .credential
            .as_ref()
            .filter(|c| !matches!(c, AgentCredential::Secret { name, .. } if generated(name)))
    }
}

/// What the builder needs in a project.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MissingCredential {
    /// The model API key.
    Secret,
    /// The account used to sign in.
    ServiceAccount,
}

struct ProjectCredential {
    keys: BTreeMap<String, ObjectMeta>,
    external: Option<ObjectMeta>,
    state: AiState,
}

const fn availability(settings: &AiBuilderSettings, present: Result<bool, ()>) -> AiState {
    match present {
        Err(()) => AiState::Unknown,
        Ok(_) if settings.error.is_some() => AiState::Unknown,
        Ok(_) if settings.agent.is_none() => AiState::NotSetUp,
        Ok(true) => AiState::On,
        Ok(false) => AiState::Off,
    }
}

fn display_url(address: &str) -> Option<String> {
    let mut url = url::Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return None;
    }
    if url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
    {
        return Some(address.to_owned());
    }
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    url.set_query(None);
    url.set_fragment(None);
    Some(url.into())
}

async fn allowed(cluster: &dyn Cluster, action: Denied) -> bool {
    cluster.review_access(&action).await.unwrap_or(false)
}

fn builder_right(verb: &str) -> Denied {
    Denied::new(
        verb,
        CLUSTER_BUILDERS.group,
        CLUSTER_BUILDERS.resource,
        None,
        (verb != "create").then_some(AGENT),
    )
}

async fn require_access(cluster: &dyn Cluster) -> Result<(), ApiError> {
    let rights = [
        list_read("", "namespaces", None),
        list_read("", "secrets", None),
        Denied::new("create", "", "secrets", None, None),
        Denied::new("patch", "", "secrets", None, None),
        Denied::new("delete", "", "secrets", None, None),
        CLUSTER_BUILDERS.resource().listed_in(None),
        builder_right("create"),
        builder_right("patch"),
        builder_right("delete"),
    ];
    let answers = join_all(rights.iter().map(|right| cluster.review_access(right))).await;
    for (right, answer) in rights.into_iter().zip(answers) {
        if !matches!(answer, Ok(true)) {
            return Err(review_refusal("AI builder settings", right));
        }
    }
    Ok(())
}

async fn read(cluster: &dyn Cluster) -> Result<Current, ApiError> {
    let unread = |e| read_problem(e, "AI builder", CLUSTER_BUILDERS.resource().listed_in(None));
    let (installed, error, builders) = match modules::read(cluster, &CLUSTER_BUILDERS)
        .await
        .map_err(unread)?
    {
        Reading::Objects(items) => (
            Some(true),
            None,
            zeabur_modules::try_parsed_all::<ClusterBuilder>(&items).map_err(unread)?,
        ),
        Reading::NotInstalled(_) => (Some(false), None, Vec::new()),
        Reading::Refused(status) => (
            cluster
                .serves(&CLUSTER_BUILDERS.resource().api_version())
                .await
                .ok()
                .flatten(),
            Some(status),
            Vec::new(),
        ),
    };
    let agent = zeabur_builder::agent_builder(&builders);
    let other_keys = builders
        .iter()
        .filter(|b| b.metadata.name.as_deref() != Some(AGENT))
        .filter_map(zeabur_builder::agent_model)
        .filter_map(managed_name)
        .map(str::to_owned)
        .collect();
    let builder = builders
        .into_iter()
        .find(|b| b.metadata.name.as_deref() == Some(AGENT));
    let managed_by = builder.as_ref().and_then(|b| detect_tool(&b.metadata));
    let model = builder.as_ref().and_then(zeabur_builder::agent_model);
    let base_url = model.and_then(|m| display_url(m.base_url.as_deref()?));
    let sign_in = model.and_then(|m| json!(m.auth).get("type")?.as_str().map(str::to_owned));
    let editable = installed == Some(true)
        && error.is_none()
        && managed_by.is_none()
        && (builder.is_none() || agent.is_some());
    let can_change = editable
        && builder
            .as_ref()
            .is_none_or(|b| b.metadata.deletion_timestamp.is_none());
    let settings = AiBuilderSettings {
        installed,
        exists: error.is_none().then_some(builder.is_some()),
        error,
        agent,
        base_url,
        sign_in,
        managed_by,
        can_change,
        can_remove: editable,
        model_unknown_at: None,
        keys_left: Vec::new(),
        projects: Vec::new(),
    };
    Ok(Current {
        settings,
        builder,
        other_keys,
    })
}

async fn namespaces(cluster: &dyn Cluster) -> Result<Vec<String>, ApiError> {
    Ok(backup_projects::namespaces(cluster)
        .await?
        .into_iter()
        .filter(backup_projects::live_project)
        .filter_map(|n| n.metadata.name)
        .filter(|name| !never_a_project(name))
        .collect())
}

fn required(credential: &AgentCredential) -> (ResourceRef, &str) {
    match credential {
        AgentCredential::ServiceAccount { name } => (ResourceRef::of::<ServiceAccount>(), name),
        AgentCredential::Secret { name, .. } => (ResourceRef::of::<Secret>(), name),
    }
}

async fn metadata(
    cluster: &dyn Cluster,
    namespace: Option<&str>,
    external: Option<&AgentCredential>,
) -> Result<Vec<ObjectMeta>, ClusterError> {
    let mut items = if let Some(auth) = external {
        let (resource, name) = required(auth);
        cluster.named_metadata(&resource, namespace, name).await?
    } else {
        cluster
            .list_labelled(&ResourceRef::of::<Secret>(), namespace, LABEL, "true")
            .await?
    };
    if !matches!(external, Some(AgentCredential::ServiceAccount { .. })) {
        items.retain(|m| m.deletion_timestamp.is_none());
    }
    Ok(items)
}

/// The projects, each [`AiState::Unknown`] until [`find_keys`] has read what it has.
async fn projects(cluster: &dyn Cluster) -> Result<BTreeMap<String, ProjectCredential>, ApiError> {
    let unknown = |name| {
        let credential = ProjectCredential {
            keys: BTreeMap::new(),
            external: None,
            state: AiState::Unknown,
        };
        (name, credential)
    };
    Ok(namespaces(cluster)
        .await?
        .into_iter()
        .map(unknown)
        .collect())
}

/// Reads what each of `projects` has. With `every_key`, also the keys that the builder doesn't use.
async fn find_keys(
    cluster: &dyn Cluster,
    settings: &AiBuilderSettings,
    every_key: bool,
    projects: &mut BTreeMap<String, ProjectCredential>,
) -> Result<(), ClusterError> {
    let credential = settings
        .agent
        .as_ref()
        .and_then(|agent| agent.credential.as_ref());
    if every_key {
        for mut secret in metadata(cluster, None, None).await? {
            if let Some(row) = secret.namespace.as_ref().and_then(|n| projects.get_mut(n))
                && let Some(name) = secret.name.take()
                && generated(&name)
            {
                row.keys.insert(name, secret);
            }
        }
    }
    let by_name = if every_key {
        settings.external()
    } else {
        credential
    };
    if let Some(auth) = by_name {
        for item in metadata(cluster, None, Some(auth)).await? {
            if let Some(row) = item.namespace.as_ref().and_then(|n| projects.get_mut(n)) {
                row.external = Some(item);
            }
        }
    }
    for row in projects.values_mut() {
        let present = row.external.is_some()
            || matches!(credential, Some(AgentCredential::Secret { name, .. }) if row.keys.contains_key(name));
        row.state = availability(settings, Ok(present));
    }
    Ok(())
}

/// A build that asked the model.
struct Asked {
    plan: PlanReport,
    created_at: Timestamp,
    answered_at: Timestamp,
}

/// The last build in each project that the AI builder finished and that asked the model. Another
/// builder may ask with a key of its own. A list that cannot be read says nothing.
async fn last_asked(cluster: &dyn Cluster) -> BTreeMap<String, Asked> {
    let Ok(Reading::Objects(objects)) = modules::read(cluster, &BUILD_RUNS).await else {
        return BTreeMap::new();
    };
    let mut runs = BTreeMap::<String, Vec<BuildRun>>::new();
    for run in zeabur_modules::try_parsed_all::<BuildRun>(&objects).unwrap_or_default() {
        let builder = run.status.as_ref().and_then(|s| s.builder.as_deref());
        if let Some(project) = run.metadata.namespace.clone()
            && builder == Some(AGENT)
        {
            runs.entry(project).or_default().push(run);
        }
    }
    runs.into_iter()
        .filter_map(|(project, runs)| {
            let last = zeabur_builder::runs(&runs)
                .into_iter()
                .find(|run| run.plan.as_ref().is_some_and(|plan| plan.model_called))?;
            let created_at = last.created_at?;
            let asked = Asked {
                plan: last.plan?,
                created_at,
                answered_at: last.finished_at.unwrap_or(created_at),
            };
            Some((project, asked))
        })
        .collect()
}

/// When the provider last said it does not have the model. The builder has one model for every
/// project, so the newest answer counts.
fn unknown_since(asked: &BTreeMap<String, Asked>) -> Option<Timestamp> {
    let newest = asked.values().max_by_key(|asked| asked.answered_at)?;
    newest.plan.model_unknown.then_some(newest.answered_at)
}

/// When somebody last changed the object of `meta`.
fn last_changed(meta: &ObjectMeta) -> Option<Timestamp> {
    meta.managed_fields
        .iter()
        .flatten()
        .filter(|entry| entry.subresource.is_none())
        .filter_map(|entry| Some(entry.time.as_ref()?.0))
        .max()
}

#[utoipa::path(get, path = "/api/v1/cluster/ai-builder", tag = "cluster",
    operation_id = "getAiBuilder", responses((status = 200, body = AiBuilderSettings), Problems<403>))]
pub(crate) async fn get(Person(cluster): Person) -> Result<Json<AiBuilderSettings>, ApiError> {
    let cluster = cluster.as_ref();
    require_access(cluster).await?;
    let Current {
        mut settings,
        builder,
        other_keys,
    } = read(cluster).await?;
    if settings.installed == Some(true) && settings.error.is_none() {
        // A build made before the last change can have asked with the settings it replaced.
        let changed = builder.as_ref().and_then(|b| last_changed(&b.metadata));
        let mut asked = last_asked(cluster).await;
        asked.retain(|_, asked| changed.is_none_or(|changed| changed <= asked.created_at));
        settings.model_unknown_at = (settings.agent.as_ref()).and_then(|_| unknown_since(&asked));
        let removed = settings.exists == Some(false);
        let mut projects = projects(cluster).await?;
        // Projects whose keys couldn't be read stay unknown.
        let _unread = find_keys(cluster, &settings, removed, &mut projects).await;
        for (project, credential) in projects {
            if credential.keys.keys().any(|key| !other_keys.contains(key)) {
                settings.keys_left.push(project.clone());
            }
            // A build made before the key can have asked with the one it replaced.
            let refused_at = credential.external.and_then(|key| {
                let since = last_changed(&key).or_else(|| key.creation_timestamp.map(|at| at.0));
                let asked = asked.get(&project).filter(|asked| asked.plan.key_refused)?;
                since
                    .is_none_or(|since| since <= asked.created_at)
                    .then_some(asked.answered_at)
            });
            settings.projects.push(AiProject {
                origin: ObjectReference::complete("v1", "Namespace", None, &project),
                refused_at,
                project,
                state: credential.state,
            });
        }
    }
    Ok(Json(settings))
}

#[utoipa::path(get, path = "/api/v1/projects/{project}/ai-builder", tag = "projects",
    operation_id = "getProjectAiBuilder", params(("project" = crate::rules::ProjectName, Path, description = "The project name")),
    responses((status = 200, body = ProjectAiBuilder), Problems<403>, Problems<404>))]
pub(crate) async fn project(
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<Json<ProjectAiBuilder>, ApiError> {
    let cluster = cluster.as_ref();
    if !namespaces(cluster).await?.contains(&name) {
        return Err(missing(&name, "AI builder"));
    }
    let view = list_read("", "pods", Some(&name));
    match cluster.review_access(&view).await {
        Ok(false) => return Err(review_refusal(&format!("project {name}"), view)),
        Err(_error) => {
            return Ok(Json(ProjectAiBuilder {
                state: AiState::Unknown,
                missing: None,
                can_enable: false,
            }));
        }
        Ok(true) => {}
    }
    let settings = read(cluster).await?.settings;
    let external = settings.external();
    let present = match settings.agent.as_ref().and_then(|a| a.credential.as_ref()) {
        Some(auth) => metadata(cluster, Some(&name), Some(auth))
            .await
            .map(|objects| !objects.is_empty())
            .map_err(|_error| ()),
        None => Ok(false),
    };
    let state = availability(&settings, present);
    let missing = (state == AiState::Off).then_some(match external {
        Some(AgentCredential::ServiceAccount { .. }) => MissingCredential::ServiceAccount,
        None | Some(AgentCredential::Secret { .. }) => MissingCredential::Secret,
    });
    let verb = if settings.exists == Some(true) {
        "patch"
    } else {
        "create"
    };
    let can_enable = settings.can_change
        && allowed(cluster, builder_right(verb)).await
        && external.is_none()
        && state != AiState::Unknown
        && allowed(
            cluster,
            Denied::new("create", "", "secrets", Some(&name), None),
        )
        .await;
    Ok(Json(ProjectAiBuilder {
        state,
        missing,
        can_enable,
    }))
}

/// The full selection, or removal of the cluster settings.
#[derive(Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum AiBuilderRequest {
    /// Save the settings.
    Set {
        /// Provider name.
        provider: String,
        /// Model name.
        model: String,
        /// Custom API address.
        #[serde(default, rename = "baseUrl")]
        #[schema(max_length = 2048)]
        base_url: Option<String>,
        /// Travels only sealed in the plan. Never returned by the server.
        #[serde(default)]
        #[schema(write_only)]
        key: Option<String>,
        /// All wanted projects, even when empty.
        projects: BTreeSet<String>,
        /// Replace federation or a custom credential reference.
        #[serde(default, rename = "useApiKey")]
        use_api_key: bool,
    },
    /// Remove the builder and its project credentials.
    Remove,
}

impl std::fmt::Debug for AiBuilderRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Set { .. } => f.write_str("Set { .. }"),
            Self::Remove => f.write_str("Remove"),
        }
    }
}

/// The changes for review, without credentials.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiBuilderPlan {
    /// The writes, in order; empty when nothing changes. Send them to `apply` unchanged.
    pub writes: Vec<ClusterWrite>,
    /// When the key in the writes stops opening; absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
    /// The projects whose keys change.
    pub projects: Vec<AiProjectChange>,
    /// Services affected by removal, by project.
    pub services: BTreeMap<String, BTreeSet<String>>,
    /// Projects whose affected services could not be checked.
    pub unread_projects: Vec<String>,
}

/// One project's part of a review.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiProjectChange {
    /// The project name.
    pub project: String,
    /// The intended change.
    pub change: AiChange,
}

/// What to do in a project.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AiChange {
    /// Create the credential.
    Enable,
    /// Write the new key.
    Replace,
    /// Delete the credential.
    Disable,
    /// Remove unused keys.
    CleanUp,
}

fn refused(detail: impl Into<String>) -> ApiError {
    Problem::new(Kind::Refused, detail).into()
}

/// The Secret in each project with the key for `provider` at `address`.
fn key_name(provider: &str, address: Option<&str>) -> String {
    // Neither holds a control character.
    let sent_to = format!("{provider}\n{}", address.unwrap_or_default());
    let mut name = PREFIX.to_owned() + &hex::encode(Sha256::digest(sent_to));
    name.truncate(PREFIX.len() + HASH_LENGTH);
    name
}

fn checked_model(provider: &str, model: &str, address: Option<&str>) -> Result<(), ApiError> {
    if provider.trim().is_empty()
        || provider.chars().count() > 64
        || model.trim().is_empty()
        || model.chars().count() > 256
        || provider.chars().chain(model.chars()).any(char::is_control)
    {
        return Err(refused("Enter the provider and model names."));
    }
    if let Some(address) = address
        && (address.chars().count() > 2048
            || address.chars().any(char::is_control)
            || !address.parse::<axum::http::Uri>().is_ok_and(|uri| {
                matches!(uri.scheme_str(), Some("http" | "https"))
                    && uri.authority().is_some_and(|a| !a.as_str().contains('@'))
            })
            || !url::Url::parse(address).is_ok_and(|url| {
                url.has_host() && url.query().is_none() && url.fragment().is_none()
            }))
    {
        return Err(refused(
            "Enter an HTTP or HTTPS address of up to 2,048 characters. Leave out user names, passwords, spaces, and everything from ? or # on.",
        ));
    }
    Ok(())
}

fn patch(meta: &ObjectMeta, mut operations: Vec<PatchOperation>) -> Write {
    operations.insert(
        0,
        test("/metadata/resourceVersion", json!(meta.resource_version)),
    );
    Write::patch(meta.uid.as_deref(), operations)
}

fn external_access(auth: &AgentCredential) -> ApiError {
    refused(match auth {
        AgentCredential::ServiceAccount { name } => format!(
            "The service account {name} controls which projects can sign in. Change access there, or switch to an API key."
        ),
        AgentCredential::Secret { name, .. } => format!(
            "The secret {name} is managed outside Zeabur OSS. Change access there, or switch to an API key."
        ),
    })
}

fn desired_model(
    current: &Current,
    credentials: &BTreeMap<String, ProjectCredential>,
    request: &AiBuilderRequest,
) -> Result<Option<ModelSpec>, ApiError> {
    let AiBuilderRequest::Set {
        provider,
        model,
        base_url,
        key,
        projects,
        use_api_key,
    } = request
    else {
        return Ok(None);
    };
    let existing = current.builder.as_ref();
    let address = base_url.as_deref().map(str::trim).filter(|s| !s.is_empty());
    checked_model(provider, model, address)?;
    if key
        .as_ref()
        .is_some_and(|k| k.trim().is_empty() || k.len() > 65536)
    {
        return Err(refused("Enter a valid API key."));
    }
    let before = existing.and_then(zeabur_builder::agent_model);
    let changed =
        before.is_some_and(|m| m.provider != *provider || m.base_url.as_deref() != address);
    let external = current.settings.external();
    let keep = external.is_some() && !use_api_key;
    if keep && (key.is_some() || changed) {
        return Err(refused(
            "Zeabur OSS doesn't manage how the AI builder signs in. Change these settings in YAML, or switch to an API key.",
        ));
    }
    if let Some(auth) = external
        && keep
        && credentials
            .iter()
            .any(|(name, c)| projects.contains(name) != (c.state == AiState::On))
    {
        return Err(external_access(auth));
    }
    let adding = projects.iter().any(|name| {
        credentials
            .get(name)
            .is_some_and(|c| matches!(c.state, AiState::Off | AiState::NotSetUp))
    });
    let switching = external.is_some() && *use_api_key && !projects.is_empty();
    if key.is_none() && (changed || adding || switching) && !keep {
        return Err(refused(
            "Enter the API key again for all selected projects. A key can't be copied from another project.",
        ));
    }

    let auth = match before {
        Some(old) if keep || (key.is_none() && !changed && external.is_none()) => old.auth.clone(),
        Some(_) | None => ModelAuth::ApiKey {
            api_key: SecretKeyRef {
                name: key_name(provider, address),
                key: KEY.to_owned(),
            },
        },
    };
    Ok(Some(ModelSpec {
        provider: provider.clone(),
        model: model.clone(),
        base_url: address.map(str::to_owned),
        auth,
    }))
}

fn builder_write(
    existing: Option<&ClusterBuilder>,
    desired: Option<&ModelSpec>,
) -> Option<ClusterWrite> {
    let target = CLUSTER_BUILDERS.resource().target("", AGENT);
    let (builder, desired) = match (existing, desired) {
        (Some(builder), Some(desired)) => (builder, desired),
        (Some(builder), None) => return Some(delete(target, &builder.metadata)),
        (None, Some(desired)) => {
            let builder = zeabur_builder::agent(desired.clone());
            return Some(ClusterWrite::create(target, json!(builder)));
        }
        (None, None) => return None,
    };
    let (old, new) = (json!(zeabur_builder::agent_model(builder)?), json!(desired));
    let operations: Vec<_> = ["provider", "model", "baseUrl", "auth"]
        .into_iter()
        .filter(|field| old.get(field) != new.get(field))
        .map(|field| {
            let path = format!("/spec/agent/model/{field}");
            new.get(field)
                .map_or_else(|| remove(&path), |value| add(&path, json!(value)))
        })
        .collect();
    (!operations.is_empty())
        .then(|| ClusterWrite::new(target, patch(&builder.metadata, operations)))
}

/// A deletion at the version read: what the builder holds says which Secrets go.
fn delete(target: ObjectTarget, meta: &ObjectMeta) -> ClusterWrite {
    let write = Write::Delete {
        uid: meta.uid.clone(),
        resource_version: meta.resource_version.clone(),
    };
    ClusterWrite::new(target, write)
}

/// Puts `key` in the Secret `name` of `project`; `existing` is that Secret.
fn put_key(
    sealer: &Sealer,
    project: &str,
    name: &str,
    existing: Option<&ObjectMeta>,
    key: &str,
) -> Result<ClusterWrite, ApiError> {
    let target = ResourceRef::of::<Secret>().target(project, name);
    let data = BTreeMap::from([(KEY.to_owned(), FILLED_AT_APPLY.to_owned())]);
    let mut write = match existing {
        Some(meta) => ClusterWrite::new(target, patch(meta, vec![add("/stringData", json!(data))])),
        None => ClusterWrite::create(
            target,
            json!(Secret {
                metadata: ObjectMeta {
                    name: Some(name.to_owned()),
                    namespace: Some(project.to_owned()),
                    labels: Some(BTreeMap::from([(LABEL.to_owned(), "true".to_owned())])),
                    ..ObjectMeta::default()
                },
                string_data: Some(data),
                ..Secret::default()
            }),
        ),
    };
    sealer.seal(
        &mut write,
        BTreeMap::from([(KEY.to_owned(), key.to_owned())]),
    )?;
    Ok(write)
}

async fn affected(
    cluster: &dyn Cluster,
    project: &str,
    state: &AppState,
) -> Result<(BTreeSet<String>, bool), ()> {
    let builds = cluster
        .list_objects(&BUILDS.resource(), Some(project))
        .await
        .map_err(|_error| ())?
        .ok_or(())?;
    let builds: Vec<Build> = zeabur_modules::try_parsed_all(&builds).map_err(|_error| ())?;
    let mut services = BTreeSet::new();
    let mut images = BTreeSet::new();
    for build in builds.iter().filter(|b| b.spec.builder_ref == AGENT) {
        if let Some(name) = build
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(LABEL_SERVICE))
        {
            services.insert(name.clone());
        }
        let output = build.spec.output.as_ref().and_then(|o| o.image.as_deref());
        let built = build
            .status
            .as_ref()
            .and_then(|s| s.last_successful_run.as_ref()?.image.as_deref());
        images.extend([output, built].into_iter().flatten().map(repository));
    }
    let mut complete = true;
    if !images.is_empty() {
        let Ok(objects) = cluster.namespace_workloads(project).await else {
            return Ok((services, false));
        };
        let (snapshot, errors) = crate::projects::snapshot(objects, (state.clock)());
        complete = !crate::projects::workloads_unread(&errors);
        for workload in zeabur_graph::workloads(&snapshot) {
            if workload.pod_spec().is_some_and(|pod| {
                pod.containers
                    .iter()
                    .filter_map(|c| c.image.as_deref())
                    .any(|i| images.contains(repository(i)))
            }) {
                services.insert(workload.name().to_owned());
            }
        }
    }
    Ok((services, complete))
}

fn check_access(current: &Current, removing: bool) -> Result<(), ApiError> {
    let settings = &current.settings;
    if let Some(status) = &settings.error {
        return Err(unread(status.clone()));
    }
    if settings.installed == Some(false) {
        return Err(Problem::new(Kind::NotFound, "Install Zeabur Builder first.").into());
    }
    if let Some(manager) = settings.managed_by {
        let mut problem = Problem::new(
            Kind::Managed,
            format!(
                "{} manages the AI builder. Change it there.",
                manager.name()
            ),
        );
        problem.managed_by = Some(manager);
        return Err(problem.into());
    }
    if !settings.can_remove {
        return Err(refused(
            "The AI builder has settings that can't be changed here. Change them in YAML.",
        ));
    }
    if !removing && !settings.can_change {
        return Err(Problem::new(
            Kind::Conflict,
            "The AI builder is being removed. Try again later.",
        )
        .into());
    }
    Ok(())
}

async fn impact(
    plan: &mut AiBuilderPlan,
    state: &AppState,
    cluster: &dyn Cluster,
    credentials: &BTreeMap<String, ProjectCredential>,
) {
    let names: Vec<_> = credentials.keys().collect();
    for chunk in names.chunks(CONCURRENCY) {
        let users = chunk
            .iter()
            .map(|&project| async move { (project, affected(cluster, project, state).await) });
        for (project, services) in join_all(users).await {
            let (names, complete) = services.unwrap_or_default();
            if !names.is_empty() {
                plan.services.insert(project.clone(), names);
            }
            if !complete {
                plan.unread_projects.push(project.clone());
            }
        }
    }
}

fn generated(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|suffix| {
        suffix.len() == HASH_LENGTH
            && suffix
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn managed_name(model: &ModelSpec) -> Option<&str> {
    if let ModelAuth::ApiKey { api_key } = &model.auth
        && generated(&api_key.name)
    {
        return Some(&api_key.name);
    }
    None
}

/// What a review of `request` writes and says, before the dry run.
async fn planned(
    state: &AppState,
    cluster: &dyn Cluster,
    current: &Current,
    request: &AiBuilderRequest,
) -> Result<AiBuilderPlan, ApiError> {
    let mut credentials = projects(cluster).await?;
    find_keys(cluster, &current.settings, true, &mut credentials)
        .await
        .map_err(|e| {
            let read = list_read("", "secrets", None);
            read_problem(e, "the keys of the AI builder", read)
        })?;
    let desired = desired_model(current, &credentials, request)?;
    let keep = desired.as_ref().and_then(managed_name);
    let (selected, key) = match request {
        AiBuilderRequest::Set { projects, key, .. } => (projects.clone(), key.as_deref()),
        AiBuilderRequest::Remove => (BTreeSet::new(), None),
    };
    if let Some(gone) = selected.iter().find(|n| !credentials.contains_key(*n)) {
        return Err(github_app::project_gone(gone));
    }
    let sealer = match key {
        Some(key) => Some((writes::sealer(state, cluster).await?, key)),
        None => None,
    };
    let mut plan = AiBuilderPlan {
        writes: Vec::new(),
        expires_at: sealer.as_ref().map(|(sealer, _)| sealer.expires_at()),
        projects: Vec::new(),
        services: BTreeMap::new(),
        unread_projects: Vec::new(),
    };
    if matches!(request, AiBuilderRequest::Remove) {
        impact(&mut plan, state, cluster, &credentials).await;
    }
    let mut unused = Vec::new();
    for (project, credential) in &credentials {
        let on = credential.state == AiState::On;
        let keep = keep.filter(|_| selected.contains(project));
        let deletes = unused.len();
        unused.extend(
            (credential.keys.iter())
                .filter(|(name, _)| {
                    keep != Some(name.as_str()) && !current.other_keys.contains(*name)
                })
                .map(|(name, meta)| {
                    let secret = ResourceRef::of::<Secret>();
                    delete(secret.target(project, name), meta)
                }),
        );
        let change = if let (Some(name), Some((sealer, key))) = (keep, &sealer) {
            let existing = credential.keys.get(name);
            (plan.writes).push(put_key(sealer, project, name, existing, key)?);
            if on {
                AiChange::Replace
            } else {
                AiChange::Enable
            }
        } else if unused.len() == deletes {
            continue;
        } else if on && !selected.contains(project) {
            AiChange::Disable
        } else {
            AiChange::CleanUp
        };
        plan.projects.push(AiProjectChange {
            project: project.clone(),
            change,
        });
    }
    (plan.writes).extend(builder_write(current.builder.as_ref(), desired.as_ref()));
    plan.writes.append(&mut unused);
    Ok(plan)
}

/// Hides the sign-in that the address of a builder made in YAML can hold.
fn hide_sign_in(builder: Option<&ClusterBuilder>, writes: &mut [ClusterWrite]) {
    let Some(address) = builder
        .and_then(zeabur_builder::agent_model)
        .and_then(|model| model.base_url.as_deref())
        .filter(|address| !address.is_empty())
    else {
        return;
    };
    let shown = display_url(address).unwrap_or_default();
    for yaml in writes
        .iter_mut()
        .flat_map(|write| [&mut write.before_yaml, &mut write.after_yaml])
        .flatten()
    {
        *yaml = yaml.replace(address, &shown);
    }
}

/// Works out what saving or removing the settings writes; writes nothing.
#[utoipa::path(post, path = "/api/v1/cluster/ai-builder/plan", tag = "cluster",
    operation_id = "planAiBuilder", request_body = AiBuilderRequest,
    responses((status = 200, body = AiBuilderPlan), Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<422>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    body: Result<Json<AiBuilderRequest>, ApiError>,
) -> Result<Json<AiBuilderPlan>, ApiError> {
    // The extractor's own error can repeat a value of the request, such as the key.
    let Json(request) = body.map_err(|_error| {
        let detail = "Couldn't read the AI builder settings. Check the format.";
        ApiError::from(Problem::new(Kind::BadRequest, detail))
    })?;
    let cluster = cluster.as_ref();
    require_access(cluster).await?;
    let current = read(cluster).await?;
    check_access(&current, matches!(request, AiBuilderRequest::Remove))?;
    let mut plan = planned(&state, cluster, &current, &request).await?;
    writes::review(cluster, &mut plan.writes).await?;
    hide_sign_in(current.builder.as_ref(), &mut plan.writes);
    Ok(Json(plan))
}

/// The writes of a plan to send.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AiBuilderApply {
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// What an apply wrote.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AiBuilderApplied {
    /// The objects written, `Kind/name`.
    pub written: Vec<String>,
}

/// Why `write` is not one a plan of the AI builder makes, if it is not.
fn out_of_scope(write: &ClusterWrite) -> Option<&'static str> {
    let target = &write.target;
    let ours = if target.resource.is("", "secrets") {
        generated(&target.name)
            && !target.namespace.is_empty()
            && !never_a_project(&target.namespace)
    } else {
        target
            .resource
            .is(CLUSTER_BUILDERS.group, CLUSTER_BUILDERS.resource)
            && target.name == AGENT
    };
    let made = matches!(
        write.write,
        Write::Create { .. } | Write::Patch { .. } | Write::Delete { .. }
    );
    (!(ours && made)).then_some("the AI builder does not make that write")
}

/// Sends the writes of a plan as the person.
#[utoipa::path(post, path = "/api/v1/cluster/ai-builder/apply", tag = "cluster",
    operation_id = "applyAiBuilder", request_body = AiBuilderApply,
    responses((status = 200, body = AiBuilderApplied), Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<422>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(apply): Json<AiBuilderApply>,
) -> Result<Json<AiBuilderApplied>, ApiError> {
    writes::in_scope(&apply.writes, out_of_scope)?;
    let written = writes::apply(&state, &cluster, apply.writes).await?;
    Ok(Json(AiBuilderApplied { written }))
}
