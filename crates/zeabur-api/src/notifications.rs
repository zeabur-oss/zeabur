//! Notifications: the channels a project, or the cluster, sends alerts to, and the plans that add,
//! change, test and remove them (see [`zeabur_modules::alertmanager`]).
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/projects/{p}/notifications` | the project's channels and the events they receive, or that alerting is not installed |
//! | `POST /api/v1/projects/{p}/notifications/plan` | what adding, changing, testing or removing a channel writes; writes nothing |
//! | `POST /api/v1/projects/{p}/notifications/apply` | writes those writes, as the plan returned them |
//! | `GET /api/v1/cluster/notifications` | the same for the cluster's channels, in `observability` |
//! | `POST /api/v1/cluster/notifications/plan` | the same |
//! | `POST /api/v1/cluster/notifications/apply` | the same |
//!
//! Everything is read and written as the person; RBAC on `vmalertmanagerconfigs`, Secrets and
//! Jobs in the namespace decides. A channel is a `VMAlertmanagerConfig` and a Secret. A test is a
//! Job the alert rules see, so Zeabur never calls Alertmanager and needs no rights of its own.
//!
//! The plan returns its writes and the apply sends them back (see [`crate::writes`]): each patch
//! tests the `resourceVersion` the plan read, so kube-apiserver refuses a write to an object that
//! changed since. The apply refuses a write outside the namespace or the kinds a channel is made
//! of. A plan's YAML never holds a secret.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::State;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_catalog::zeabur;
use zeabur_catalog_engine as engine;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterExt as _, DynamicObject, ResourceRef};
use zeabur_model::AccessReview;
use zeabur_modules::alertmanager::{
    self as am, AlertmanagerChannel, AlertmanagerChannelSettings, AlertmanagerEvent,
    ChannelsVerdict, VmAlertmanagerConfig,
};
use zeabur_plan::Write;

use crate::error::{ApiError, Problems, get_read, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::writes::{ClusterWrite, WriteTarget};

/// The component Zeabur writes its alert rules with.
const RULES_COMPONENT: &str = "victoria-metrics";

/// What a plan's YAML shows for a secret.
const HIDDEN: &str = "(hidden)";

/// The channels of a project or of the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Notifications {
    /// Why the channels could not be read: `404 NotFound` when the operator's API is not served,
    /// the refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The catalogue component that installs the operator.
    pub component: Option<zeabur_catalog::ComponentRef>,
    /// The namespace the channels are in.
    pub namespace: String,
    /// The events a channel here can receive.
    pub events: Vec<AlertmanagerEvent>,
    /// The channels, Zeabur's first, by name.
    pub channels: Vec<AlertmanagerChannel>,
    /// Whether alerts reach anyone.
    pub verdict: ChannelsVerdict,
    /// Whether Zeabur's alert rules are installed as this Zeabur writes them; for the cluster
    /// only, absent when they could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<RulesState>,
    /// Whether the person may add, change and remove channels.
    pub can_change: AccessReview,
    /// Whether the person may send a test.
    pub can_test: AccessReview,
    /// What could not be read: a refusal, or a channel that does not read as a
    /// `VMAlertmanagerConfig`, so it is not in `channels`.
    pub errors: Vec<Status>,
}

/// Zeabur's alert rules on the cluster, which it writes with VictoriaMetrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RulesState {
    /// As this Zeabur writes them.
    Current,
    /// Written by another Zeabur version, or changed since.
    Outdated,
    /// Not on the cluster: channels receive only alerts of other rules.
    Missing,
}

/// What to plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum NotificationsPlanRequest {
    /// Add a channel.
    Add {
        /// Its name.
        #[schema(max_length = 30, pattern = "^[a-z]([-a-z0-9]*[a-z0-9])?$")]
        name: String,
        /// The events it receives.
        events: Vec<AlertmanagerEvent>,
        /// Where it sends, secrets included.
        settings: AlertmanagerChannelSettings,
    },
    /// Change where a channel sends and which events it receives. A setting kept in the Secret
    /// (a URL, token, password, ntfy server or topic) left empty keeps its value; the kind stays.
    Edit {
        /// The channel.
        name: String,
        /// The events it receives after the change.
        events: Vec<AlertmanagerEvent>,
        /// Its settings after the change.
        settings: AlertmanagerChannelSettings,
    },
    /// Change which events a channel receives.
    Events {
        /// The channel.
        name: String,
        /// The events it receives after the change.
        events: Vec<AlertmanagerEvent>,
    },
    /// Remove a channel and its Secret.
    Remove {
        /// The channel.
        name: String,
    },
    /// Send a test to a channel.
    Test {
        /// The channel.
        name: String,
    },
    /// Write Zeabur's alert rules as this Zeabur has them; for the cluster only.
    Rules,
}

impl NotificationsPlanRequest {
    fn name(&self) -> &str {
        match self {
            Self::Add { name, .. }
            | Self::Edit { name, .. }
            | Self::Events { name, .. }
            | Self::Remove { name }
            | Self::Test { name } => name,
            Self::Rules => "",
        }
    }
}

/// A plan.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct NotificationsPlan {
    /// The writes, in order; empty when nothing changes. Send them to `apply` unchanged.
    pub writes: Vec<ClusterWrite>,
}

/// A plan to carry out.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NotificationsApply {
    /// The request the plan was made from.
    pub request: NotificationsPlanRequest,
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// What an apply wrote.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct NotificationsApplied {
    /// The objects written, `Kind/name`.
    pub written: Vec<String>,
}

/// Whose channels: a project's or the cluster's, which receive different events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Project,
    Cluster,
}

impl Scope {
    const fn events(self) -> &'static [AlertmanagerEvent] {
        match self {
            Self::Project => &AlertmanagerEvent::PROJECT,
            Self::Cluster => &AlertmanagerEvent::CLUSTER,
        }
    }
}

fn secrets() -> ResourceRef {
    ResourceRef::new("", "v1", "secrets", "Secret")
}

fn not_installed() -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        "Alerting is not installed in the cluster, so there are no notification channels.",
    ))
}

fn invalid(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

fn exists(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::AlreadyExists, detail))
}

async fn permission(
    cluster: &dyn Cluster,
    group: &str,
    resource: &str,
    namespace: &str,
) -> AccessReview {
    AccessReview::from(
        cluster
            .review_access(&Denied::new(
                "create",
                group,
                resource,
                Some(namespace),
                None,
            ))
            .await,
    )
}

async fn configs(
    cluster: &dyn Cluster,
    namespace: &str,
) -> Result<Option<Vec<VmAlertmanagerConfig>>, ApiError> {
    cluster
        .list_objects(&am::CONFIGS.resource(), Some(namespace))
        .await
        .map(|found| {
            found.map(|objects| {
                objects
                    .into_iter()
                    .filter_map(|o| am::read(o).ok())
                    .collect()
            })
        })
        .map_err(|e| {
            read_problem(
                e,
                &format!("notification channels in {namespace}"),
                list_read(am::CONFIGS.group, am::CONFIGS.resource, Some(namespace)),
            )
        })
}

async fn answer(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    namespace: &str,
    scope: Scope,
) -> Result<Notifications, ApiError> {
    let mut unreadable = Vec::new();
    let mut out = Notifications {
        error: None,
        component: crate::cluster::modules::component(catalogue, &am::MODULE),
        namespace: namespace.to_owned(),
        events: scope.events().to_vec(),
        channels: Vec::new(),
        verdict: ChannelsVerdict::of(&[], 0),
        rules: None,
        can_change: AccessReview::default(),
        can_test: AccessReview::default(),
        errors: Vec::new(),
    };
    let objects = match crate::cluster::modules::read_in(cluster, &am::CONFIGS, Some(namespace))
        .await
        .map_err(|e| ApiError::from(e.into_problem(&am::CONFIGS.resource().key())))?
    {
        zeabur_modules::Reading::Objects(objects) => objects,
        zeabur_modules::Reading::NotInstalled(absent) => {
            out.error = Some(absent);
            return Ok(out);
        }
        zeabur_modules::Reading::Refused(refusal) => {
            out.error = Some(refusal.clone());
            unreadable.push(refusal);
            out.errors = unreadable;
            return Ok(out);
        }
    };
    let mut channels = Vec::new();
    let mut unread = Vec::new();
    for object in objects {
        let name = object.metadata.name.clone().unwrap_or_default();
        match am::read(object) {
            Ok(config) => channels.push(am::channel(&config)),
            Err(error) => unread.push(Status::invalid_field(
                am::VERSION,
                "VMAlertmanagerConfig",
                &name,
                "",
                &error.error,
            )),
        }
    }
    channels.sort_by(|a, b| (!a.managed, &a.name).cmp(&(!b.managed, &b.name)));
    out.verdict = ChannelsVerdict::of(&channels, unread.len());
    unreadable.extend(unread);
    out.channels = channels;
    if scope == Scope::Cluster {
        out.rules = cluster
            .find_object(&am::RULES.resource(), Some(namespace), am::RULES_NAME)
            .await
            .ok()
            .map(|rules| rules_state(rules.as_ref()))
            .transpose()?;
    }
    let configs = permission(cluster, am::CONFIGS.group, am::CONFIGS.resource, namespace).await;
    let secrets = permission(cluster, "", "secrets", namespace).await;
    out.can_change = configs.and(secrets);
    out.can_test = permission(cluster, "batch", "jobs", namespace).await;
    out.errors = unreadable;
    Ok(out)
}

/// Whether an alert reaches anyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NoticeState {
    /// An active channel receives it.
    Told,
    /// No active channel receives it.
    Nobody,
    /// The channels or the alert rules could not be read, or a channel Zeabur did not make may
    /// receive it.
    #[default]
    Unknown,
}

/// Whether an alert reaches anyone, and through which channels.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, ToSchema)]
#[schema(as = NoticeReach)]
pub struct Notice {
    /// Whether it reaches anyone.
    pub state: NoticeState,
    /// The active channels that receive it.
    pub channels: Vec<String>,
}

impl Notice {
    /// Whether one of `channels` receives `event`, given whether the rules that raise it are on
    /// the cluster. `unread`: some channel could not be read.
    fn of(
        channels: &[AlertmanagerChannel],
        event: AlertmanagerEvent,
        rules: Option<bool>,
        unread: bool,
    ) -> Self {
        let active = || {
            channels
                .iter()
                .filter(|c| c.status == am::AlertmanagerChannelStatus::Active)
        };
        let told: Vec<String> = active()
            .filter(|c| c.events.contains(&event))
            .map(|c| c.name.clone())
            .collect();
        let state = match rules {
            Some(false) => NoticeState::Nobody,
            Some(true) if !told.is_empty() => NoticeState::Told,
            Some(true) if !unread && active().all(|c| c.managed) => NoticeState::Nobody,
            _ => NoticeState::Unknown,
        };
        Self {
            channels: if state == NoticeState::Told {
                told
            } else {
                Vec::new()
            },
            state,
        }
    }
}

/// Whether a channel of the cluster receives `event`, read as the person. A read that fails
/// leaves it unknown.
pub(crate) async fn cluster_notice(cluster: &dyn Cluster, event: AlertmanagerEvent) -> Notice {
    let namespace = Some(am::CLUSTER_NAMESPACE);
    let objects = match crate::cluster::modules::read_in(cluster, &am::CONFIGS, namespace).await {
        Ok(zeabur_modules::Reading::Objects(objects)) => objects,
        Ok(zeabur_modules::Reading::NotInstalled(_)) => {
            return Notice::of(&[], event, Some(false), false);
        }
        Ok(zeabur_modules::Reading::Refused(_)) | Err(_) => return Notice::default(),
    };
    let total = objects.len();
    let channels: Vec<AlertmanagerChannel> = objects
        .into_iter()
        .filter_map(|object| am::read(object).ok())
        .map(|config| am::channel(&config))
        .collect();
    let rules = cluster
        .find_object(&am::RULES.resource(), namespace, am::RULES_NAME)
        .await
        .ok()
        .map(|rules| rules.is_some());
    Notice::of(&channels, event, rules, channels.len() < total)
}

/// The channels of a project, the events each receives and whether Alertmanager took it. Read
/// as the person; the operator's API not served is `state: not-installed`. Secrets are never
/// read.
#[utoipa::path(get, path = "/api/v1/projects/{project}/notifications", tag = "projects",
    operation_id = "getProjectNotifications",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = Notifications), Problems<401>))]
pub(crate) async fn project_get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<Notifications>, ApiError> {
    answer(
        cluster.as_ref(),
        &crate::cluster::catalog::current(&state).await.components,
        &project,
        Scope::Project,
    )
    .await
    .map(Json)
}

/// The read of `GET /cluster/notifications` that decides whether the page opens.
fn cluster_reads() -> Vec<Denied> {
    vec![list_read(
        am::CONFIGS.group,
        am::CONFIGS.resource,
        Some(am::CLUSTER_NAMESPACE),
    )]
}

/// Whether the person may open Notifications: see [`crate::head`].
#[utoipa::path(head, path = "/api/v1/cluster/notifications", tag = "cluster",
    operation_id = "checkClusterNotifications", responses((status = 200, description = "The person may open the page."), (status = 403, description = "None of its reads is allowed."), (status = 503, description = "Whether it is allowed could not be checked.")))]
pub(crate) async fn cluster_head(Person(cluster): Person) -> axum::http::StatusCode {
    crate::head::status(cluster.as_ref(), &cluster_reads()).await
}

/// The cluster's channels, in `observability`, and whether Zeabur's alert rules are installed.
#[utoipa::path(get, path = "/api/v1/cluster/notifications", tag = "cluster",
    operation_id = "getClusterNotifications",
    responses((status = 200, body = Notifications), Problems<401>))]
pub(crate) async fn cluster_get(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<Notifications>, ApiError> {
    crate::head::require(
        cluster.as_ref(),
        &cluster_reads(),
        "the cluster's notifications",
    )
    .await?;
    answer(
        cluster.as_ref(),
        &crate::cluster::catalog::current(&state).await.components,
        am::CLUSTER_NAMESPACE,
        Scope::Cluster,
    )
    .await
    .map(Json)
}

/// Whether `found`, the rule set on the cluster, holds what this Zeabur writes, as the
/// VictoriaMetrics component's plan judges it with [`engine::plan::holds`].
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn rules_state(found: Option<&DynamicObject>) -> Result<RulesState, ApiError> {
    let Some(found) = found else {
        return Ok(RulesState::Missing);
    };
    Ok(if engine::plan::holds(&rules_object()?, found)? {
        RulesState::Current
    } else {
        RulesState::Outdated
    })
}

/// The rule set as this Zeabur writes it.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn rules_object() -> Result<DynamicObject, ApiError> {
    let objects = zeabur::objects(RULES_COMPONENT)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e)))?;
    let rules = objects
        .iter()
        .find(|o| o.types.as_ref().is_some_and(|t| t.kind == am::RULES.kind))
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::Internal,
                "This Zeabur build has no alert rules.",
            ))
        })?;
    Ok(rules.clone())
}

/// Writes the rule set again; refused for a project's notifications. The `VMRule` on the cluster
/// is only shown, as the raw object it is.
async fn rules_writes(
    cluster: &dyn Cluster,
    namespace: &str,
    scope: Scope,
) -> Result<Vec<ClusterWrite>, ApiError> {
    if scope != Scope::Cluster {
        return Err(invalid(
            "Zeabur's alert rules are the cluster's, not a project's.".to_owned(),
        ));
    }
    let before = cluster
        .find_object(&am::RULES.resource(), Some(namespace), am::RULES_NAME)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("VMRule {} in {namespace}", am::RULES_NAME),
                get_read(
                    am::RULES.group,
                    am::RULES.resource,
                    Some(namespace),
                    am::RULES_NAME,
                ),
            )
        })?;
    let after = value(&rules_object()?)?;
    Ok(vec![ClusterWrite::new(
        WriteTarget::of(&am::RULES.resource(), namespace, am::RULES_NAME),
        before.as_ref().map_or_else(
            || Write::Create {
                body: after.clone(),
            },
            |before| Write::Apply {
                uid: before.metadata.uid.clone(),
                body: after.clone(),
                field_manager: zeabur_plan::FieldManager::Zeabur,
                take: Vec::new(),
            },
        ),
        before.as_ref().map(value).transpose()?.as_ref(),
        Some(&after),
    )])
}

fn version(object: Option<&ObjectMeta>) -> String {
    object
        .and_then(|o| o.resource_version.clone())
        .unwrap_or_default()
}

/// A stored Secret as the plan reads it: its metadata and the names of its keys, never its values.
struct Stored {
    metadata: ObjectMeta,
    keys: BTreeSet<String>,
}

/// `secret` is a `DynamicObject` because a Secret read as the person has its values hidden, so it
/// does not read as a typed `Secret`.
#[expect(
    clippy::disallowed_types,
    reason = "a Secret read as the person has its values hidden, so it does not read as a `Secret`"
)]
fn stored(secret: DynamicObject) -> Stored {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Keys {
        data: BTreeMap<String, String>,
    }
    Stored {
        keys: Keys::deserialize(&secret.data)
            .unwrap_or_default()
            .data
            .into_keys()
            .collect(),
        metadata: secret.metadata,
    }
}

/// A typed object as the plan holds it: the raw `Value` the write sends and the plan shows.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn value(object: &impl Serialize) -> Result<Value, ApiError> {
    serde_json::to_value(object).map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("Zeabur could not read a notification channel: {e}"),
        ))
    })
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn delete(
    resource: &ResourceRef,
    namespace: &str,
    meta: &ObjectMeta,
    before: Option<&Value>,
) -> ClusterWrite {
    let mut write = ClusterWrite::delete(
        WriteTarget::of(
            resource,
            namespace,
            meta.name.as_deref().unwrap_or_default(),
        ),
        meta.uid.clone(),
        meta.resource_version.clone(),
    );
    write.before_yaml = before.and_then(crate::writes::yaml);
    write
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn create(
    resource: &ResourceRef,
    namespace: &str,
    name: &str,
    body: Value,
    shown: &Value,
) -> ClusterWrite {
    ClusterWrite::create(WriteTarget::of(resource, namespace, name), body, shown)
}

/// The channel Zeabur made under `name`, or why it cannot be changed.
fn managed<'a>(
    configs: &'a [VmAlertmanagerConfig],
    name: &str,
) -> Result<&'a VmAlertmanagerConfig, ApiError> {
    let object = configs
        .iter()
        .find(|c| c.metadata.name.as_deref() == Some(am::object_name(name).as_str()))
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no channel named {name}."),
            ))
        })?;
    if am::channel(object).managed {
        Ok(object)
    } else {
        Err(invalid(format!(
            "Channel {name} was not made by Zeabur; change it where it was made."
        )))
    }
}

/// A channel to add.
struct Add<'a> {
    namespace: &'a str,
    scope: Scope,
    name: &'a str,
    events: &'a [AlertmanagerEvent],
    settings: &'a AlertmanagerChannelSettings,
}

impl Add<'_> {
    fn writes(
        &self,
        configs: &[VmAlertmanagerConfig],
        secret_exists: bool,
    ) -> Result<Vec<ClusterWrite>, ApiError> {
        let (namespace, name, settings) = (self.namespace, self.name, self.settings);
        if let Some(problem) = am::problem(name, self.events, self.scope.events(), Some(settings)) {
            return Err(invalid(problem));
        }
        let object_name = am::object_name(name);
        if configs
            .iter()
            .any(|c| c.metadata.name.as_deref() == Some(object_name.as_str()))
        {
            return Err(exists(format!("A channel named {name} exists.")));
        }
        if secret_exists {
            return Err(exists(format!(
                "Secret {object_name} exists; remove it or choose another name."
            )));
        }
        let config = value(&am::config(namespace, name, settings, self.events))?;
        Ok(vec![
            create(
                &ResourceRef::of::<Secret>(),
                namespace,
                &object_name,
                value(&am::secret(namespace, name, settings, None))?,
                &value(&am::secret(namespace, name, settings, Some(HIDDEN)))?,
            ),
            create(
                &am::CONFIGS.resource(),
                namespace,
                &object_name,
                config.clone(),
                &config,
            ),
        ])
    }
}

/// A channel to change.
struct Edit<'a> {
    namespace: &'a str,
    scope: Scope,
    name: &'a str,
    events: &'a [AlertmanagerEvent],
    settings: &'a AlertmanagerChannelSettings,
}

impl Edit<'_> {
    fn writes(
        &self,
        configs: &[VmAlertmanagerConfig],
        secret: Option<&Stored>,
    ) -> Result<Vec<ClusterWrite>, ApiError> {
        let (namespace, name) = (self.namespace, self.name);
        let object_name = am::object_name(name);
        let object = managed(configs, name)?;
        if am::channel(object).kind != self.settings.kind() {
            return Err(invalid(format!(
                "Channel {name} keeps where it sends; add another channel to send elsewhere."
            )));
        }
        let before = value(object)?;
        if let Some(problem) = am::problem(name, self.events, self.scope.events(), None) {
            return Err(invalid(problem));
        }
        let keys = secret.map_or_default(|s| s.keys.clone());
        let edited = am::edit(self.settings, &keys).map_err(invalid)?;
        let mut writes = Vec::new();
        if !edited.secret.is_empty() {
            let shown = value(&Secret {
                metadata: ObjectMeta {
                    name: Some(object_name.clone()),
                    namespace: Some(namespace.to_owned()),
                    ..ObjectMeta::default()
                },
                string_data: Some(
                    edited
                        .secret
                        .keys()
                        .map(|key| (key.clone(), HIDDEN.to_owned()))
                        .collect(),
                ),
                ..Secret::default()
            })?;
            writes.push(match secret {
                Some(secret) => {
                    let mut patch = vec![json!({"op": "test", "path": "/metadata/resourceVersion",
                                                "value": version(Some(&secret.metadata))})];
                    patch.extend(edited.secret.iter().map(|(key, value)| {
                        json!({"op": "add", "path": format!("/data/{key}"),
                               "value": STANDARD.encode(value)})
                    }));
                    ClusterWrite::new(
                        WriteTarget::of(&ResourceRef::of::<Secret>(), namespace, &object_name),
                        Write::patch(secret.metadata.uid.as_deref(), patch),
                        None,
                        Some(&shown),
                    )
                }
                None => create(
                    &ResourceRef::of::<Secret>(),
                    namespace,
                    &object_name,
                    value(&am::secret(namespace, name, &edited.settings, None))?,
                    &shown,
                ),
            });
        }
        writes.extend(self.config_write(object, &before, &edited)?);
        Ok(writes)
    }

    /// The patch of the channel's `VMAlertmanagerConfig` to `edited`, when it changes.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan write carries the raw object of any kind"
    )]
    fn config_write(
        &self,
        object: &VmAlertmanagerConfig,
        before: &Value,
        edited: &am::Edited,
    ) -> Result<Option<ClusterWrite>, ApiError> {
        let object_name = am::object_name(self.name);
        let made = am::config(self.namespace, self.name, &edited.settings, self.events).spec;
        let target_path = format!(
            "/metadata/annotations/{}",
            am::TARGET_ANNOTATION.replace('/', "~1")
        );
        let aim = edited.target.clone();
        let retarget = aim.is_some()
            && object
                .metadata
                .annotations
                .as_ref()
                .and_then(|a| a.get(am::TARGET_ANNOTATION))
                != aim.as_ref();
        if object.spec == made && !retarget {
            return Ok(None);
        }
        let mut changed = object.clone();
        changed.spec = made.clone();
        let mut patch = vec![
            json!({"op": "test", "path": "/metadata/resourceVersion",
                   "value": version(Some(&object.metadata))}),
            json!({"op": "replace", "path": "/spec", "value": value(&made)?}),
        ];
        if let Some(aim) = aim.filter(|_| retarget) {
            changed
                .metadata
                .annotations
                .get_or_insert_default()
                .insert(am::TARGET_ANNOTATION.to_owned(), aim.clone());
            patch.push(json!({"op": "add", "path": target_path, "value": aim}));
        }
        Ok(Some(ClusterWrite::new(
            WriteTarget::of(&am::CONFIGS.resource(), self.namespace, &object_name),
            Write::patch(object.metadata.uid.as_deref(), patch),
            Some(before),
            Some(&value(&changed)?),
        )))
    }
}

/// The patch that sets which events channel `name` receives.
fn events_writes(
    namespace: &str,
    scope: Scope,
    configs: &[VmAlertmanagerConfig],
    name: &str,
    events: &[AlertmanagerEvent],
) -> Result<Vec<ClusterWrite>, ApiError> {
    if let Some(problem) = am::problem(name, events, scope.events(), None) {
        return Err(invalid(problem));
    }
    let object_name = am::object_name(name);
    let current = managed(configs, name)?;
    let after = am::with_events(current.clone(), name, events);
    if current.spec == after.spec {
        return Ok(Vec::new());
    }
    let before = value(current)?;
    Ok(vec![ClusterWrite::new(
        WriteTarget::of(&am::CONFIGS.resource(), namespace, &object_name),
        Write::patch(
            current.metadata.uid.as_deref(),
            vec![
                json!({"op": "test", "path": "/metadata/resourceVersion",
                       "value": version(Some(&current.metadata))}),
                json!({"op": "add", "path": "/spec/route/matchers",
                       "value": after.spec.route.matchers}),
            ],
        ),
        Some(&before),
        Some(&value(&after)?),
    )])
}

async fn compute(
    cluster: &dyn Cluster,
    namespace: &str,
    scope: Scope,
    request: &NotificationsPlanRequest,
    job: &str,
) -> Result<Vec<ClusterWrite>, ApiError> {
    let configs = configs(cluster, namespace)
        .await?
        .ok_or_else(not_installed)?;
    if *request == NotificationsPlanRequest::Rules {
        return rules_writes(cluster, namespace, scope).await;
    }
    let name = request.name();
    let object_name = am::object_name(name);
    let secret = cluster
        .find_object(&secrets(), Some(namespace), &object_name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("Secret {object_name} in {namespace}"),
                get_read("", "secrets", Some(namespace), &object_name),
            )
        })?
        .map(stored);
    let writes = match request {
        NotificationsPlanRequest::Add {
            name,
            events,
            settings,
        } => {
            let add = Add {
                namespace,
                scope,
                name,
                events,
                settings,
            };
            add.writes(&configs, secret.is_some())?
        }
        NotificationsPlanRequest::Edit {
            name,
            events,
            settings,
        } => {
            let edit = Edit {
                namespace,
                scope,
                name,
                events,
                settings,
            };
            edit.writes(&configs, secret.as_ref())?
        }
        NotificationsPlanRequest::Events { name, events } => {
            events_writes(namespace, scope, &configs, name, events)?
        }
        NotificationsPlanRequest::Remove { name } => {
            let config = managed(&configs, name)?;
            let mut writes = vec![delete(
                &am::CONFIGS.resource(),
                namespace,
                &config.metadata,
                Some(&value(config)?),
            )];
            writes.extend(
                secret
                    .as_ref()
                    .map(|s| delete(&ResourceRef::of::<Secret>(), namespace, &s.metadata, None)),
            );
            writes
        }
        NotificationsPlanRequest::Rules => Vec::new(),
        NotificationsPlanRequest::Test { name } => {
            managed(&configs, name)?;
            let made = value(&am::test_job(namespace, name, job))?;
            vec![create(
                &ResourceRef::of::<Job>(),
                namespace,
                job,
                made.clone(),
                &made,
            )]
        }
    };
    Ok(writes)
}

async fn plan_in(
    state: &AppState,
    cluster: &dyn Cluster,
    namespace: &str,
    scope: Scope,
    request: &NotificationsPlanRequest,
) -> Result<NotificationsPlan, ApiError> {
    let job = am::test_job_name(request.name(), (state.clock)().as_second());
    Ok(NotificationsPlan {
        writes: compute(cluster, namespace, scope, request, &job).await?,
    })
}

/// Why `write` is not one a notifications plan in `namespace` makes for `request`, if it is not.
fn out_of_scope(
    namespace: &str,
    request: &NotificationsPlanRequest,
    write: &ClusterWrite,
) -> Option<&'static str> {
    let target = &write.target;
    if target.namespace != namespace {
        return Some("the write targets a different namespace");
    }
    let rules = am::RULES.resource();
    let fits = match &write.write {
        Write::Apply { .. } | Write::Create { .. }
            if *request == NotificationsPlanRequest::Rules =>
        {
            target.is(&rules.group, &rules.resource)
        }
        Write::Create { .. } if target.is("batch", "jobs") => {
            matches!(request, NotificationsPlanRequest::Test { .. })
        }
        Write::Create { .. } | Write::Patch { .. } | Write::Delete { .. } => {
            let configs = am::CONFIGS.resource();
            target.is("", "secrets") || target.is(&configs.group, &configs.resource)
        }
        Write::Apply { .. } | Write::MergePatch { .. } | Write::EphemeralContainers { .. } => false,
    };
    (!fits).then_some("a notifications plan does not make that write")
}

async fn apply_in(
    state: &AppState,
    cluster: &Arc<dyn Cluster>,
    namespace: &str,
    apply: NotificationsApply,
) -> Result<NotificationsApplied, ApiError> {
    crate::writes::in_scope(&apply.writes, |w| {
        out_of_scope(namespace, &apply.request, w)
    })?;
    let written = crate::writes::apply(state, cluster, apply.writes).await?;
    if matches!(
        apply.request,
        NotificationsPlanRequest::Add { .. }
            | NotificationsPlanRequest::Edit { .. }
            | NotificationsPlanRequest::Events { .. }
    ) {
        crate::used::tell(state, zeabur_telemetry::Feature::NotificationsConfigured);
    }
    Ok(NotificationsApplied { written })
}

/// Works out what adding, changing, testing or removing one of a project's channels writes;
/// writes nothing. Secrets never appear in the answer.
#[utoipa::path(post, path = "/api/v1/projects/{project}/notifications/plan", tag = "projects",
    operation_id = "planProjectNotifications", request_body = NotificationsPlanRequest,
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = NotificationsPlan),
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn project_plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
    Json(request): Json<NotificationsPlanRequest>,
) -> Result<Json<NotificationsPlan>, ApiError> {
    plan_in(&state, cluster.as_ref(), &project, Scope::Project, &request)
        .await
        .map(Json)
}

/// Carries out a project's notifications plan: checks each write is one a channel is made of,
/// dry-runs every write, then writes.
#[utoipa::path(post, path = "/api/v1/projects/{project}/notifications/apply", tag = "projects",
    operation_id = "applyProjectNotifications", request_body = NotificationsApply,
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = NotificationsApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn project_apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
    Json(request): Json<NotificationsApply>,
) -> Result<Json<NotificationsApplied>, ApiError> {
    apply_in(&state, &cluster, &project, request)
        .await
        .map(Json)
}

/// Works out what adding, changing, testing or removing one of the cluster's channels writes,
/// as the writes to send to `apply`; writes nothing. Secrets never appear in the YAML it shows.
#[utoipa::path(post, path = "/api/v1/cluster/notifications/plan", tag = "cluster",
    operation_id = "planClusterNotifications", request_body = NotificationsPlanRequest,
    responses((status = 200, body = NotificationsPlan),
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn cluster_plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<NotificationsPlanRequest>,
) -> Result<Json<NotificationsPlan>, ApiError> {
    plan_in(
        &state,
        cluster.as_ref(),
        am::CLUSTER_NAMESPACE,
        Scope::Cluster,
        &request,
    )
    .await
    .map(Json)
}

/// Carries out the cluster's notifications plan.
#[utoipa::path(post, path = "/api/v1/cluster/notifications/apply", tag = "cluster",
    operation_id = "applyClusterNotifications", request_body = NotificationsApply,
    responses((status = 200, body = NotificationsApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn cluster_apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<NotificationsApply>,
) -> Result<Json<NotificationsApplied>, ApiError> {
    apply_in(&state, &cluster, am::CLUSTER_NAMESPACE, request)
        .await
        .map(Json)
}
