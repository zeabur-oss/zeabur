//! The cluster's AI builder. Only Secret metadata is read, even during a rotation.
//! Apply recomputes the review as the caller. Only the outgoing write gets the key.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the plan carries JSON patches"
)]

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use axum::http::HeaderMap;
use futures_util::future::join_all;
use json_patch::PatchOperation;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_SERVICE, never_a_project};
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::{Secret, ServiceAccount};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ResourceRef, WriteBody, Written};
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

use super::{backup_projects, modules};
use crate::error::{ApiError, Problems, list_read, read_problem, review_refusal};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::page::Lang;
use crate::writes::{ClusterWrite, WriteTarget, yaml};

const PREFIX: &str = "zeabur-ai-builder-";
const REVISION: &str = "zeabur.com/ai-builder-revision";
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

impl Current {
    fn active_key(&self) -> Option<&str> {
        self.builder
            .as_ref()
            .and_then(zeabur_builder::agent_model)
            .and_then(managed_name)
    }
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
    uid: Option<String>,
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

async fn require_access(cluster: &dyn Cluster, lang: Lang) -> Result<(), ApiError> {
    let rights = [
        list_read("", "namespaces", None),
        list_read("", "secrets", None),
        Denied::new("create", "", "secrets", None, None),
        Denied::new("delete", "", "secrets", None, None),
        CLUSTER_BUILDERS.resource().listed_in(None),
        builder_right("create"),
        builder_right("patch"),
        builder_right("delete"),
    ];
    let answers = join_all(rights.iter().map(|right| cluster.review_access(right))).await;
    for (right, answer) in rights.into_iter().zip(answers) {
        if !matches!(answer, Ok(true)) {
            let mut refusal = review_refusal("AI builder settings", right);
            localized(
                lang,
                [
                    "You need permission to change AI builder settings for every project.",
                    "必須有權限修改所有專案的 AI 建置設定。",
                    "必须有权修改所有项目的 AI 构建设置。",
                ],
            )
            .clone_into(&mut refusal.0.detail);
            return Err(refusal);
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

async fn confirmed(cluster: &dyn Cluster) -> Option<Current> {
    read(cluster)
        .await
        .ok()
        .filter(|c| c.settings.installed == Some(true) && c.settings.error.is_none())
}

async fn namespaces(cluster: &dyn Cluster) -> Result<Vec<(String, Option<String>)>, ApiError> {
    Ok(backup_projects::namespaces(cluster)
        .await?
        .into_iter()
        .filter(backup_projects::live_project)
        .filter_map(|n| Some((n.metadata.name?, n.metadata.uid)))
        .filter(|(name, _)| !never_a_project(name))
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
) -> Result<Vec<ObjectMeta>, zeabur_kube::ClusterError> {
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

async fn projects(
    cluster: &dyn Cluster,
    settings: &AiBuilderSettings,
    include_unused: bool,
) -> Result<BTreeMap<String, ProjectCredential>, ApiError> {
    let mut projects = BTreeMap::new();
    for (name, uid) in namespaces(cluster).await? {
        projects.insert(
            name,
            ProjectCredential {
                uid,
                keys: BTreeMap::new(),
                external: None,
                state: AiState::Unknown,
            },
        );
    }
    let credential = settings
        .agent
        .as_ref()
        .and_then(|agent| agent.credential.as_ref());
    let by_name = if include_unused {
        settings.external()
    } else {
        credential
    };
    if include_unused {
        let Ok(secrets) = metadata(cluster, None, None).await else {
            return Ok(projects);
        };
        for mut secret in secrets {
            if let Some(row) = secret.namespace.as_ref().and_then(|n| projects.get_mut(n))
                && let Some(name) = secret.name.take()
                && generated(&name)
            {
                row.keys.insert(name, secret);
            }
        }
    }
    if let Some(auth) = by_name {
        let Ok(items) = metadata(cluster, None, Some(auth)).await else {
            return Ok(projects);
        };
        for item in items {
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
    Ok(projects)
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
pub(crate) async fn get(
    Person(cluster): Person,
    headers: HeaderMap,
) -> Result<Json<AiBuilderSettings>, ApiError> {
    let cluster = cluster.as_ref();
    require_access(cluster, Lang::of(&headers)).await?;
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
        for (project, credential) in projects(cluster, &settings, removed).await? {
            if credential.keys.keys().any(|key| !other_keys.contains(key)) {
                settings.keys_left.push(project.clone());
            }
            // A build made before the key can have asked with the one it replaced.
            let refused_at = credential.external.and_then(|key| {
                let since = key.creation_timestamp.map(|at| at.0);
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
    headers: HeaderMap,
) -> Result<Json<ProjectAiBuilder>, ApiError> {
    let cluster = cluster.as_ref();
    if !namespaces(cluster)
        .await?
        .iter()
        .any(|(project, _)| project == &name)
    {
        return Err(Problem::new(
            Kind::NotFound,
            localized(
                Lang::of(&headers),
                [
                    "Can't find this project.",
                    "找不到這個專案。",
                    "找不到这个项目。",
                ],
            ),
        )
        .into());
    }
    match cluster
        .review_access(&list_read("", "pods", Some(&name)))
        .await
    {
        Ok(false) => {
            return Err(Problem::new(
                Kind::Forbidden,
                localized(
                    Lang::of(&headers),
                    [
                        "You don't have permission to view this project.",
                        "你沒有檢視這個專案的權限。",
                        "你没有查看这个项目的权限。",
                    ],
                ),
            )
            .into());
        }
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
        /// Supplied again at apply. Never returned by the server.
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

/// The reviewed input and its plan ID.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiBuilderApply {
    /// Send the original request again.
    pub request: AiBuilderRequest,
    /// The reviewed plan ID.
    pub plan_id: String,
}

/// The changes for review, without credentials.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiBuilderPlan {
    /// Digest of the review, project identities and object versions.
    pub id: String,
    /// Writes in order.
    pub writes: Vec<ClusterWrite>,
    /// The projects in this request.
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
    /// Why the change failed.
    pub problem: Option<AiIssue>,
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
    /// Keep the credential.
    KeepOn,
    /// Leave off.
    KeepOff,
    /// Could not confirm.
    Unknown,
}

/// Why one change could not be confirmed.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AiIssue {
    /// Cannot list credentials.
    CantRead,
    /// No permission.
    Forbidden,
    /// The object changed.
    Changed,
    /// The builder refused the settings.
    InvalidSettings,
    /// At least one selected project did not get its key.
    StagingFailed,
    /// A removal is in progress.
    Removing,
    /// The builder is still present.
    RemovalPending,
    /// The write failed.
    WriteFailed,
    /// Could not confirm.
    Unknown,
}

impl AiIssue {
    /// A safe explanation for the caller.
    #[must_use]
    pub const fn message(self, lang: Lang) -> &'static str {
        let texts = match self {
            Self::CantRead => [
                "Can't check whether this project has the key or service account the builder needs.",
                "無法確認這個專案是否有建置時需要的金鑰或服務帳號。",
                "无法确认这个项目是否有构建时需要的密钥或服务账号。",
            ],
            Self::Forbidden => [
                "You don't have permission to make this change.",
                "你沒有進行這項修改的權限。",
                "你没有进行这项修改的权限。",
            ],
            Self::Changed => [
                "The settings changed. Review them again.",
                "設定有變動，請重新檢查。",
                "设置有变动，请重新检查。",
            ],
            Self::InvalidSettings => [
                "Zeabur Builder refused these settings. Check them and update Zeabur Builder if it's older than 0.4.",
                "Zeabur Builder 不接受這些設定。請檢查設定；如果版本低於 0.4，請更新 Zeabur Builder。",
                "Zeabur Builder 不接受这些设置。请检查设置；如果版本低于 0.4，请更新 Zeabur Builder。",
            ],
            Self::StagingFailed => [
                "Couldn't save the key in every selected project. The AI builder hasn't changed.",
                "有些選取的專案無法儲存金鑰，AI 建置設定沒有變更。",
                "有些选中的项目无法保存密钥，AI 构建设置没有变更。",
            ],
            Self::Removing => [
                "The AI builder is being removed. Try again later.",
                "正在移除 AI 建置設定，請稍後再試。",
                "正在移除 AI 构建设置，请稍后重试。",
            ],
            Self::RemovalPending => [
                "The AI builder is still there. Try removing it again later.",
                "AI 建置設定還沒移除，請稍後再試一次。",
                "AI 构建设置还没移除，请稍后重试。",
            ],
            Self::WriteFailed => [
                "Couldn't save this change. Try again.",
                "無法儲存這項修改，請再試一次。",
                "无法保存这项修改，请重试。",
            ],
            Self::Unknown => [
                "Can't tell whether the change was saved. Check again.",
                "無法確認修改是否已儲存，請重新查看。",
                "无法确认修改是否已保存，请重新查看。",
            ],
        };
        localized(lang, texts)
    }
}

const fn localized(lang: Lang, [en, tw, cn]: [&'static str; 3]) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::ZhTw => tw,
        Lang::ZhCn => cn,
    }
}

fn invalid(lang: Lang, text: [&'static str; 3]) -> ApiError {
    Problem::new(Kind::Invalid, localized(lang, text)).into()
}

fn checked_model(
    provider: &str,
    model: &str,
    address: Option<&str>,
    lang: Lang,
) -> Result<(), ApiError> {
    if provider.trim().is_empty()
        || provider.chars().count() > 64
        || model.trim().is_empty()
        || model.chars().count() > 256
        || provider.chars().chain(model.chars()).any(char::is_control)
    {
        return Err(invalid(
            lang,
            [
                "Enter the provider and model names.",
                "請填寫服務商和模型名稱。",
                "请填写服务商和模型名称。",
            ],
        ));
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
        return Err(invalid(
            lang,
            [
                "Enter an HTTP or HTTPS address of up to 2,048 characters. Leave out user names, passwords, spaces, and everything from ? or # on.",
                "請輸入 HTTP 或 HTTPS 網址，最多 2,048 個字元。不要包含帳號、密碼、空格，以及 ? 或 # 之後的內容。",
                "请输入 HTTP 或 HTTPS 地址，最多 2,048 个字符。不要包含账号、密码、空格，以及 ? 或 # 之后的内容。",
            ],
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

fn external_access(auth: &AgentCredential, lang: Lang) -> ApiError {
    let text = match (auth, lang) {
        (AgentCredential::ServiceAccount { name }, Lang::En) => format!(
            "The service account {name} controls which projects can sign in. Change access there, or switch to an API key."
        ),
        (AgentCredential::ServiceAccount { name }, Lang::ZhTw) => {
            format!("哪些專案能登入由服務帳號 {name} 決定。請修改帳號權限，或改用 API 金鑰。")
        }
        (AgentCredential::ServiceAccount { name }, Lang::ZhCn) => {
            format!("项目能否登录取决于服务账号 {name}。请修改账号权限，或改用 API 密钥。")
        }
        (AgentCredential::Secret { name, .. }, Lang::En) => format!(
            "The secret {name} is managed outside Zeabur OSS. Change access there, or switch to an API key."
        ),
        (AgentCredential::Secret { name, .. }, Lang::ZhTw) => {
            format!("機密變數 {name} 由其他工具管理。請到那個工具修改權限，或改用 API 金鑰。")
        }
        (AgentCredential::Secret { name, .. }, Lang::ZhCn) => {
            format!("机密变量 {name} 由其他工具管理。请在那个工具中修改权限，或改用 API 密钥。")
        }
    };
    Problem::new(Kind::Invalid, text).into()
}

fn desired_model(
    current: &Current,
    credentials: &BTreeMap<String, ProjectCredential>,
    request: &AiBuilderRequest,
    lang: Lang,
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
    let address = base_url.as_deref().filter(|s| !s.is_empty());
    checked_model(provider, model, address, lang)?;
    if key
        .as_ref()
        .is_some_and(|k| k.trim().is_empty() || k.len() > 65536)
    {
        return Err(invalid(
            lang,
            [
                "Enter a valid API key.",
                "請輸入有效的 API 金鑰。",
                "请输入有效的 API 密钥。",
            ],
        ));
    }
    let before = existing.and_then(zeabur_builder::agent_model);
    let changed =
        before.is_some_and(|m| m.provider != *provider || m.base_url.as_deref() != address);
    let external = current.settings.external();
    let keep = external.is_some() && !use_api_key;
    if keep && (key.is_some() || changed) {
        return Err(invalid(
            lang,
            [
                "Zeabur OSS doesn't manage how the AI builder signs in. Change these settings in YAML, or switch to an API key.",
                "AI 建置的登入方式不是由 Zeabur 開源版管理。請在 YAML 裡修改這些設定，或改用 API 金鑰。",
                "AI 构建的登录方式不是由 Zeabur 开源版管理。请在 YAML 中修改这些设置，或改用 API 密钥。",
            ],
        ));
    }
    if let Some(auth) = external
        && keep
        && credentials.iter().any(|(name, c)| {
            c.state == AiState::Unknown || projects.contains(name) != (c.state == AiState::On)
        })
    {
        return Err(external_access(auth, lang));
    }
    let adding = projects.iter().any(|name| {
        credentials
            .get(name)
            .is_some_and(|c| matches!(c.state, AiState::Off | AiState::NotSetUp))
    });
    let switching = external.is_some() && *use_api_key && !projects.is_empty();
    if key.is_none() && (changed || adding || switching) && !keep {
        return Err(invalid(
            lang,
            [
                "Enter the API key again for all selected projects. A key can't be copied from another project.",
                "請重新輸入 API 金鑰，套用到所有選取的專案。金鑰無法從其他專案複製。",
                "请重新输入 API 密钥，应用到所有选中的项目。密钥无法从其他项目复制。",
            ],
        ));
    }

    let auth = match before {
        Some(old) if keep || (key.is_none() && !changed && external.is_none()) => old.auth.clone(),
        Some(_) | None => ModelAuth::ApiKey {
            api_key: SecretKeyRef {
                name: format!("{PREFIX}{FILLED_AT_APPLY}"),
                key: "api-key".to_owned(),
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
    revision: &str,
    cleanup: bool,
) -> Option<ClusterWrite> {
    let target = WriteTarget::of(&CLUSTER_BUILDERS.resource(), "", AGENT);
    let Some(desired) = desired else {
        return existing.map(|o| {
            ClusterWrite::delete(
                target,
                o.metadata.uid.clone(),
                o.metadata.resource_version.clone(),
            )
        });
    };
    if let Some(builder) = existing {
        let before = zeabur_builder::agent_model(builder)?;
        let (old, new) = (json!(before), json!(desired));
        let mut ops = Vec::new();
        for field in ["provider", "model", "baseUrl", "auth"] {
            let value = new.get(field);
            if old.get(field) == value {
                continue;
            }
            let path = format!("/spec/agent/model/{field}");
            ops.push(value.map_or_else(|| remove(&path), |value| add(&path, json!(value))));
        }
        if ops.is_empty() && !cleanup {
            return None;
        }
        // Advance the version even when only the project selection changes.
        ops.push(
            if builder
                .metadata
                .annotations
                .as_ref()
                .is_none_or(BTreeMap::is_empty)
            {
                add("/metadata/annotations", json!({REVISION:revision}))
            } else {
                add(
                    &zeabur_plan::json::pointer(&["metadata", "annotations", REVISION]),
                    json!(revision),
                )
            },
        );
        Some(ClusterWrite {
            before_yaml: yaml(&shown(before)),
            after_yaml: yaml(&shown(desired)),
            ..ClusterWrite::new(target, patch(&builder.metadata, ops))
        })
    } else {
        let body = json!({"apiVersion":target.api_version,"kind":target.kind,"metadata":{"name":AGENT,"annotations":{REVISION:revision}},
            "spec":{"type":AGENT,"frontend":{"type":"dockerfile.v0"},"agent":{"model":desired}}});
        Some(ClusterWrite {
            after_yaml: yaml(&body),
            ..ClusterWrite::create(target, body)
        })
    }
}

/// The model as the review shows it: another way to sign in by its type only.
fn shown(model: &ModelSpec) -> Value {
    let mut value = json!(model);
    if let Some(address) = &model.base_url
        && let Some(url) = value.get_mut("baseUrl")
    {
        *url = json!(display_url(address));
    }
    if managed_name(model).is_none()
        && let Some(auth) = value.get_mut("auth")
    {
        *auth = json!({"type":auth.get("type")});
    }
    value
}

fn stage(project: &str, name: &str) -> ClusterWrite {
    let target = WriteTarget::of(&ResourceRef::of::<Secret>(), project, name);
    let body = json!({"apiVersion":"v1","kind":"Secret","metadata":{"name":name,"namespace":project,
        "labels":{LABEL:"true"}},"immutable":true,"stringData":{"api-key":FILLED_AT_APPLY}});
    ClusterWrite {
        after_yaml: yaml(&body),
        ..ClusterWrite::create(target, body)
    }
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

struct Review {
    plan: AiBuilderPlan,
    cleanup: usize,
    desired: Option<ModelSpec>,
    builder: Option<ClusterBuilder>,
}

fn check_access(current: &Current, removing: bool, lang: Lang) -> Result<(), ApiError> {
    let settings = &current.settings;
    if !removing
        && current
            .builder
            .as_ref()
            .is_some_and(|b| b.metadata.deletion_timestamp.is_some())
    {
        return Err(Problem::new(Kind::Changed, AiIssue::Removing.message(lang)).into());
    }
    if let Some(manager) = settings.managed_by {
        let tool = manager.name();
        let mut problem = Problem::new(
            Kind::Managed,
            match lang {
                Lang::En => format!("{tool} manages the AI builder. Change it there."),
                Lang::ZhTw => format!("AI 建置由 {tool} 管理，請到 {tool} 修改。"),
                Lang::ZhCn => format!("AI 构建由 {tool} 管理，请在 {tool} 中修改。"),
            },
        );
        problem.managed_by = Some(manager);
        return Err(problem.into());
    }
    if settings.installed == Some(false) {
        return Err(Problem::new(
            Kind::NotFound,
            localized(
                lang,
                [
                    "Install Zeabur Builder first.",
                    "請先安裝 Zeabur Builder。",
                    "请先安装 Zeabur Builder。",
                ],
            ),
        )
        .into());
    }
    if removing && !settings.can_remove {
        return Err(Problem::new(Kind::Forbidden, localized(lang, [
            "Can't remove the AI builder. Check your permissions. The project keys were kept.",
            "無法移除 AI 建置設定，請檢查權限。專案的金鑰已保留。",
            "无法移除 AI 构建设置，请检查权限。项目的密钥已保留。",
        ])).into());
    }
    if !removing && !settings.can_change {
        return Err(Problem::new(Kind::Forbidden, AiIssue::Forbidden.message(lang)).into());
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
        suffix.len() == 32
            && suffix
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn managed_name(model: &ModelSpec) -> Option<&str> {
    if let ModelAuth::ApiKey { api_key } = &model.auth
        && (generated(&api_key.name) || api_key.name.strip_prefix(PREFIX) == Some(FILLED_AT_APPLY))
    {
        return Some(&api_key.name);
    }
    None
}

fn project_change(
    project: &str,
    credential: &ProjectCredential,
    selected: bool,
    keep: Option<&str>,
    rotating: bool,
    plan: &mut AiBuilderPlan,
    after: &mut Vec<ClusterWrite>,
) -> (AiChange, Option<AiIssue>) {
    let mut cleanup = false;
    for (name, meta) in &credential.keys {
        if selected && Some(name.as_str()) == keep {
            continue;
        }
        cleanup = true;
        after.push(ClusterWrite::delete(
            WriteTarget::of(&ResourceRef::of::<Secret>(), project, name),
            meta.uid.clone(),
            meta.resource_version.clone(),
        ));
    }
    if credential.state == AiState::Unknown {
        return (AiChange::Unknown, Some(AiIssue::CantRead));
    }
    let change = if selected
        && rotating
        && let Some(name) = keep
    {
        plan.writes.push(stage(project, name));
        if credential.state == AiState::On {
            AiChange::Replace
        } else {
            AiChange::Enable
        }
    } else if !selected && credential.state == AiState::On && !credential.keys.is_empty() {
        AiChange::Disable
    } else if cleanup {
        AiChange::CleanUp
    } else if selected {
        AiChange::KeepOn
    } else {
        AiChange::KeepOff
    };
    (change, None)
}

async fn review(
    state: &AppState,
    cluster: &dyn Cluster,
    request: &AiBuilderRequest,
    lang: Lang,
) -> Result<Review, ApiError> {
    fn version(m: &ObjectMeta) -> (Option<&str>, Option<&str>) {
        (m.uid.as_deref(), m.resource_version.as_deref())
    }
    require_access(cluster, lang).await?;
    let current = read(cluster).await?;
    let removing = matches!(request, AiBuilderRequest::Remove);
    check_access(&current, removing, lang)?;
    let mut credentials = projects(cluster, &current.settings, true).await?;
    for row in credentials.values_mut() {
        row.keys
            .retain(|name, _| !current.other_keys.contains(name));
    }
    let wanted = match request {
        AiBuilderRequest::Set { projects, .. } => {
            if projects.iter().any(|name| !credentials.contains_key(name)) {
                return Err(invalid(
                    lang,
                    [
                        "Can't find some of these projects. Check the names.",
                        "找不到部分專案，請檢查專案名稱。",
                        "有些项目找不到，请检查项目名称。",
                    ],
                ));
            }
            Some(projects)
        }
        AiBuilderRequest::Remove => None,
    };
    let desired = desired_model(&current, &credentials, request, lang)?;
    let rotating = matches!(request, AiBuilderRequest::Set { key: Some(_), .. });
    let mut plan = AiBuilderPlan {
        id: String::new(),
        writes: Vec::new(),
        projects: Vec::new(),
        services: BTreeMap::new(),
        unread_projects: Vec::new(),
    };
    if removing {
        impact(&mut plan, state, cluster, &credentials).await;
    }
    let mut after = Vec::new();
    let mut versions = Vec::new();
    for (project, credential) in &credentials {
        let selected = wanted.is_some_and(|names| names.contains(project));
        let (change, problem) = project_change(
            project,
            credential,
            selected,
            desired.as_ref().and_then(managed_name),
            rotating,
            &mut plan,
            &mut after,
        );
        plan.projects.push(AiProjectChange {
            project: project.clone(),
            change,
            problem,
        });

        versions.push((
            &credential.uid,
            credential.external.as_ref().map(version),
            credential.keys.values().map(version).collect::<Vec<_>>(),
        ));
    }
    plan.writes.extend(builder_write(
        current.builder.as_ref(),
        desired.as_ref(),
        FILLED_AT_APPLY,
        !after.is_empty(),
    ));
    let cleanup = plan.writes.len();
    plan.writes.extend(after);
    let version = current.builder.as_ref().map(|b| version(&b.metadata));
    let bytes = serde_json::to_vec(&(&plan, version, versions, wanted))
        .map_err(|_error| Problem::new(Kind::Internal, AiIssue::WriteFailed.message(lang)))?;
    plan.id = hex::encode(Sha256::digest(bytes));
    Ok(Review {
        plan,
        cleanup,
        desired,
        builder: current.builder,
    })
}

// An extractor error can include field names from the request.
fn bad_settings(lang: Lang) -> ApiError {
    Problem::new(
        Kind::BadRequest,
        localized(
            lang,
            [
                "Couldn't read the AI builder settings. Check the format.",
                "無法讀取 AI 建置設定，請檢查格式。",
                "无法读取 AI 构建设置，请检查格式是否正确。",
            ],
        ),
    )
    .into()
}

#[utoipa::path(post, path = "/api/v1/cluster/ai-builder/plan", tag = "cluster",
    operation_id = "planAiBuilder", request_body = AiBuilderRequest,
    responses((status = 200, body = AiBuilderPlan), Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<422>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    headers: HeaderMap,
    body: Result<Json<AiBuilderRequest>, ApiError>,
) -> Result<Json<AiBuilderPlan>, ApiError> {
    let lang = Lang::of(&headers);
    let Json(request) = body.map_err(|_error| bad_settings(lang))?;
    Ok(Json(
        review(&state, cluster.as_ref(), &request, lang).await?.plan,
    ))
}

/// The builder result and any project keys left to clean up.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiBuilderApplied {
    /// Absent when the settings were saved, even if cleanup needs another try.
    pub builder_problem: Option<AiIssue>,
    /// The projects in this request.
    pub projects: Vec<AiProjectResult>,
}

/// What is known after the save.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiProjectResult {
    /// The project name.
    pub project: String,
    /// Availability after the writes.
    pub state: AiState,
    /// A key the builder does not use remains.
    pub unused_key: bool,
    /// Names of Secrets that could not be deleted.
    pub leftover_keys: Vec<String>,
    /// Why the change failed.
    pub problem: Option<AiIssue>,
}

async fn send(
    cluster: &dyn Cluster,
    write: &ClusterWrite,
    key: Option<&str>,
) -> Result<Written, AiIssue> {
    let mut request = zeabur_apply::request(&write.target.object(), &write.write);
    let target = &request.target;
    if let Some(key) = key {
        let WriteBody::Create(body) = &mut request.body else {
            return Err(AiIssue::WriteFailed);
        };
        *body
            .pointer_mut("/stringData/api-key")
            .ok_or(AiIssue::WriteFailed)? = json!(key);
    }
    let error = match cluster.write(&request).await {
        Ok(written) => return Ok(written),
        Err(error) => error,
    };
    if error.code() == Some(422)
        && let WriteBody::JsonPatch(ops) = &request.body
    {
        let metadata = cluster
            .named_metadata(&target.resource(), target.namespace(), &target.name)
            .await
            .map_err(|_error| AiIssue::CantRead)?;
        if !metadata
            .first()
            .is_some_and(|meta| zeabur_apply::tests_hold(ops, &json!({"metadata":meta})))
        {
            return Err(AiIssue::Changed);
        }
    }
    Err(match error.code() {
        Some(403) => AiIssue::Forbidden,
        Some(404 | 409) => AiIssue::Changed,
        Some(422) if target.kind == "ClusterBuilder" => AiIssue::InvalidSettings,
        Some(400..=499) => AiIssue::WriteFailed,
        Some(_) | None => AiIssue::Unknown,
    })
}

fn revision(builder: &ClusterBuilder) -> Option<&str> {
    builder
        .metadata
        .annotations
        .as_ref()?
        .get(REVISION)
        .map(String::as_str)
}

async fn switch(
    cluster: &dyn Cluster,
    write: Option<&ClusterWrite>,
    desired: Option<&ModelSpec>,
    nonce: &str,
) -> Result<(), AiIssue> {
    let (answer, mismatch) = match write {
        Some(write) => match send(cluster, write, None).await {
            Ok(written) => (written.object, AiIssue::Unknown),
            Err(issue @ (AiIssue::Unknown | AiIssue::Changed)) => (None, issue),
            Err(issue) => return Err(issue),
        },
        None if desired.is_some() => return Ok(()),
        None => (None, AiIssue::Unknown),
    };
    let actual = if let Some(object) = answer {
        Some(serde_json::from_value::<ClusterBuilder>(object).map_err(|_error| AiIssue::Unknown)?)
    } else {
        confirmed(cluster).await.ok_or(AiIssue::Unknown)?.builder
    };
    let Some(model) = desired else {
        return if actual.is_none() {
            Ok(())
        } else {
            Err(AiIssue::RemovalPending)
        };
    };
    let builder = actual.ok_or(mismatch)?;
    if builder.metadata.deletion_timestamp.is_some() {
        return Err(AiIssue::Removing);
    }
    if zeabur_builder::agent_model(&builder) != Some(model) || revision(&builder) != Some(nonce) {
        return Err(mismatch);
    }
    Ok(())
}

async fn put_key(
    cluster: &dyn Cluster,
    project: &str,
    name: &str,
    key: &str,
) -> Result<ClusterWrite, AiIssue> {
    let write = stage(project, name);
    let object = send(cluster, &write, Some(key))
        .await?
        .object
        .ok_or(AiIssue::Unknown)?;
    let uid = object
        .pointer("/metadata/uid")
        .and_then(Value::as_str)
        .ok_or(AiIssue::Unknown)?;
    if object.pointer("/metadata/deletionTimestamp").is_some()
        || object.get("immutable").and_then(Value::as_bool) != Some(true)
        || object.pointer("/data/api-key").is_none()
        || object
            .pointer("/metadata/labels/zeabur.com~1ai-builder")
            .and_then(Value::as_str)
            != Some("true")
    {
        return Err(AiIssue::Unknown);
    }
    Ok(ClusterWrite::delete(
        write.target,
        Some(uid.to_owned()),
        object
            .pointer("/metadata/resourceVersion")
            .and_then(Value::as_str)
            .map(str::to_owned),
    ))
}

fn blocked(plan: &AiBuilderPlan, request: &AiBuilderRequest, lang: Lang) -> Result<(), ApiError> {
    let AiBuilderRequest::Set { projects, .. } = request else {
        return Ok(());
    };
    let problems = plan
        .projects
        .iter()
        .filter(|row| projects.contains(&row.project))
        .filter_map(|row| Some(format!("{}  {}", row.project, row.problem?.message(lang))))
        .collect::<Vec<_>>();
    if problems.is_empty() {
        return Ok(());
    }
    let message = localized(
        lang,
        [
            "The AI builder hasn't changed. Leave these projects out or fix the problems and try again.",
            "AI 建置設定沒有變更。請取消選取這些專案，或解決問題後再試一次。",
            "AI 构建设置没有变更。请取消选择这些项目，或解决问题后重试。",
        ],
    );
    Err(Problem::new(Kind::Invalid, format!("{message} {}", problems.join(" "))).into())
}

async fn save(
    cluster: &dyn Cluster,
    review: Review,
    request: &AiBuilderRequest,
    nonce: &str,
) -> AiBuilderApplied {
    let Review {
        plan,
        cleanup,
        mut desired,
        builder,
    } = review;
    let (_, after) = plan.writes.split_at(cleanup);
    let mut problems = BTreeMap::new();
    let mut rollback = Vec::new();
    if let Some(model) = &mut desired
        && let ModelAuth::ApiKey { api_key } = &mut model.auth
        && api_key.name == format!("{PREFIX}{FILLED_AT_APPLY}")
    {
        api_key.name = format!("{PREFIX}{nonce}");
        if let AiBuilderRequest::Set {
            key: Some(key),
            projects,
            ..
        } = request
        {
            let names = projects.iter().collect::<Vec<_>>();
            for chunk in names.chunks(CONCURRENCY) {
                let jobs = chunk
                    .iter()
                    .map(|project| put_key(cluster, project, &api_key.name, key));
                for (&project, result) in chunk.iter().zip(join_all(jobs).await) {
                    match result {
                        Ok(delete) => rollback.push(delete),
                        Err(issue) => {
                            problems.insert(project.clone(), issue);
                        }
                    }
                }
            }
        }
    }
    let builder_problem = if problems.is_empty() {
        let write = builder_write(builder.as_ref(), desired.as_ref(), nonce, !after.is_empty());
        switch(cluster, write.as_ref(), desired.as_ref(), nonce)
            .await
            .err()
    } else {
        Some(AiIssue::StagingFailed)
    };
    let keep = desired.as_ref().and_then(managed_name);
    let (deletes, saved) = match builder_problem {
        None => (after, keep.map(|name| (name, nonce))),
        // The write may still arrive, so its key stays.
        Some(AiIssue::Unknown) => (&[][..], None),
        Some(_) => (rollback.as_slice(), None),
    };
    let leftovers = clean_up(cluster, deletes, saved, &mut problems).await;
    result(cluster, plan, builder_problem, problems, leftovers).await
}

async fn clean_up(
    cluster: &dyn Cluster,
    deletes: &[ClusterWrite],
    saved: Option<(&str, &str)>,
    problems: &mut BTreeMap<String, AiIssue>,
) -> BTreeMap<String, Vec<String>> {
    let mut leftovers = BTreeMap::<String, Vec<String>>::new();
    for chunk in deletes.chunks(CONCURRENCY) {
        let current = confirmed(cluster).await;
        let jobs = chunk.iter().map(|write| async {
            let current = current.as_ref().ok_or(AiIssue::CantRead)?;
            let name = &write.target.name;
            if current.other_keys.contains(name) {
                return Err(AiIssue::Changed);
            }
            // Only this save can turn off a project using the agent's current key.
            if current.active_key() == Some(name)
                && !saved.is_some_and(|(key, id)| {
                    key == name && current.builder.as_ref().and_then(revision) == Some(id)
                })
            {
                return Err(AiIssue::Changed);
            }
            send(cluster, write, None).await.map(|_written| ())
        });
        for (write, result) in chunk.iter().zip(join_all(jobs).await) {
            if let Err(issue) = result {
                let target = &write.target;
                problems.insert(target.namespace.clone(), issue);
                leftovers
                    .entry(target.namespace.clone())
                    .or_default()
                    .push(target.name.clone());
            }
        }
    }
    leftovers
}

async fn result(
    cluster: &dyn Cluster,
    plan: AiBuilderPlan,
    builder_problem: Option<AiIssue>,
    mut problems: BTreeMap<String, AiIssue>,
    mut leftovers: BTreeMap<String, Vec<String>>,
) -> AiBuilderApplied {
    let mut applied = AiBuilderApplied {
        builder_problem,
        projects: Vec::new(),
    };
    let current = confirmed(cluster).await;
    let observed = match &current {
        Some(c) => projects(cluster, &c.settings, true).await.ok(),
        None => None,
    };
    for row in plan.projects {
        let project = row.project;
        let actual = observed.as_ref().and_then(|rows| rows.get(&project));
        let state = actual.map_or(AiState::Unknown, |c| c.state);
        let unused_key = current.as_ref().zip(actual).is_some_and(|(c, row)| {
            row.keys
                .keys()
                .any(|name| Some(name.as_str()) != c.active_key() && !c.other_keys.contains(name))
        });
        let problem = if state == AiState::Unknown {
            Some(AiIssue::CantRead)
        } else {
            problems.remove(&project)
        };
        applied.projects.push(AiProjectResult {
            leftover_keys: leftovers.remove(&project).unwrap_or_default(),
            project,
            state,
            unused_key,
            problem,
        });
    }
    applied
}

#[utoipa::path(post, path = "/api/v1/cluster/ai-builder/apply", tag = "cluster",
    operation_id = "applyAiBuilder", request_body = AiBuilderApply,
    responses((status = 200, body = AiBuilderApplied), Problems<400>, Problems<403>, Problems<404>, Problems<409>, Problems<422>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    headers: HeaderMap,
    body: Result<Json<AiBuilderApply>, ApiError>,
) -> Result<Json<AiBuilderApplied>, ApiError> {
    let lang = Lang::of(&headers);
    let Json(input) = body.map_err(|_error| bad_settings(lang))?;
    let cluster = cluster.as_ref();
    let review = review(&state, cluster, &input.request, lang).await?;
    if review.plan.id != input.plan_id {
        return Err(Problem::new(Kind::Changed, AiIssue::Changed.message(lang)).into());
    }
    blocked(&review.plan, &input.request, lang)?;
    let nonce = zeabur_core::crypto::random::<16>()
        .map_err(|_error| Problem::new(Kind::Internal, AiIssue::WriteFailed.message(lang)))?;
    Ok(Json(
        save(cluster, review, &input.request, &hex::encode(nonce)).await,
    ))
}
