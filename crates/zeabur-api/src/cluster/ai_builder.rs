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

/// The same credential name in every project.
pub const SECRET: &str = "zeabur-ai-builder";
/// Only copies carrying this label with value `true` belong to Zeabur.
pub const LABEL: &str = "zeabur.com/ai-builder";
const SLOTS: &str = "zeabur.com/ai-builder-slots";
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
        self.agent
            .as_ref()?
            .credential
            .as_ref()
            .filter(|c| !matches!(c, AgentCredential::Secret { name, .. } if name == SECRET))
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
    visible: bool,
    object: Result<Option<ObjectMeta>, ()>,
    state: AiState,
}

fn slots(meta: &ObjectMeta) -> BTreeSet<&str> {
    meta.annotations
        .as_ref()
        .and_then(|a| a.get(SLOTS))
        .into_iter()
        .flat_map(|names| names.split(','))
        .filter(|name| !name.is_empty())
        .collect()
}

fn availability(settings: &AiBuilderSettings, object: &Result<Option<ObjectMeta>, ()>) -> AiState {
    let Ok(object) = object else {
        return AiState::Unknown;
    };
    if settings.error.is_some() {
        return AiState::Unknown;
    }
    let Some(agent) = &settings.agent else {
        return AiState::NotSetUp;
    };
    let Some(meta) = object else {
        return AiState::Off;
    };
    if let Some(AgentCredential::Secret { name, key }) = &agent.credential
        && name == SECRET
        && (!ours(meta) || !slots(meta).contains(key.as_str()))
    {
        return AiState::Off;
    }
    AiState::On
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
    let can_change = editable && allowed(cluster, builder_right(verb)).await;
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

fn required(external: Option<&AgentCredential>) -> (ResourceRef, &str) {
    match external {
        Some(AgentCredential::ServiceAccount { name }) => {
            (ResourceRef::of::<ServiceAccount>(), name)
        }
        Some(AgentCredential::Secret { name, .. }) => (ResourceRef::of::<Secret>(), name),
        None => (ResourceRef::of::<Secret>(), SECRET),
    }
}

async fn one(
    cluster: &dyn Cluster,
    project: &str,
    resource: &ResourceRef,
    name: &str,
) -> Result<Option<ObjectMeta>, ()> {
    cluster
        .named_metadata(resource, Some(project), name)
        .await
        .map(|items| items.into_iter().next())
        .map_err(|_error| ())
}

async fn projects(
    cluster: &dyn Cluster,
    settings: &AiBuilderSettings,
    external: Option<&AgentCredential>,
) -> Result<BTreeMap<String, ProjectCredential>, ApiError> {
    let mut projects = BTreeMap::new();
    let (resource, required_name) = required(external);
    let names = namespaces(cluster).await?;
    let all = visible(cluster, None).await.unwrap_or(false);
    let wide = cluster
        .named_metadata(&resource, None, required_name)
        .await
        .ok()
        .map(|items| {
            items
                .into_iter()
                .filter_map(|m| Some((m.namespace.clone()?, m)))
                .collect::<BTreeMap<_, _>>()
        });
    for chunk in names.chunks(CONCURRENCY) {
        let rows = chunk.iter().cloned().map(|(name, uid)| {
            let wide = &wide;
            let resource = &resource;
            async move {
                let access = if all {
                    Ok(true)
                } else {
                    visible(cluster, Some(&name)).await
                };
                let object = match access {
                    Ok(false) => return None,
                    Err(()) => Err(()),
                    Ok(true) => match wide {
                        Some(items) => Ok(items.get(&name).cloned()),
                        None => one(cluster, &name, resource, required_name).await,
                    },
                };
                let state = availability(settings, &object);
                Some((
                    name,
                    ProjectCredential {
                        uid,
                        visible: access.is_ok(),
                        object,
                        state,
                    },
                ))
            }
        });
        projects.extend(join_all(rows).await.into_iter().flatten());
    }
    Ok(projects)
}

#[utoipa::path(get, path = "/api/v1/cluster/ai-builder", tag = "cluster",
    operation_id = "getAiBuilder", responses((status = 200, body = AiBuilderSettings), Problems<403>))]
pub(crate) async fn get(Person(cluster): Person) -> Result<Json<AiBuilderSettings>, ApiError> {
    let cluster = cluster.as_ref();
    let mut settings = read(cluster).await?.settings;
    if settings.installed == Some(true) && settings.error.is_none() {
        for (project, credential) in projects(cluster, &settings, settings.external()).await? {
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
                            "Can't view this project.",
                            "沒有權限查看這個專案。",
                            "无权查看这个项目。",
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
    let (resource, required_name) = required(external);
    let object = one(cluster, &name, &resource, required_name).await;
    let state = availability(&settings, &object);
    let missing = (state == AiState::Off).then_some(match external {
        Some(AgentCredential::ServiceAccount { .. }) => MissingCredential::ServiceAccount,
        None | Some(AgentCredential::Secret { .. }) => MissingCredential::Secret,
    });
    let can_enable = settings.can_change
        && external.is_none()
        && match object {
            Ok(None) => {
                allowed(
                    cluster,
                    Denied::new("create", "", "secrets", Some(&name), None),
                )
                .await
            }
            Ok(Some(meta)) if ours(&meta) => {
                allowed(
                    cluster,
                    Denied::new("patch", "", "secrets", Some(&name), Some(SECRET)),
                )
                .await
            }
            Ok(Some(_)) | Err(()) => false,
        };
    Ok(Json(ProjectAiBuilder {
        state,
        missing,
        can_enable,
    }))
}

fn ours(meta: &ObjectMeta) -> bool {
    meta.labels
        .as_ref()
        .and_then(|l| l.get(LABEL))
        .is_some_and(|v| v == "true")
        && detect_tool(meta).is_none()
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
    /// Writes in order. Cleanup uses the version returned when saving the new key.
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
    /// The name is already in use.
    ForeignSecret,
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
            Self::ForeignSecret => [
                "Zeabur doesn't manage the secret with this name. It was left unchanged.",
                "同名的機密變數不屬於 Zeabur，已保留原樣。",
                "同名的密钥不归 Zeabur 管理，已保留。",
            ],
            Self::CantRead => [
                "Can't check whether this project has the key or service account the builder needs.",
                "無法確認這個專案是否有建置時需要的金鑰或服務帳號。",
                "无法检查这个项目里有没有构建所需的密钥或服务账号。",
            ],
            Self::Forbidden => [
                "You don't have permission to make this change.",
                "沒有權限做這項變更。",
                "没有权限进行这项更改。",
            ],
            Self::Changed => [
                "The settings changed. Review them again.",
                "設定有變動，請重新確認。",
                "设置有变动，请重新核对。",
            ],
            Self::InvalidSettings => [
                "Zeabur Builder refused these settings. Check them and update Zeabur Builder if it's older than 0.4.",
                "Zeabur Builder 不接受這些設定。請檢查設定，若版本低於 0.4，請更新 Zeabur Builder。",
                "Zeabur Builder 拒绝了这组设置。请核对设置。如果版本低于 0.4，请升级 Zeabur Builder。",
            ],
            Self::StagingFailed => [
                "Couldn't save the key in every selected project. The AI builder hasn't changed.",
                "部分勾選的專案無法儲存金鑰，AI 建置設定維持原樣。",
                "有些选中的项目没能保存密钥，AI 构建设置保持不变。",
            ],
            Self::RemovalPending => [
                "The AI builder is still there. Try removing it again later.",
                "AI 建置工具還在，請稍後再試著移除。",
                "AI 构建工具还没移除，请稍后重试。",
            ],
            Self::WriteFailed => [
                "Couldn't save this change. Try again.",
                "變更沒能儲存，請再試一次。",
                "没能保存更改，请重试。",
            ],
            Self::Unknown => [
                "Can't tell whether the change was saved. Check again.",
                "無法確認是否已儲存，請再查看一次。",
                "无法确认是否保存成功，请重新查看。",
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
                "Enter an HTTP or HTTPS address of up to 2,048 characters. Leave out sign-in details, spaces and anything starting with ? or #.",
                "請填寫 HTTP 或 HTTPS 網址，最多 2,048 個字元。不要包含帳密、空格或從 ? 或 # 開始的部分。",
                "请填写 HTTP 或 HTTPS 地址，长度不超过 2,048 个字符。去掉登录信息、空格以及从 ? 或 # 开始的内容。",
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
    let (name, text) = match auth {
        AgentCredential::ServiceAccount { name } => (
            name,
            [
                "The service account {name} controls which projects can sign in. Change access there or choose “Use an API key”.",
                "哪些專案能登入由服務帳號 {name} 決定。請修改帳號權限，或選「使用 API 金鑰」。",
                "项目能否登录取决于服务账号 {name}。请修改账号权限，或选择“使用 API 密钥”。",
            ],
        ),
        AgentCredential::Secret { name, .. } => (
            name,
            [
                "The key named {name} is managed outside Zeabur. Change access there or choose “Use an API key”.",
                "金鑰 {name} 由 Zeabur 以外的工具管理。請到原本的工具修改權限，或選「使用 API 金鑰」。",
                "密钥 {name} 由其他工具管理。请在原来的工具里修改权限，或选择“使用 API 密钥”。",
            ],
        ),
    };
    Problem::new(Kind::Invalid, localized(lang, text).replace("{name}", name)).into()
}

fn new_slot(existing: Option<&ClusterBuilder>, provider: &str, address: Option<&str>) -> String {
    let uid = existing
        .and_then(|b| b.metadata.uid.as_deref())
        .unwrap_or_default();
    let version = existing
        .and_then(|b| b.metadata.resource_version.as_deref())
        .unwrap_or_default();
    let input = format!(
        "{provider}\n{}\n{uid}\n{version}",
        address.unwrap_or_default()
    );
    format!("api-{}", hex::encode(Sha256::digest(input)))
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
    if let Some(auth) = external
        && keep
        && (projects.is_empty()
            || credentials.iter().any(|(name, c)| {
                c.state == AiState::Unknown || projects.contains(name) != (c.state == AiState::On)
            }))
    {
        return Err(external_access(auth, lang));
    }
    if keep && (key.is_some() || (changed && current.settings.sign_in.as_deref() == Some("apiKey")))
    {
        return Err(invalid(
            lang,
            [
                "Choose “Use an API key” to replace the current sign-in.",
                "要取代原本的登入方式，請選「使用 API 金鑰」。",
                "要更换登录方式，请选择“使用 API 密钥”。",
            ],
        ));
    }
    let adding = projects.iter().any(|name| {
        credentials
            .get(name)
            .is_some_and(|c| matches!(c.state, AiState::Off | AiState::NotSetUp))
    });
    if !keep && key.is_none() && (changed || adding || (external.is_some() && !projects.is_empty()))
    {
        return Err(invalid(
            lang,
            [
                "Enter the API key again for all selected projects. Zeabur can't copy a key from another project.",
                "請重新輸入 API 金鑰，套用到所有勾選的專案。Zeabur 無法從其他專案複製金鑰。",
                "请重新输入 API 密钥，所有选中的项目都会用它。Zeabur 无法从其他项目复制密钥。",
            ],
        ));
    }

    let auth = match before {
        Some(old) if keep || (key.is_none() && !changed && external.is_none()) => old.auth.clone(),
        Some(_) | None => ModelAuth::ApiKey {
            api_key: SecretKeyRef {
                name: SECRET.to_owned(),
                key: new_slot(existing, provider, address),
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
    let own = matches!(&model.auth, ModelAuth::ApiKey { api_key } if api_key.name == SECRET);
    if !own && let Some(auth) = value.get_mut("auth") {
        *auth = json!({"type":auth.get("type")});
    }
    value
}

fn secret_patch(meta: &ObjectMeta, names: &str, mut ops: Vec<Value>) -> Write {
    use zeabur_plan::json::pointer;
    ops.insert(
        0,
        json!({"op":"test","path":pointer(&["metadata","labels",LABEL]),"value":"true"}),
    );
    if meta.annotations.as_ref().is_none_or(BTreeMap::is_empty) {
        ops.push(json!({"op":"add","path":"/metadata/annotations","value":{SLOTS:names}}));
    } else {
        ops.push(
            json!({"op":"add","path":pointer(&["metadata","annotations",SLOTS]),"value":names}),
        );
    }
    patch(meta, ops)
}

/// Secret `stringData` merges into `data`. Adding `/data` would replace it (RFC 6902 §4.1).
fn stage(project: &str, existing: Option<&ObjectMeta>, slot: &str) -> ClusterWrite {
    let target = WriteTarget::of(&ResourceRef::of::<Secret>(), project, SECRET);
    let mut names = existing.map(slots).unwrap_or_default();
    names.insert(slot);
    let names = names.into_iter().collect::<Vec<_>>().join(",");
    let shown = json!({"apiVersion":"v1","kind":"Secret","metadata":{"name":SECRET,"namespace":project,
        "labels":{LABEL:"true"},"annotations":{SLOTS:names}}, "stringData":{slot:FILLED_AT_APPLY}});
    let write = existing.map_or_else(
        || Write::Create {
            body: shown.clone(),
        },
        |meta| {
            secret_patch(
                meta,
                &names,
                vec![json!({"op":"add","path":"/stringData","value":{slot:FILLED_AT_APPLY}})],
            )
        },
    );
    ClusterWrite::new(target, write, None, Some(&shown))
}

fn cleanup(project: &str, meta: &ObjectMeta, keep: Option<&str>) -> Option<ClusterWrite> {
    let target = WriteTarget::of(&ResourceRef::of::<Secret>(), project, SECRET);
    let Some(keep) = keep else {
        return Some(ClusterWrite::delete(
            target,
            meta.uid.clone(),
            meta.resource_version.clone(),
        ));
    };
    let ops: Vec<_> = slots(meta)
        .into_iter()
        .filter(|name| *name != keep)
        .map(|name| json!({"op":"remove","path":zeabur_plan::json::pointer(&["data",name])}))
        .collect();
    (!ops.is_empty()).then(|| ClusterWrite::new(target, secret_patch(meta, keep, ops), None, None))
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
    staged: usize,
    desired: Option<ModelSpec>,
    credentials: BTreeMap<String, ProjectCredential>,
}

fn check_access(settings: &AiBuilderSettings, removing: bool, lang: Lang) -> Result<(), ApiError> {
    if let Some(tool) = settings.managed_by {
        let mut problem = Problem::new(
            Kind::Managed,
            localized(
                lang,
                [
                    "Change the AI builder in the tool that manages it.",
                    "請到管理 AI 建置工具的地方修改設定。",
                    "请通过原来管理 AI 构建工具的方式修改设置。",
                ],
            ),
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
            "無法移除 AI 建置工具，請確認權限。已保留專案金鑰。",
            "无法移除 AI 构建工具，请检查权限。项目密钥已保留。",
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
        .filter_map(|(name, c)| {
            if !c.visible {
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

fn managed_slot(model: &ModelSpec) -> Option<&str> {
    if let ModelAuth::ApiKey { api_key } = &model.auth
        && api_key.name == SECRET
    {
        return Some(&api_key.key);
    }
    None
}

fn project_change(
    project: &str,
    credential: &ProjectCredential,
    selected: bool,
    desired: Option<&ModelSpec>,
    rotating: bool,
    plan: &mut AiBuilderPlan,
    after: &mut Vec<ClusterWrite>,
) -> (AiChange, Option<AiIssue>) {
    let Ok(object) = &credential.object else {
        return (AiChange::Unknown, Some(AiIssue::CantRead));
    };
    let slot = desired.and_then(managed_slot);
    if desired.is_some() && slot.is_none() {
        return (
            if credential.state == AiState::On {
                AiChange::KeepOn
            } else {
                AiChange::KeepOff
            },
            None,
        );
    }
    if object.as_ref().is_some_and(|m| !ours(m)) {
        return (AiChange::KeepOff, Some(AiIssue::ForeignSecret));
    }
    let keep = slot.filter(|_| selected);
    let change = if let Some(name) = keep
        && rotating
    {
        plan.writes.push(stage(project, object.as_ref(), name));
        if object.is_some() {
            AiChange::Replace
        } else {
            AiChange::Enable
        }
    } else if selected {
        AiChange::KeepOn
    } else {
        AiChange::KeepOff
    };
    if let Some(meta) = object
        && let Some(write) = cleanup(project, meta, keep)
    {
        after.push(write);
        if !selected {
            return (AiChange::Disable, None);
        }
        if !rotating {
            return (AiChange::CleanUp, None);
        }
    }
    (change, None)
}

async fn review(
    state: &AppState,
    cluster: &dyn Cluster,
    request: &AiBuilderRequest,
    lang: Lang,
) -> Result<Review, ApiError> {
    let current = read(cluster).await?;
    let settings = &current.settings;
    let removing = matches!(request, AiBuilderRequest::Remove);
    check_access(settings, removing, lang)?;
    let external = match request {
        AiBuilderRequest::Set {
            use_api_key: false, ..
        } => settings.external(),
        AiBuilderRequest::Set { .. } | AiBuilderRequest::Remove => None,
    };
    let credentials = projects(cluster, settings, external).await?;
    let wanted = match request {
        AiBuilderRequest::Set { projects, .. } => {
            if projects.iter().any(|name| !credentials.contains_key(name)) {
                return Err(invalid(
                    lang,
                    [
                        "Choose projects you can see.",
                        "請選擇你看得到的專案。",
                        "请选择你能查看的项目。",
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
            desired.as_ref(),
            rotating,
            &mut plan,
            &mut after,
        );
        plan.projects.push(AiProjectChange {
            project: project.clone(),
            change,
            problem,
        });
        let meta = credential.object.as_ref().ok().and_then(Option::as_ref);
        versions.push((&credential.uid, meta.map(|m| (&m.uid, &m.resource_version))));
    }
    let staged = plan.writes.len();
    plan.writes
        .extend(builder_write(current.builder.as_ref(), desired.as_ref()));
    plan.writes.extend(after);
    let version = current
        .builder
        .as_ref()
        .map(|b| (&b.metadata.uid, &b.metadata.resource_version));
    let bytes = serde_json::to_vec(&(&plan, version, versions, wanted))
        .map_err(|_error| Problem::new(Kind::Internal, AiIssue::WriteFailed.message(lang)))?;
    plan.id = hex::encode(Sha256::digest(bytes));
    Ok(Review {
        plan,
        staged,
        desired,
        credentials,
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
    /// What the write left behind.
    pub outcome: AiOutcome,
    /// Why the change failed.
    pub problem: Option<AiIssue>,
}

/// The outcome in one project.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AiOutcome {
    /// The key was saved but the switch was not confirmed.
    Staged,
    /// The new key is in use or unused keys were deleted.
    Updated,
    /// An unused key remains.
    OldKey,
    /// The project's key was kept because removal stopped.
    Kept,
    /// Still absent.
    StillOff,
    /// Removed.
    TurnedOff,
    /// Still present.
    StillOn,
    /// Could not confirm.
    Unknown,
}

async fn send(
    cluster: &dyn Cluster,
    write: &ClusterWrite,
    credential: Option<(&str, &str)>,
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
            (verb != "create").then_some(SECRET),
        );
        match cluster.review_access(&right).await {
            Ok(true) => {}
            Ok(false) => return Err(AiIssue::Forbidden),
            Err(_error) => return Err(AiIssue::CantRead),
        }
    }
    if let Some((slot, key)) = credential {
        let data = match &mut request.body {
            WriteBody::Create(body) => body.get_mut("stringData"),
            WriteBody::JsonPatch(ops) => ops
                .as_array_mut()
                .and_then(|ops| {
                    ops.iter_mut()
                        .find(|op| op.get("path").and_then(Value::as_str) == Some("/stringData"))
                })
                .and_then(|op| op.get_mut("value")),
            WriteBody::CreateAs { .. }
            | WriteBody::MergePatch(_)
            | WriteBody::Apply(_)
            | WriteBody::ApplyAs { .. }
            | WriteBody::EphemeralContainers(_)
            | WriteBody::Delete(_) => None,
        }
        .ok_or(AiIssue::WriteFailed)?;
        *data = json!({slot:key});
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
) -> Result<(), AiIssue> {
    if let Some(write) = write {
        match send(cluster, write, None).await {
            Ok(written) if desired.is_some() => {
                let model = written
                    .object
                    .as_ref()
                    .and_then(|o| o.pointer("/spec/agent/model"));
                if model == Some(&json!(desired)) {
                    return Ok(());
                }
            }
            Ok(_) | Err(AiIssue::Unknown) => {}
            Err(problem) => return Err(problem),
        }
    } else if desired.is_some() {
        return Ok(());
    }
    let current = read(cluster).await.map_err(|_error| AiIssue::Unknown)?;
    if current.settings.installed != Some(true) || current.settings.error.is_some() {
        return Err(AiIssue::Unknown);
    }
    match (desired, current.builder.as_ref()) {
        (None, None) => Ok(()),
        (None, Some(_)) => Err(AiIssue::RemovalPending),
        (Some(model), Some(builder)) if zeabur_builder::agent_model(builder) == Some(model) => {
            Ok(())
        }
        (Some(_), Some(_) | None) => Err(AiIssue::Unknown),
    }
}

async fn put_key(
    cluster: &dyn Cluster,
    write: &ClusterWrite,
    slot: &str,
    key: &str,
) -> Result<ObjectMeta, AiIssue> {
    let written = send(cluster, write, Some((slot, key))).await?;
    let meta: ObjectMeta = written
        .object
        .and_then(|mut o| serde_json::from_value(o.get_mut("metadata")?.take()).ok())
        .ok_or(AiIssue::Unknown)?;
    if !ours(&meta)
        || meta.uid.is_none()
        || meta.resource_version.is_none()
        || meta.deletion_timestamp.is_some()
        || !slots(&meta).contains(slot)
    {
        return Err(AiIssue::Unknown);
    }
    Ok(meta)
}

async fn finish_project(
    cluster: &dyn Cluster,
    write: &ClusterWrite,
    slot: Option<&str>,
) -> (AiOutcome, Option<AiIssue>) {
    let error = send(cluster, write, None).await.err();
    let deleting = matches!(write.write, Write::Delete { .. });
    if !deleting && error.is_none() {
        return (AiOutcome::Updated, None);
    }
    match one(
        cluster,
        &write.target.namespace,
        &ResourceRef::of::<Secret>(),
        SECRET,
    )
    .await
    {
        Ok(None) if deleting => (AiOutcome::TurnedOff, None),
        Ok(Some(meta)) if ours(&meta) => {
            let names = slots(&meta);
            let active = slot.is_some_and(|name| names.contains(name));
            if !deleting && active && names.iter().all(|name| Some(*name) == slot) {
                return (AiOutcome::Updated, None);
            }
            let outcome = if deleting && active {
                AiOutcome::StillOn
            } else {
                AiOutcome::OldKey
            };
            (outcome, Some(error.unwrap_or(AiIssue::Unknown)))
        }
        Ok(_) | Err(()) => (AiOutcome::Unknown, Some(error.unwrap_or(AiIssue::Unknown))),
    }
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
            "AI 建置設定維持原樣。請取消勾選這些專案，或解決問題後再試一次。",
            "AI 构建设置没有变化。请取消选择这些项目，或解决问题后重试。",
        ],
    );
    Err(Problem::new(Kind::Invalid, format!("{message} {}", problems.join(" "))).into())
}

async fn stage_keys(
    cluster: &dyn Cluster,
    before: &[ClusterWrite],
    slot: &str,
    key: &str,
    results: &mut BTreeMap<String, AiProjectResult>,
) -> Result<BTreeMap<String, ObjectMeta>, AiIssue> {
    let mut staged_meta = BTreeMap::new();
    let mut failed = false;
    for chunk in before.chunks(CONCURRENCY) {
        let writes = chunk.iter().map(|w| put_key(cluster, w, slot, key));
        for (write, result) in chunk.iter().zip(join_all(writes).await) {
            let name = &write.target.namespace;
            let row = results.get_mut(name).ok_or(AiIssue::StagingFailed)?;
            match result {
                Ok(meta) => {
                    staged_meta.insert(name.clone(), meta);
                    row.outcome = AiOutcome::Staged;
                }
                Err(problem) => {
                    failed = true;
                    row.problem = Some(problem);
                    if matches!(problem, AiIssue::Unknown | AiIssue::Changed) {
                        row.outcome = AiOutcome::Unknown;
                    }
                }
            }
        }
    }
    if failed {
        Err(AiIssue::StagingFailed)
    } else {
        Ok(staged_meta)
    }
}

async fn save(
    cluster: &dyn Cluster,
    review: Review,
    request: &AiBuilderRequest,
) -> AiBuilderApplied {
    let Review {
        plan,
        staged,
        desired,
        credentials,
    } = review;
    let slot = desired.as_ref().and_then(managed_slot);
    let (before, rest) = plan.writes.split_at(staged);
    let (builder, after) = match rest.split_first() {
        Some((first, after)) if first.target.namespace.is_empty() => (Some(first), after),
        Some(_) | None => (None, rest),
    };
    let mut results = BTreeMap::new();
    for row in plan.projects {
        let state = credentials.get(&row.project).map(|c| c.state);
        let outcome = match state {
            Some(AiState::On) => AiOutcome::StillOn,
            Some(AiState::Off | AiState::NotSetUp) => AiOutcome::StillOff,
            Some(AiState::Unknown) | None => AiOutcome::Unknown,
        };
        results.insert(
            row.project.clone(),
            AiProjectResult {
                project: row.project,
                outcome,
                problem: row.problem,
            },
        );
    }
    let staged_meta = match (slot, request) {
        (Some(slot), AiBuilderRequest::Set { key: Some(key), .. }) => {
            stage_keys(cluster, before, slot, key, &mut results).await
        }
        (None, AiBuilderRequest::Set { key: Some(_), .. }) => Err(AiIssue::StagingFailed),
        (_, AiBuilderRequest::Set { key: None, .. } | AiBuilderRequest::Remove) => {
            Ok(BTreeMap::new())
        }
    };
    let builder_problem = match &staged_meta {
        Ok(_) => switch(cluster, builder, desired.as_ref()).await.err(),
        Err(issue) => Some(*issue),
    };
    if let (None, Ok(staged_meta)) = (builder_problem, staged_meta) {
        for name in staged_meta.keys() {
            if let Some(row) = results.get_mut(name) {
                row.outcome = AiOutcome::Updated;
            }
        }
        for chunk in after.chunks(CONCURRENCY) {
            let jobs = chunk.iter().map(|write| async {
                let name = &write.target.namespace;
                let updated = staged_meta
                    .get(name)
                    .and_then(|meta| cleanup(name, meta, slot));
                let write = updated.as_ref().unwrap_or(write);
                (name, finish_project(cluster, write, slot).await)
            });
            for (name, result) in join_all(jobs).await {
                if let Some(row) = results.get_mut(name) {
                    (row.outcome, row.problem) = result;
                }
            }
        }
    } else if desired.is_none() {
        for row in results.values_mut() {
            if credentials
                .get(&row.project)
                .is_some_and(|c| matches!(c.object, Ok(Some(_))))
            {
                row.outcome = AiOutcome::Kept;
            }
        }
    }
    AiBuilderApplied {
        builder_problem,
        projects: results.into_values().collect(),
    }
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
    Ok(Json(save(cluster, review, &input.request).await))
}
