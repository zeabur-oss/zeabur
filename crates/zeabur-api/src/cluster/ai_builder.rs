//! The cluster's AI builder. Only Secret metadata is read, even during a rotation.
//! Apply recomputes the review as the caller. Only the outgoing write gets the key.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "ClusterBuilder spans two CRD versions and the plan carries JSON patches"
)]

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use axum::http::HeaderMap;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_SERVICE, never_a_project};
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::{Secret, ServiceAccount};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, DynamicObject, ResourceRef};
use zeabur_model::adapters::images::repository;
use zeabur_model::adapters::provenance::detect_tool;
use zeabur_model::{ObjectReference, Tool};
use zeabur_modules::Reading;
use zeabur_modules::zeabur_builder::{
    self, AGENT, AgentBuilder, AgentCredential, BUILDS, CLUSTER_BUILDERS,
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
    /// The required Secret or ServiceAccount exists.
    On,
    /// The required Secret or ServiceAccount is absent.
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
    builder: Option<DynamicObject>,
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

#[expect(clippy::large_enum_variant, reason = "one per project for one request")]
enum ProjectCredential {
    ZeaburSecret(Result<Option<ObjectMeta>, ()>),
    External(AiState),
}

impl ProjectCredential {
    fn from_metadata(
        external: Option<&AgentCredential>,
        object: Result<Option<ObjectMeta>, ()>,
    ) -> Self {
        match external {
            Some(_) => Self::External(presence(&object)),
            None => Self::ZeaburSecret(object),
        }
    }

    fn state(&self, settings: &AiBuilderSettings) -> AiState {
        if settings.error.is_some() {
            return AiState::Unknown;
        }
        if settings.agent.is_none() {
            return AiState::NotSetUp;
        }
        match self {
            Self::ZeaburSecret(secret) => presence(secret),
            Self::External(state) => *state,
        }
    }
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
    let (installed, error, builder) = match modules::read_in(cluster, &CLUSTER_BUILDERS, None)
        .await
        .map_err(|e| read_problem(e, "AI builder", CLUSTER_BUILDERS.resource().listed_in(None)))?
    {
        Reading::Objects(items) => (
            Some(true),
            None,
            items
                .into_iter()
                .find(|o| o.metadata.name.as_deref() == Some(AGENT)),
        ),
        Reading::NotInstalled(_) => (Some(false), None, None),
        Reading::Refused(status) => (
            cluster
                .serves(&CLUSTER_BUILDERS.resource().api_version())
                .await
                .ok()
                .flatten(),
            Some(status),
            None,
        ),
    };
    let managed_by = builder.as_ref().and_then(|o| detect_tool(&o.metadata));
    let agent = builder
        .as_ref()
        .filter(|o| zeabur_builder::is_agent(o))
        .map(zeabur_builder::read_agent)
        .transpose()
        .map_err(|e| read_problem(e, "AI builder", CLUSTER_BUILDERS.resource().listed_in(None)))?;
    let model = builder
        .as_ref()
        .and_then(|o| o.data.pointer("/spec/agent/model"));
    let base_url = model
        .and_then(|m| m.get("baseUrl")?.as_str())
        .map(str::to_owned);
    let sign_in = model
        .and_then(|m| m.pointer("/auth/type")?.as_str())
        .map(str::to_owned);
    let editable = installed == Some(true)
        && error.is_none()
        && managed_by.is_none()
        && (builder.is_none() || agent.is_some());
    let verb = if builder.is_some() { "patch" } else { "create" };
    let can_change = editable && allowed(cluster, builder_right(verb)).await;
    let can_remove = editable && allowed(cluster, builder_right("delete")).await;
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

async fn visible(cluster: &dyn Cluster, project: Option<&str>) -> bool {
    allowed(cluster, Denied::new("list", "", "pods", project, None)).await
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

const fn presence(object: &Result<Option<ObjectMeta>, ()>) -> AiState {
    match object {
        Ok(Some(_)) => AiState::On,
        Ok(None) => AiState::Off,
        Err(()) => AiState::Unknown,
    }
}

async fn projects(
    cluster: &dyn Cluster,
    external: Option<&AgentCredential>,
) -> Result<BTreeMap<String, ProjectCredential>, ApiError> {
    let mut projects = BTreeMap::new();
    let (resource, required_name) = required(external);
    let names = backup_projects::live_projects(backup_projects::namespaces(cluster).await?);
    let all = visible(cluster, None).await;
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
        let rows = chunk.iter().cloned().map(|(name, _)| {
            let wide = &wide;
            let resource = &resource;
            async move {
                if never_a_project(&name) || (!all && !visible(cluster, Some(&name)).await) {
                    return None;
                }
                let object = match wide {
                    Some(items) => Ok(items.get(&name).cloned()),
                    None => one(cluster, &name, resource, required_name).await,
                };
                Some((name, ProjectCredential::from_metadata(external, object)))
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
        for (project, credential) in projects(cluster, settings.external()).await? {
            settings.projects.push(AiProject {
                origin: ObjectReference::complete("v1", "Namespace", None, &project),
                project,
                state: credential.state(&settings),
            });
        }
    }
    Ok(Json(settings))
}

#[utoipa::path(get, path = "/api/v1/projects/{project}/ai-builder", tag = "projects",
    operation_id = "getProjectAiBuilder", params(("project" = crate::rules::ProjectName, Path, description = "The project name")),
    responses((status = 200, body = ProjectAiBuilder), Problems<403>))]
pub(crate) async fn project(
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<Json<ProjectAiBuilder>, ApiError> {
    let cluster = cluster.as_ref();
    let settings = read(cluster).await?.settings;
    let external = settings.external();
    let (resource, required_name) = required(external);
    let object = one(cluster, &name, &resource, required_name).await;
    let credential = ProjectCredential::from_metadata(external, object);
    let state = credential.state(&settings);
    let missing = (state == AiState::Off).then_some(match external {
        Some(AgentCredential::ServiceAccount { .. }) => MissingCredential::ServiceAccount,
        _ => MissingCredential::Secret,
    });
    let can_enable = settings.can_change
        && external.is_none()
        && !never_a_project(&name)
        && visible(cluster, Some(&name)).await
        && cluster.namespaces().await.is_ok_and(|namespaces| {
            backup_projects::live_projects(namespaces)
                .iter()
                .any(|(project, _)| project == &name)
        })
        && match credential {
            ProjectCredential::ZeaburSecret(Ok(None)) => {
                allowed(
                    cluster,
                    Denied::new("create", "", "secrets", Some(&name), None),
                )
                .await
            }
            ProjectCredential::ZeaburSecret(Ok(Some(meta))) if ours(&meta) => {
                allowed(
                    cluster,
                    Denied::new("patch", "", "secrets", Some(&name), Some(SECRET)),
                )
                .await
            }
            ProjectCredential::ZeaburSecret(_) | ProjectCredential::External(_) => false,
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
    /// Digest of the public review and current builder version.
    pub id: String,
    /// The reviewed writes, in order.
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
    /// The write failed.
    WriteFailed,
    /// Could not confirm.
    Unknown,
}

impl AiIssue {
    /// A safe explanation for the caller.
    #[must_use]
    pub fn message(self, lang: Lang) -> &'static str {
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

#[expect(clippy::too_many_lines, reason = "one review, read top to bottom")]
fn builder_write(
    current: &Current,
    credentials: &BTreeMap<String, ProjectCredential>,
    request: &AiBuilderRequest,
    lang: Lang,
) -> Result<(Option<ClusterWrite>, Option<String>), ApiError> {
    let target = WriteTarget::of(&CLUSTER_BUILDERS.resource(), "", AGENT);
    let existing = current.builder.as_ref();
    let AiBuilderRequest::Set {
        provider,
        model,
        base_url,
        key,
        projects,
        use_api_key,
    } = request
    else {
        return Ok((
            existing.map(|o| {
                ClusterWrite::delete(
                    target,
                    o.metadata.uid.clone(),
                    o.metadata.resource_version.clone(),
                )
            }),
            None,
        ));
    };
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
    let before = existing.map(|o| {
        let model = o.data.pointer("/spec/agent/model");
        model
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    });
    let text = |field: &str| before.as_ref()?.get(field)?.as_str();
    let changed =
        before.is_some() && (text("provider") != Some(provider) || text("baseUrl") != address);
    let external = current.settings.external().is_some();
    let keep = external && !use_api_key;
    let adding = projects.iter().any(|name| {
        matches!(
            credentials.get(name),
            Some(
                ProjectCredential::ZeaburSecret(Ok(None))
                    | ProjectCredential::External(AiState::Off)
            )
        )
    });
    if keep
        && (key.is_some()
            || adding
            || (changed && current.settings.sign_in.as_deref() == Some("apiKey")))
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
    if !keep
        && key.is_none()
        && (changed || adding || ((existing.is_none() || external) && !projects.is_empty()))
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

    // A failed rotation must never send a previous provider's key to the new address.
    let slot = if !changed
        && !external
        && let Some(before) = &before
    {
        let auth = before.get("auth").and_then(|a| a.pointer("/apiKey/key"));
        auth.and_then(Value::as_str).unwrap_or_default().to_owned()
    } else {
        format!(
            "api-{}",
            hex::encode(Sha256::digest(format!(
                "{provider}\n{}",
                address.unwrap_or_default()
            )))
        )
    };
    let mut desired = Map::from_iter([
        ("provider".to_owned(), json!(provider)),
        ("model".to_owned(), json!(model)),
    ]);
    if let Some(url) = address {
        desired.insert("baseUrl".to_owned(), json!(url));
    }
    if !keep {
        let auth = json!({"type":"apiKey","apiKey":{"name":SECRET,"key":slot}});
        desired.insert("auth".to_owned(), auth);
    }
    let write = if let (Some(o), Some(mut shown)) = (existing, before) {
        let mut ops = Vec::new();
        for field in ["provider", "model", "baseUrl", "auth"] {
            let value = desired.get(field);
            if field == "auth" && keep || shown.get(field) == value {
                continue;
            }
            let path = format!("/spec/agent/model/{field}");
            ops.push(value.map_or_else(
                || json!({"op":"remove","path":path}),
                |value| json!({"op":"add","path":path,"value":value}),
            ));
        }
        shown.retain(|field, _| ["provider", "model", "baseUrl", "auth"].contains(&field.as_str()));
        // Another way to sign in is shown by its type only.
        if external && let Some(auth) = shown.get_mut("auth") {
            *auth = json!({"type":auth.get("type")});
        }
        if keep && let Some(auth) = shown.get("auth") {
            desired.insert("auth".to_owned(), auth.clone());
        }
        let (shown, desired) = (Value::Object(shown), Value::Object(desired));
        (!ops.is_empty()).then(|| {
            ClusterWrite::new(
                target,
                patch(&o.metadata, ops),
                Some(&shown),
                Some(&desired),
            )
        })
    } else {
        let body = json!({"apiVersion":target.api_version,"kind":target.kind,"metadata":{"name":AGENT},
            "spec":{"type":AGENT,"frontend":{"type":"dockerfile.v0"},"agent":{"model":desired}}});
        Some(ClusterWrite::create(target, body.clone(), &body))
    };
    Ok((write, key.as_ref().map(|_| slot)))
}

fn secret_write(project: &str, existing: Option<&ObjectMeta>, slot: Option<&str>) -> ClusterWrite {
    let target = WriteTarget::of(&ResourceRef::of::<Secret>(), project, SECRET);
    let Some(slot) = slot else {
        return ClusterWrite::delete(
            target,
            existing.and_then(|m| m.uid.clone()),
            existing.and_then(|m| m.resource_version.clone()),
        );
    };
    let shown = json!({"apiVersion":"v1","kind":"Secret","metadata":{"name":SECRET,"namespace":project,"labels":{LABEL:"true"}},
        "stringData":{slot:FILLED_AT_APPLY}});
    let write = match existing {
        None => Write::Create {
            body: shown.clone(),
        },
        Some(meta) => patch(
            meta,
            vec![
                json!({"op":"test","path":zeabur_plan::json::pointer(&["metadata", "labels", LABEL]),"value":"true"}),
                json!({"op":"add","path":"/data","value":{}}),
                json!({"op":"add","path":"/stringData","value":{slot:FILLED_AT_APPLY}}),
            ],
        ),
    };
    ClusterWrite::new(target, write, None, Some(&shown))
}

async fn affected(
    cluster: &dyn Cluster,
    project: &str,
    state: &AppState,
) -> Result<BTreeSet<String>, ()> {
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
    if !images.is_empty() {
        let objects = cluster
            .namespace_workloads(project)
            .await
            .map_err(|_error| ())?;
        let (snapshot, _) = crate::projects::snapshot(objects, (state.clock)());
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
    Ok(services)
}

#[expect(clippy::too_many_lines, reason = "one review, read top to bottom")]
async fn review(
    state: &AppState,
    cluster: &dyn Cluster,
    request: &AiBuilderRequest,
    lang: Lang,
) -> Result<(AiBuilderPlan, Option<String>), ApiError> {
    let current = read(cluster).await?;
    let settings = &current.settings;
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
    let removing = matches!(request, AiBuilderRequest::Remove);
    if (removing && !settings.can_remove) || (!removing && !settings.can_change) {
        return Err(Problem::new(Kind::Forbidden, AiIssue::Forbidden.message(lang)).into());
    }
    let external = match request {
        AiBuilderRequest::Set {
            use_api_key: false, ..
        } => settings.external(),
        AiBuilderRequest::Set { .. } | AiBuilderRequest::Remove => None,
    };
    let credentials = projects(cluster, external).await?;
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
    let (mut builder, slot) = builder_write(&current, &credentials, request, lang)?;
    let mut plan = AiBuilderPlan {
        id: String::new(),
        writes: Vec::new(),
        projects: Vec::new(),
        services: BTreeMap::new(),
        unread_projects: Vec::new(),
    };
    if removing {
        plan.writes.extend(builder.take());
        let names: Vec<_> = credentials.keys().collect();
        for chunk in names.chunks(CONCURRENCY) {
            let users = chunk
                .iter()
                .map(|&project| async move { (project, affected(cluster, project, state).await) });
            for (project, services) in join_all(users).await {
                match services {
                    Ok(names) if !names.is_empty() => {
                        plan.services.insert(project.clone(), names);
                    }
                    Err(()) => plan.unread_projects.push(project.clone()),
                    Ok(_) => {}
                }
            }
        }
    }
    for (project, credential) in credentials {
        let on = wanted.is_some_and(|names| names.contains(&project));
        let (change, existing) = match credential {
            ProjectCredential::External(AiState::On) => (AiChange::KeepOn, None),
            ProjectCredential::External(AiState::Off) => (AiChange::KeepOff, None),
            ProjectCredential::External(_) | ProjectCredential::ZeaburSecret(Err(())) => {
                (AiChange::Unknown, None)
            }
            ProjectCredential::ZeaburSecret(Ok(secret)) => {
                let change = match (&secret, on) {
                    (Some(_), false) => AiChange::Disable,
                    (None, true) => AiChange::Enable,
                    (Some(_), true) if slot.is_some() => AiChange::Replace,
                    (Some(_), true) => AiChange::KeepOn,
                    (None, false) => AiChange::KeepOff,
                };
                (change, secret)
            }
        };
        let problem = if matches!(change, AiChange::Unknown) {
            Some(AiIssue::CantRead)
        } else if existing.as_ref().is_some_and(|meta| !ours(meta)) {
            Some(AiIssue::ForeignSecret)
        } else {
            if matches!(
                change,
                AiChange::Enable | AiChange::Replace | AiChange::Disable
            ) {
                plan.writes.push(secret_write(
                    &project,
                    existing.as_ref(),
                    if on { slot.as_deref() } else { None },
                ));
            }
            None
        };
        plan.projects.push(AiProjectChange {
            project,
            change,
            problem,
        });
    }
    plan.writes.extend(builder);
    let version = current
        .builder
        .as_ref()
        .and_then(|b| b.metadata.resource_version.as_ref());
    let bytes = serde_json::to_vec(&(&plan, version))
        .map_err(|_error| Problem::new(Kind::Internal, AiIssue::WriteFailed.message(lang)))?;
    plan.id = hex::encode(Sha256::digest(bytes));
    Ok((plan, slot))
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
    let (plan, _) = review(&state, cluster.as_ref(), &request, lang).await?;
    Ok(Json(plan))
}

/// Independent results of the writes.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiBuilderApplied {
    /// Why saving the builder failed.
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
    /// The key was written.
    Updated,
    /// The previous key remains.
    OldKey,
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
) -> Result<(), AiIssue> {
    use zeabur_kube::WriteBody;
    let mut request = zeabur_apply::request(&write.target.object(), &write.write);
    if write.target.kind == "Secret" && !matches!(request.body, WriteBody::Delete(_)) {
        let (slot, key) = credential.ok_or(AiIssue::WriteFailed)?;
        let data = match &mut request.body {
            WriteBody::Create(body) => body.get_mut("stringData"),
            WriteBody::JsonPatch(ops) => ops
                .as_array_mut()
                .and_then(|ops| {
                    ops.iter_mut()
                        .find(|op| op["op"] == "add" && op["path"] == "/stringData")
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
    cluster
        .write(&request)
        .await
        .map(|_| ())
        .map_err(|e| match e.code() {
            Some(403) => AiIssue::Forbidden,
            Some(404 | 409) => AiIssue::Changed,
            Some(422) => AiIssue::InvalidSettings,
            Some(400..=499) => AiIssue::WriteFailed,
            _ => AiIssue::Unknown,
        })
}

fn same_version(write: &Write, meta: &ObjectMeta) -> bool {
    matches!(write, Write::Patch { uid, operations }
        if Some(uid) == meta.uid.as_ref() && meta.resource_version.is_some()
        && operations.first().and_then(|op| op["value"].as_str()) == meta.resource_version.as_deref())
}

async fn save_project(
    cluster: &dyn Cluster,
    row: AiProjectChange,
    write: Option<&ClusterWrite>,
    credential: Option<(&str, &str)>,
) -> AiProjectResult {
    let project = row.project;
    let Some(write) = write else {
        let outcome = match row.change {
            AiChange::Unknown => AiOutcome::Unknown,
            AiChange::KeepOff | AiChange::Enable => AiOutcome::StillOff,
            AiChange::KeepOn | AiChange::Disable | AiChange::Replace => AiOutcome::StillOn,
        };
        return AiProjectResult {
            project,
            outcome,
            problem: row.problem,
        };
    };
    let verb = match row.change {
        AiChange::Enable => "create",
        AiChange::Disable => "delete",
        AiChange::Replace | AiChange::KeepOn | AiChange::KeepOff | AiChange::Unknown => "patch",
    };
    let right = Denied::new(
        verb,
        "",
        "secrets",
        Some(&project),
        (verb != "create").then_some(SECRET),
    );
    let mut problem = if allowed(cluster, right).await {
        send(cluster, write, credential).await.err()
    } else {
        Some(AiIssue::Forbidden)
    };
    // A timeout can follow a successful write. A delete can leave a finalizer.
    let outcome = if problem.is_none() && !matches!(row.change, AiChange::Disable) {
        AiOutcome::Updated
    } else {
        match (
            one(cluster, &project, &ResourceRef::of::<Secret>(), SECRET).await,
            row.change,
        ) {
            (Ok(None), AiChange::Disable) => AiOutcome::TurnedOff,
            (Ok(None), _) => AiOutcome::StillOff,
            (Ok(Some(_)), AiChange::Disable) => AiOutcome::StillOn,
            (Ok(Some(meta)), AiChange::Replace) if same_version(&write.write, &meta) => {
                AiOutcome::OldKey
            }
            _ => AiOutcome::Unknown,
        }
    };
    if matches!(outcome, AiOutcome::StillOn | AiOutcome::Unknown) {
        problem.get_or_insert(AiIssue::Unknown);
    }
    AiProjectResult {
        project,
        outcome,
        problem,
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
    let (plan, slot) = review(&state, cluster, &input.request, lang).await?;
    if plan.id != input.plan_id {
        return Err(Problem::new(Kind::Changed, AiIssue::Changed.message(lang)).into());
    }
    let mut builder_problem = None;
    let credential = match &input.request {
        AiBuilderRequest::Set { key: Some(key), .. } => slot.as_deref().map(|s| (s, key.as_str())),
        AiBuilderRequest::Set { .. } | AiBuilderRequest::Remove => None,
    };
    let mut writes: BTreeMap<_, _> = plan
        .writes
        .iter()
        .map(|w| (w.target.namespace.as_str(), w))
        .collect();
    let builder = writes.remove("");
    let removing = matches!(input.request, AiBuilderRequest::Remove);
    if removing && let Some(write) = builder {
        builder_problem = send(cluster, write, None).await.err();
    }
    let mut projects = Vec::new();
    let mut rows = plan.projects.into_iter();
    while !rows.as_slice().is_empty() {
        let batch = rows.by_ref().take(CONCURRENCY).map(|row| {
            let write = writes.get(row.project.as_str()).copied();
            save_project(cluster, row, write, credential)
        });
        projects.extend(join_all(batch).await);
    }
    if !removing && let Some(write) = builder {
        builder_problem = send(cluster, write, None).await.err();
    }
    Ok(Json(AiBuilderApplied {
        builder_problem,
        projects,
    }))
}
