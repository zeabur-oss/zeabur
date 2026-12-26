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
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_SERVICE, never_a_project};
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::{Secret, ServiceAccount};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ResourceRef, WriteBody, Written};
use zeabur_model::adapters::images::repository;
use zeabur_model::adapters::provenance::detect_tool;
use zeabur_model::{ObjectReference, Tool};
use zeabur_modules::Reading;
use zeabur_modules::zeabur_builder::{
    self, AGENT, AgentBuilder, AgentCredential, BUILDS, CLUSTER_BUILDERS, ClusterBuilder,
    ModelAuth, ModelSpec, SecretKeyRef,
};
use zeabur_plan::{FILLED_AT_APPLY, Write};

use super::{backup_projects, modules};
use crate::error::{ApiError, Problems, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::page::Lang;
use crate::writes::{ClusterWrite, WriteTarget};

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
    /// The model, required credential reference and controller conditions.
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
    /// The projects in this request.
    pub projects: Vec<AiProject>,
}

/// One visible project.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiProject {
    /// The project namespace.
    pub origin: ObjectReference,
    /// The project name.
    pub project: String,
    /// Availability in this project.
    pub state: AiState,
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
}

impl AiBuilderSettings {
    fn external(&self) -> Option<&AgentCredential> {
        self.agent.as_ref()?.credential.as_ref().filter(
            |c| !matches!(c, AgentCredential::Secret { name, .. } if name.starts_with(PREFIX)),
        )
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
    visible: bool,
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

async fn read(cluster: &dyn Cluster) -> Result<Current, ApiError> {
    let unread = |e| read_problem(e, "AI builder", CLUSTER_BUILDERS.resource().listed_in(None));
    let (installed, error, builders) = match modules::read_in(cluster, &CLUSTER_BUILDERS, None)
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
    let verb = if builder.is_some() { "patch" } else { "create" };
    let can_change = editable
        && builder
            .as_ref()
            .is_none_or(|b| b.metadata.deletion_timestamp.is_none())
        && allowed(cluster, builder_right(verb)).await;
    let can_remove =
        editable && (builder.is_none() || allowed(cluster, builder_right("delete")).await);
    let settings = AiBuilderSettings {
        installed,
        exists: error.is_none().then_some(builder.is_some()),
        error,
        agent,
        base_url,
        sign_in,
        managed_by,
        can_change,
        can_remove,
        projects: Vec::new(),
    };
    Ok(Current { settings, builder })
}

async fn visible(cluster: &dyn Cluster, project: Option<&str>) -> Result<bool, ()> {
    cluster
        .review_access(&Denied::new("list", "", "pods", project, None))
        .await
        .map_err(|_error| ())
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
    if let Some(auth) = external {
        let (resource, name) = required(auth);
        return cluster.named_metadata(&resource, namespace, name).await;
    }
    cluster
        .list_labelled(&ResourceRef::of::<Secret>(), namespace, LABEL, "true")
        .await
}

async fn inventory(
    cluster: &dyn Cluster,
    names: &[&String],
    external: Option<&AgentCredential>,
) -> BTreeMap<String, Vec<ObjectMeta>> {
    let mut rows = BTreeMap::new();
    if names.is_empty() {
        return rows;
    }
    match metadata(cluster, None, external).await {
        Ok(items) => {
            for name in names {
                rows.insert((*name).clone(), Vec::new());
            }
            for item in items {
                if let Some(row) = item.namespace.as_ref().and_then(|n| rows.get_mut(n)) {
                    row.push(item);
                }
            }
        }
        Err(error) if error.code() == Some(403) => {
            for chunk in names.chunks(CONCURRENCY) {
                let reads = chunk
                    .iter()
                    .map(|name| metadata(cluster, Some(name), external));
                for (&name, result) in chunk.iter().zip(join_all(reads).await) {
                    if let Ok(items) = result {
                        rows.insert(name.clone(), items);
                    }
                }
            }
        }
        Err(_error) => {}
    }
    rows
}

async fn projects(
    cluster: &dyn Cluster,
    settings: &AiBuilderSettings,
    include_unused: bool,
) -> Result<(BTreeMap<String, ProjectCredential>, usize), ApiError> {
    let mut projects = BTreeMap::new();
    let names = namespaces(cluster).await?;
    let all = visible(cluster, None).await.unwrap_or(false);
    let mut readable = Vec::new();
    for chunk in names.chunks(CONCURRENCY) {
        let checks = chunk.iter().map(|(name, _)| async move {
            if all {
                Ok(true)
            } else {
                visible(cluster, Some(name)).await
            }
        });
        for ((name, uid), access) in chunk.iter().zip(join_all(checks).await) {
            if access == Ok(false) {
                continue;
            }
            if access.is_ok() {
                readable.push(name);
            }
            projects.insert(
                name.clone(),
                ProjectCredential {
                    visible: access.is_ok(),
                    uid: uid.clone(),
                    keys: BTreeMap::new(),
                    external: None,
                    state: AiState::Unknown,
                },
            );
        }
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
    let mut others = match by_name {
        Some(auth) => inventory(cluster, &readable, Some(auth)).await,
        None => BTreeMap::new(),
    };
    let mut secrets = if include_unused {
        inventory(cluster, &readable, None).await
    } else {
        BTreeMap::new()
    };
    for (project, row) in &mut projects {
        if !row.visible {
            continue;
        }
        if include_unused {
            let Some(keys) = secrets.remove(project) else {
                continue;
            };
            row.keys = keys
                .into_iter()
                .filter_map(|mut m| {
                    let name = m.name.take()?;
                    name.starts_with(PREFIX).then_some((name, m))
                })
                .collect();
        }
        let present = if by_name.is_some() {
            let Some(mut objects) = others.remove(project) else {
                continue;
            };
            row.external = objects.pop();
            row.external.is_some()
        } else {
            credential.is_some_and(|auth| row.keys.contains_key(required(auth).1))
        };
        row.state = availability(settings, Ok(present));
    }
    let skipped = names.len().saturating_sub(projects.len());
    Ok((projects, skipped))
}

#[utoipa::path(get, path = "/api/v1/cluster/ai-builder", tag = "cluster",
    operation_id = "getAiBuilder", responses((status = 200, body = AiBuilderSettings), Problems<403>))]
pub(crate) async fn get(Person(cluster): Person) -> Result<Json<AiBuilderSettings>, ApiError> {
    let cluster = cluster.as_ref();
    let mut settings = read(cluster).await?.settings;
    if settings.installed == Some(true) && settings.error.is_none() {
        for (project, credential) in projects(cluster, &settings, false).await?.0 {
            settings.projects.push(AiProject {
                origin: ObjectReference::complete("v1", "Namespace", None, &project),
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
    if !visible(cluster, None).await.unwrap_or(false) {
        match visible(cluster, Some(&name)).await {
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
            Err(()) => {
                return Ok(Json(ProjectAiBuilder {
                    state: AiState::Unknown,
                    missing: None,
                    can_enable: false,
                }));
            }
            Ok(true) => {}
        }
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
    let can_enable = settings.can_change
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
    /// Projects the caller cannot open.
    pub skipped_projects: usize,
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
                "請填寫供應商和模型名稱。",
                "请填写提供商和模型名称。",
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

fn patch(meta: &ObjectMeta, mut operations: Vec<Value>) -> Write {
    operations.insert(
        0,
        json!({"op":"test","path":"/metadata/resourceVersion","value":meta.resource_version}),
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
                "The AI builder signs in another way. Change the sign-in settings in YAML or switch to an API key.",
                "AI 建置目前用其他方式登入。請在 YAML 裡修改登入設定，或改用 API 金鑰。",
                "AI 构建目前用其他方式登录。请在 YAML 中修改登录设置，或改用 API 密钥。",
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
    revision: Option<&str>,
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
            ops.push(value.map_or_else(
                || json!({"op":"remove","path":path}),
                |value| json!({"op":"add","path":path,"value":value}),
            ));
        }
        // Advance the reviewed version before cleanup so an earlier save can't switch to a key we
        // delete. Creation is exclusive.
        if let Some(value) = revision {
            let op = if builder
                .metadata
                .annotations
                .as_ref()
                .is_none_or(BTreeMap::is_empty)
            {
                json!({"op":"add","path":"/metadata/annotations","value":{REVISION:value}})
            } else {
                json!({"op":"add","path":zeabur_plan::json::pointer(&["metadata","annotations",REVISION]),"value":value})
            };
            ops.push(op);
        }
        (!ops.is_empty()).then(|| {
            ClusterWrite::new(
                target,
                patch(&builder.metadata, ops),
                Some(&shown(before)),
                Some(&shown(desired)),
            )
        })
    } else {
        let body = json!({"apiVersion":target.api_version,"kind":target.kind,"metadata":{"name":AGENT},
            "spec":{"type":AGENT,"frontend":{"type":"dockerfile.v0"},"agent":{"model":desired}}});
        Some(ClusterWrite::create(target, body.clone(), &body))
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
    ClusterWrite::create(target, body.clone(), &body)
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
    let mut services = BTreeSet::new();
    let mut images = BTreeSet::new();
    for build in builds
        .iter()
        .filter(|b| b.data.pointer("/spec/builderRef").and_then(Value::as_str) == Some(AGENT))
    {
        if let Some(name) = build
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(LABEL_SERVICE))
        {
            services.insert(name.clone());
        }
        for image in [
            build.data.pointer("/spec/output/image"),
            build.data.pointer("/status/latestImage"),
        ]
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        {
            images.insert(repository(image));
        }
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
    if let Some(tool) = settings.managed_by {
        let mut problem = Problem::new(
            Kind::Managed,
            localized(
                lang,
                [
                    "{tool} manages the AI builder. Change it there.",
                    "AI 建置由 {tool} 管理，請到 {tool} 修改。",
                    "AI 构建由 {tool} 管理，请在 {tool} 中修改。",
                ],
            )
            .replace("{tool}", tool.name()),
        );
        problem.managed_by = Some(tool);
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
    let names: Vec<_> = credentials
        .iter()
        .filter_map(|(name, row)| {
            if !row.visible {
                plan.unread_projects.push(name.clone());
                return None;
            }
            Some(name)
        })
        .collect();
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

fn managed_name(model: &ModelSpec) -> Option<&str> {
    if let ModelAuth::ApiKey { api_key } = &model.auth
        && api_key.name.starts_with(PREFIX)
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
    let current = read(cluster).await?;
    let settings = &current.settings;
    let removing = matches!(request, AiBuilderRequest::Remove);
    check_access(&current, removing, lang)?;
    let (credentials, skipped_projects) = projects(cluster, settings, true).await?;
    let wanted = match request {
        AiBuilderRequest::Set { projects, .. } => {
            if projects.iter().any(|name| !credentials.contains_key(name)) {
                return Err(invalid(
                    lang,
                    [
                        "You don't have permission to view some of these projects. Choose others.",
                        "你沒有檢視其中部分專案的權限，請選擇其他專案。",
                        "你没有查看其中部分项目的权限，请选择其他项目。",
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
        skipped_projects,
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
        (!after.is_empty()).then_some(FILLED_AT_APPLY),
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
    /// Projects the caller cannot open.
    pub skipped_projects: usize,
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
    if target.kind == "Secret" {
        let verb = zeabur_apply::refusals::verb(&request.body);
        let right = Denied::new(
            verb,
            "",
            "secrets",
            target.namespace(),
            (verb != "create").then_some(&target.name),
        );
        match cluster.review_access(&right).await {
            Ok(true) => {}
            Ok(false) => return Err(AiIssue::Forbidden),
            Err(_error) => return Err(AiIssue::CantRead),
        }
    }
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

async fn switch(
    cluster: &dyn Cluster,
    write: Option<&ClusterWrite>,
    desired: Option<&ModelSpec>,
    revision: Option<&str>,
) -> Result<(), AiIssue> {
    let answer = match write {
        Some(write) => match send(cluster, write, None).await {
            Ok(written) => written.object,
            Err(AiIssue::Unknown) => None,
            Err(issue) => return Err(issue),
        },
        None if desired.is_some() => return Ok(()),
        None => None,
    };
    let actual = if let Some(object) = answer {
        Some(serde_json::from_value::<ClusterBuilder>(object).map_err(|_error| AiIssue::Unknown)?)
    } else {
        let current = read(cluster).await.map_err(|_error| AiIssue::Unknown)?;
        if current.settings.installed != Some(true) || current.settings.error.is_some() {
            return Err(AiIssue::Unknown);
        }
        current.builder
    };
    let Some(model) = desired else {
        return if actual.is_none() {
            Ok(())
        } else {
            Err(AiIssue::RemovalPending)
        };
    };
    let builder = actual.ok_or(AiIssue::Unknown)?;
    if builder.metadata.deletion_timestamp.is_some() {
        return Err(AiIssue::Removing);
    }
    let saved = builder
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get(REVISION));
    if zeabur_builder::agent_model(&builder) != Some(model)
        || revision.is_some_and(|r| saved.map(String::as_str) != Some(r))
    {
        return Err(AiIssue::Unknown);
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
        None,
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
    let revision = (!after.is_empty() && builder.is_some()).then_some(nonce);
    let builder_problem = if problems.is_empty() {
        let write = builder_write(builder.as_ref(), desired.as_ref(), revision);
        switch(cluster, write.as_ref(), desired.as_ref(), revision)
            .await
            .err()
    } else {
        Some(AiIssue::StagingFailed)
    };
    let deletes = match builder_problem {
        None => after,
        Some(AiIssue::Unknown | AiIssue::Removing) => &[],
        Some(_) => &rollback,
    };
    for chunk in deletes.chunks(CONCURRENCY) {
        let jobs = chunk.iter().map(|write| send(cluster, write, None));
        for (write, result) in chunk.iter().zip(join_all(jobs).await) {
            if let Err(issue) = result {
                problems.insert(write.target.namespace.clone(), issue);
            }
        }
    }
    result(cluster, plan, builder_problem, problems).await
}

async fn result(
    cluster: &dyn Cluster,
    plan: AiBuilderPlan,
    builder_problem: Option<AiIssue>,
    mut problems: BTreeMap<String, AiIssue>,
) -> AiBuilderApplied {
    let mut applied = AiBuilderApplied {
        skipped_projects: plan.skipped_projects,
        builder_problem,
        projects: Vec::new(),
    };
    let current = read(cluster)
        .await
        .ok()
        .filter(|c| c.settings.installed == Some(true) && c.settings.error.is_none());
    let active = current
        .as_ref()
        .and_then(|c| c.builder.as_ref())
        .and_then(zeabur_builder::agent_model)
        .and_then(managed_name);
    let observed = match &current {
        Some(c) => projects(cluster, &c.settings, true).await.ok(),
        None => None,
    };
    for row in plan.projects {
        let project = row.project;
        let actual = observed.as_ref().and_then(|(rows, _)| rows.get(&project));
        let state = actual.map_or(AiState::Unknown, |c| c.state);
        let unused_key =
            actual.is_some_and(|c| c.keys.keys().any(|name| Some(name.as_str()) != active));
        let problem = if state == AiState::Unknown {
            Some(AiIssue::CantRead)
        } else {
            problems.remove(&project)
        };
        applied.projects.push(AiProjectResult {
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
