//! Notifications through Alertmanager, run by the VictoriaMetrics operator [vm-amcfg].
//!
//! # Where alerts come from
//!
//! Zeabur Catalog's `victoria-metrics` installs the rule set `zeabur-notifications`
//! (a `VMRule` in `observability`). Each alert names its event in the label `zeabur_event`
//! ([`AlertmanagerEvent`]). A project's alerts keep the namespace of the object they are about;
//! the cluster's set the namespace to `observability`.
//!
//! # Channels
//!
//! A channel is one `VMAlertmanagerConfig` with one Secret of the same name next to it. The
//! operator adds a `namespace` matcher to the config's top route [vm-amcfg], so a config gets
//! only its own namespace's alerts, and resolves the receiver's secret references in that
//! namespace. Zeabur's configs carry [`CHANNEL_LABEL`]; others are shown, not changed.
//!
//! The route takes the chosen events, plus test alerts for this channel: alerts without a
//! `zeabur_channel` label, or with this channel's name in it. Events that report one occurrence
//! (`zeabur_kind="event"`) go out once each; states, such as a crash loop, are grouped by alert
//! and say when they resolve.
//!
//! # Tests
//!
//! A test is a short-lived Job labelled [`TEST_LABEL`] with the channel's name. The rule
//! `ZeaburNotificationTest` fires while kube-state-metrics sees the Job, in the Job's namespace,
//! so a person can test only the channels of a namespace where they may create Jobs.
//!
//! [vm-amcfg]: https://docs.victoriametrics.com/operator/resources/vmalertmanagerconfig/

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::batch::v1::{Job, JobSpec};
use k8s_openapi::api::core::v1::{
    Capabilities, Container, PodSecurityContext, PodSpec, PodTemplateSpec, ResourceRequirements,
    SeccompProfile, Secret, SecretKeySelector, SecurityContext,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::Health;
use zeabur_model::kernel::dns::is_rfc1035_label;

use crate::{Module, NotReadable, Read};

/// The module.
pub static MODULE: Module = Module {
    id: "alertmanager",
    component: Some("victoria-metrics"),
    capability: "notifications",
    reads: &[CONFIGS],
    http: &[],
};

/// The `apiVersion` a `VMAlertmanagerConfig` is read as, named in a gap.
pub const VERSION: &str = "operator.victoriametrics.com/v1beta1";

/// `operator.victoriametrics.com/v1beta1` `VMAlertmanagerConfig`, in the project's namespace or
/// in [`CLUSTER_NAMESPACE`].
pub const CONFIGS: Read = Read {
    group: "operator.victoriametrics.com",
    version: "v1beta1",
    resource: "vmalertmanagerconfigs",
    kind: "VMAlertmanagerConfig",
};

/// `operator.victoriametrics.com/v1beta1` `VMRule`: [`RULES_NAME`] in [`CLUSTER_NAMESPACE`].
pub const RULES: Read = Read {
    group: "operator.victoriametrics.com",
    version: "v1beta1",
    resource: "vmrules",
    kind: "VMRule",
};

/// Where the catalog installs Alertmanager, and where the rules and the cluster's channels are.
pub const CLUSTER_NAMESPACE: &str = "observability";
/// The rule set that makes the alerts, which Zeabur writes with VictoriaMetrics
/// (`zeabur_catalog::zeabur`).
pub const RULES_NAME: &str = "zeabur-notifications";
/// The label of a channel Zeabur made; its value is the channel's name.
pub const CHANNEL_LABEL: &str = "zeabur.com/notification-channel";
/// What a channel sends to, without its secrets: an address, a chat, a server.
pub const TARGET_ANNOTATION: &str = "zeabur.com/notification-target";
/// Where a channel sends ([`AlertmanagerChannelKind`]); ntfy is a webhook to
/// Alertmanager.
pub const KIND_ANNOTATION: &str = "zeabur.com/notification-kind";
/// The label of a test Job; its value is the channel's name.
pub use zeabur_model::kernel::names::LABEL_NOTIFICATION_TEST as TEST_LABEL;
/// The longest channel name: the test Job's name must stay within 63 characters.
pub const NAME_MAX: usize = 30;
const PREFIX: &str = "zeabur-notify-";
const EVENTS_MATCHER: &str = "zeabur_event=~";

/// The object name of channel `name`: the config's and the Secret's.
#[must_use]
pub fn object_name(name: &str) -> String {
    format!("{PREFIX}{name}")
}

/// An event a channel can receive.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum AlertmanagerEvent {
    /// A build failed.
    BuildFailed,
    /// A build succeeded.
    BuildSucceeded,
    /// A container keeps crashing.
    CrashLoop,
    /// A container used its memory limit and restarted.
    OutOfMemory,
    /// A database has not been healthy for a while.
    DatabaseUnhealthy,
    /// A backup failed.
    BackupFailed,
    /// A volume or a node's disk is almost full.
    VolumeAlmostFull,
    /// A certificate expires soon or is not issued.
    Certificate,
    /// A domain does not answer.
    DomainDown,
    /// A node is not ready.
    NodeNotReady,
    /// Falco saw suspicious behaviour in a container.
    RuntimeSecurity,
}

impl AlertmanagerEvent {
    /// The events a project's channel can receive.
    pub const PROJECT: [Self; 9] = [
        Self::BuildFailed,
        Self::BuildSucceeded,
        Self::CrashLoop,
        Self::OutOfMemory,
        Self::DatabaseUnhealthy,
        Self::BackupFailed,
        Self::VolumeAlmostFull,
        Self::Certificate,
        Self::DomainDown,
    ];
    /// The events a cluster channel can receive.
    pub const CLUSTER: [Self; 6] = [
        Self::NodeNotReady,
        Self::RuntimeSecurity,
        Self::CrashLoop,
        Self::VolumeAlmostFull,
        Self::Certificate,
        Self::BackupFailed,
    ];

    /// The value of the alerts' `zeabur_event` label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BuildFailed => "build-failed",
            Self::BuildSucceeded => "build-succeeded",
            Self::CrashLoop => "crash-loop",
            Self::OutOfMemory => "out-of-memory",
            Self::DatabaseUnhealthy => "database-unhealthy",
            Self::BackupFailed => "backup-failed",
            Self::VolumeAlmostFull => "volume-almost-full",
            Self::Certificate => "certificate",
            Self::DomainDown => "domain-down",
            Self::NodeNotReady => "node-not-ready",
            Self::RuntimeSecurity => "runtime-security",
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        Self::PROJECT
            .iter()
            .chain(Self::CLUSTER.iter())
            .copied()
            .find(|e| e.label() == label)
    }
}

/// Where a channel sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AlertmanagerChannelKind {
    /// A Slack incoming webhook.
    Slack,
    /// A Discord webhook.
    Discord,
    /// A Telegram bot and chat.
    Telegram,
    /// Email through an SMTP server.
    Email,
    /// Alertmanager's JSON, posted to a URL.
    Webhook,
    /// An ntfy topic.
    Ntfy,
    /// Something Zeabur does not set up.
    Other,
}

impl AlertmanagerChannelKind {
    const ALL: [Self; 6] = [
        Self::Slack,
        Self::Discord,
        Self::Telegram,
        Self::Email,
        Self::Webhook,
        Self::Ntfy,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Slack => "slack",
            Self::Discord => "discord",
            Self::Telegram => "telegram",
            Self::Email => "email",
            Self::Webhook => "webhook",
            Self::Ntfy => "ntfy",
            Self::Other => "other",
        }
    }
}

/// A channel's settings, secrets included. They go into the channel's Secret and spec; Zeabur
/// never shows them again.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum AlertmanagerChannelSettings {
    /// A Slack incoming webhook.
    Slack {
        /// `https://hooks.slack.com/services/…`.
        #[serde(rename = "webhookUrl")]
        webhook_url: String,
    },
    /// A Discord webhook.
    Discord {
        /// `https://discord.com/api/webhooks/…`.
        #[serde(rename = "webhookUrl")]
        webhook_url: String,
    },
    /// A Telegram bot and chat.
    Telegram {
        /// The bot's token, from `@BotFather`.
        #[serde(rename = "botToken")]
        bot_token: String,
        /// The chat to post in.
        #[serde(rename = "chatId")]
        chat_id: i64,
    },
    /// Email through an SMTP server.
    Email {
        /// The address to send to.
        to: String,
        /// The sender's address.
        from: String,
        /// The SMTP server, `host:port`.
        smarthost: String,
        /// The SMTP user; empty for none.
        #[serde(default)]
        username: String,
        /// The SMTP password.
        #[serde(default)]
        password: String,
    },
    /// Alertmanager's JSON, posted to a URL.
    Webhook {
        /// The URL, `https://…` or `http://…`.
        url: String,
        /// Sent as `Authorization: Bearer …`; empty for none.
        #[serde(default, rename = "bearerToken")]
        bearer_token: String,
    },
    /// An ntfy topic.
    Ntfy {
        /// The ntfy server; `https://ntfy.sh` when empty.
        #[serde(default)]
        server: String,
        /// The topic.
        topic: String,
        /// An access token for a protected topic; empty for none.
        #[serde(default, rename = "accessToken")]
        access_token: String,
    },
}

impl AlertmanagerChannelSettings {
    /// Where these settings send.
    #[must_use]
    pub const fn kind(&self) -> AlertmanagerChannelKind {
        match self {
            Self::Slack { .. } => AlertmanagerChannelKind::Slack,
            Self::Discord { .. } => AlertmanagerChannelKind::Discord,
            Self::Telegram { .. } => AlertmanagerChannelKind::Telegram,
            Self::Email { .. } => AlertmanagerChannelKind::Email,
            Self::Webhook { .. } => AlertmanagerChannelKind::Webhook,
            Self::Ntfy { .. } => AlertmanagerChannelKind::Ntfy,
        }
    }
}

impl std::fmt::Debug for AlertmanagerChannelSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlertmanagerChannelSettings")
            .field("kind", &self.kind())
            .finish_non_exhaustive()
    }
}

/// Whether Alertmanager took a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AlertmanagerChannelStatus {
    /// Alertmanager uses it.
    Active,
    /// The operator refused it; `reason` says why.
    Rejected,
    /// No Alertmanager has taken it yet. When this lasts, none selects it.
    Waiting,
}

/// What to do about a channel the operator refused, for the reasons Zeabur knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AlertmanagerChannelFix {
    /// The channel's Secret, or a key of it, is gone.
    SecretMissing,
    /// The URL's scheme is not one the operator takes.
    Scheme,
    /// The URL is not valid.
    Url,
    /// A required setting is empty.
    Required,
    /// The SMTP server has no port.
    Port,
}

impl AlertmanagerChannelFix {
    /// The fix for the operator's `reason` (v0.75's words); `None` for a reason Zeabur does not
    /// know. The scheme check also says "invalid URL", so it comes before the URL.
    fn of(reason: &str) -> Option<Self> {
        let any = |words: &[&str]| words.iter().any(|w| reason.contains(w));
        if any(&[
            "unable to fetch secret=",
            "was not found at object=\"secret/",
        ]) {
            Some(Self::SecretMissing)
        } else if any(&["unsupported scheme"]) {
            Some(Self::Scheme)
        } else if any(&[
            "invalid URL",
            "invalid 'url'",
            "missing host for URL",
            "webhook url",
            "webhook_url",
        ]) {
            Some(Self::Url)
        } else if any(&["required field"]) {
            Some(Self::Required)
        } else if reason
            .split_once("smarthost=")
            .is_some_and(|(_, rest)| rest.contains("port cannot be empty"))
        {
            Some(Self::Port)
        } else {
            None
        }
    }
}

/// One channel, without its secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlertmanagerChannel {
    /// The channel's name; the config's for one Zeabur did not make.
    pub name: String,
    /// The `VMAlertmanagerConfig`.
    pub config: String,
    /// Where it sends.
    pub kind: AlertmanagerChannelKind,
    /// The address, chat or server it sends to, when it is not a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The events it receives; empty for one Zeabur did not make.
    pub events: Vec<AlertmanagerEvent>,
    /// Whether Zeabur made it, and so may change it.
    pub managed: bool,
    /// Whether Alertmanager took it.
    pub status: AlertmanagerChannelStatus,
    /// Why the operator refused it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What to do about it, when Zeabur knows the reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<AlertmanagerChannelFix>,
    /// Its settings that are not secret, by the request's field names (`chatId`, `to`, `from`,
    /// `smarthost`, `username`); empty for one Zeabur did not make.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
}

/// Whether alerts reach anyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ChannelsOutcome {
    /// There is no channel.
    None,
    /// The operator refused a channel; `count` says how many.
    Rejected,
    /// No channel is active yet; `count` is every channel.
    Waiting,
    /// Channels are active; `count` says how many.
    Ok,
    /// Channels that could not be read leave it unknown, and none is refused or loading; `count`
    /// says how many could not be read.
    Unknown,
}

/// The first line of a set of channels: whether alerts reach anyone, and what is wrong when not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelsVerdict {
    /// The outcome; a refused channel comes first.
    pub outcome: ChannelsOutcome,
    /// The channels the outcome counts.
    pub count: usize,
    /// Its status dot.
    pub health: Health,
}

impl ChannelsVerdict {
    /// The verdict of `channels`, when `unread` more could not be read.
    #[must_use]
    pub fn of(channels: &[AlertmanagerChannel], unread: usize) -> Self {
        let count = |status| channels.iter().filter(|c| c.status == status).count();
        let (outcome, count, health) = if channels.is_empty() {
            (ChannelsOutcome::None, 0, Health::Idle)
        } else if count(AlertmanagerChannelStatus::Rejected) > 0 {
            (
                ChannelsOutcome::Rejected,
                count(AlertmanagerChannelStatus::Rejected),
                Health::Fail,
            )
        } else if count(AlertmanagerChannelStatus::Active) == 0 {
            (ChannelsOutcome::Waiting, channels.len(), Health::Idle)
        } else {
            (
                ChannelsOutcome::Ok,
                count(AlertmanagerChannelStatus::Active),
                Health::Ok,
            )
        };
        let (outcome, count, health) = if unread > 0
            && !matches!(
                outcome,
                ChannelsOutcome::Rejected | ChannelsOutcome::Waiting
            ) {
            (ChannelsOutcome::Unknown, unread, Health::Warn)
        } else {
            (outcome, count, health)
        };
        Self {
            outcome,
            count,
            health,
        }
    }
}

/// What `name`, `events` and `settings` need before Zeabur writes them; `None` when nothing.
#[must_use]
pub fn problem(
    name: &str,
    events: &[AlertmanagerEvent],
    offered: &[AlertmanagerEvent],
    settings: Option<&AlertmanagerChannelSettings>,
) -> Option<String> {
    if let Some(problem) = name_problem(name) {
        return Some(problem);
    }
    if events.is_empty() {
        return Some("Choose at least one event.".to_owned());
    }
    if let Some(event) = events.iter().find(|e| !offered.contains(e)) {
        return Some(format!(
            "This channel cannot receive {}; choose from the events listed.",
            event.label()
        ));
    }
    settings.and_then(settings_problem)
}

fn name_problem(name: &str) -> Option<String> {
    (!is_rfc1035_label(name, NAME_MAX)).then(|| {
        format!(
            "Name the channel with up to {NAME_MAX} lower-case letters, digits and hyphens, \
             starting with a letter."
        )
    })
}

fn https(url: &str) -> bool {
    url.strip_prefix("https://")
        .is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
}

fn http_or_https(url: &str) -> bool {
    https(url)
        || url
            .strip_prefix("http://")
            .is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
}

fn token_like(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

fn settings_problem(settings: &AlertmanagerChannelSettings) -> Option<String> {
    let fail = |s: &str| Some(s.to_owned());
    match settings {
        AlertmanagerChannelSettings::Slack { webhook_url }
        | AlertmanagerChannelSettings::Discord { webhook_url } => (!https(webhook_url.trim()))
            .then(|| "Paste the webhook URL; it starts with https://.".to_owned()),
        AlertmanagerChannelSettings::Telegram { bot_token, chat_id } => {
            if !token_like(bot_token.trim()) {
                fail("Paste the bot token BotFather gave you.")
            } else if *chat_id == 0 {
                fail("Enter the chat ID, a number.")
            } else {
                None
            }
        }
        AlertmanagerChannelSettings::Email {
            to,
            from,
            smarthost,
            ..
        } => {
            if !to.contains('@') || !from.contains('@') {
                fail("Enter both email addresses.")
            } else if !smarthost
                .rsplit_once(':')
                .is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
            {
                fail("Enter the SMTP server as host:port, such as smtp.example.com:587.")
            } else {
                None
            }
        }
        AlertmanagerChannelSettings::Webhook { url, .. } => (!http_or_https(url.trim()))
            .then(|| "Enter the URL; it starts with https:// or http://.".to_owned()),
        AlertmanagerChannelSettings::Ntfy { server, topic, .. } => {
            if !server.trim().is_empty() && !http_or_https(server.trim()) {
                fail("Enter the ntfy server's address; it starts with https:// or http://.")
            } else if !token_like(topic.trim()) {
                fail("Enter the topic: letters, digits, hyphens and underscores.")
            } else {
                None
            }
        }
    }
}

/// The Secret's values: what the config's secret references point at.
fn secret_values(settings: &AlertmanagerChannelSettings) -> Vec<(&'static str, String)> {
    match settings {
        AlertmanagerChannelSettings::Slack { webhook_url }
        | AlertmanagerChannelSettings::Discord { webhook_url } => {
            vec![("url", webhook_url.trim().to_owned())]
        }
        AlertmanagerChannelSettings::Telegram { bot_token, .. } => {
            vec![("token", bot_token.trim().to_owned())]
        }
        AlertmanagerChannelSettings::Email { password, .. } => {
            vec![("password", password.clone())]
        }
        AlertmanagerChannelSettings::Webhook { url, bearer_token } => {
            let mut out = vec![("url", url.trim().to_owned())];
            if !bearer_token.trim().is_empty() {
                out.push(("token", bearer_token.trim().to_owned()));
            }
            out
        }
        AlertmanagerChannelSettings::Ntfy {
            server,
            topic,
            access_token,
        } => {
            let server = match server.trim().trim_end_matches('/') {
                "" => "https://ntfy.sh",
                other => other,
            };
            let mut out = vec![(
                "url",
                format!("{server}/{}?template=alertmanager", topic.trim()),
            )];
            if !access_token.trim().is_empty() {
                out.push(("token", access_token.trim().to_owned()));
            }
            out
        }
    }
}

fn meta(namespace: &str, name: &str, labels: BTreeMap<String, String>) -> ObjectMeta {
    ObjectMeta {
        name: Some(name.to_owned()),
        namespace: Some(namespace.to_owned()),
        labels: Some(labels),
        ..ObjectMeta::default()
    }
}

/// The Secret of channel `name`: its values, or `shown` in place of each to show it.
#[must_use]
pub fn secret(
    namespace: &str,
    name: &str,
    settings: &AlertmanagerChannelSettings,
    shown: Option<&str>,
) -> Secret {
    let data = secret_values(settings)
        .into_iter()
        .map(|(key, value)| (key.to_owned(), shown.map_or(value, str::to_owned)))
        .collect();
    Secret {
        metadata: meta(
            namespace,
            &object_name(name),
            BTreeMap::from([(CHANNEL_LABEL.to_owned(), name.to_owned())]),
        ),
        type_: Some("Opaque".to_owned()),
        string_data: Some(data),
        ..Secret::default()
    }
}

/// A `VMAlertmanagerConfig` as Zeabur writes it [vm-amcfg].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VmAlertmanagerConfig {
    /// `operator.victoriametrics.com/v1beta1`.
    pub api_version: String,
    /// `VMAlertmanagerConfig`.
    pub kind: String,
    /// Its metadata.
    pub metadata: ObjectMeta,
    /// Its route and receivers.
    pub spec: VmAlertmanagerConfigSpec,
    /// What the operator says about it; empty on a config Zeabur writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<VmAlertmanagerConfigStatus>,
}

/// The status of a `VMAlertmanagerConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct VmAlertmanagerConfigStatus {
    /// `operational` or `failed`.
    pub update_status: Option<String>,
    /// Why it failed.
    pub reason: Option<String>,
}

/// The spec of a `VMAlertmanagerConfig`, in Alertmanager's field names. A config without its
/// route or receivers is not one Zeabur can tell the channel from.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct VmAlertmanagerConfigSpec {
    /// The top route.
    pub route: VmRoute,
    /// The receivers.
    pub receivers: Vec<VmReceiver>,
}

/// An Alertmanager route.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct VmRoute {
    /// The receiver.
    pub receiver: String,
    /// The alerts it takes.
    pub matchers: Vec<String>,
    /// The labels it groups alerts by.
    pub group_by: Vec<String>,
    /// How long it waits before the first message of a group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_wait: Option<String>,
    /// How long it waits before a message of new alerts in a group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_interval: Option<String>,
    /// How long it waits before it sends a message again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_interval: Option<String>,
    /// The child routes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<Self>,
}

/// An Alertmanager receiver with the configs of one kind.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct VmReceiver {
    /// Its name.
    pub name: String,
    /// Slack.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub slack_configs: Vec<SlackConfig>,
    /// Discord.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub discord_configs: Vec<DiscordConfig>,
    /// Telegram.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub telegram_configs: Vec<TelegramConfig>,
    /// Email.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub email_configs: Vec<EmailConfig>,
    /// Webhook, ntfy.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub webhook_configs: Vec<WebhookConfig>,
}

/// A Slack config.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SlackConfig {
    /// The webhook URL.
    pub api_url: SecretKeySelector,
    /// The title.
    pub title: String,
    /// The text.
    pub text: String,
    /// Whether it says when alerts resolve.
    pub send_resolved: bool,
}

/// A Discord config.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct DiscordConfig {
    /// The webhook URL.
    pub webhook_url_secret: SecretKeySelector,
    /// The title.
    pub title: String,
    /// The message.
    pub message: String,
    /// Whether it says when alerts resolve.
    pub send_resolved: bool,
}

/// A Telegram config.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TelegramConfig {
    /// The bot token.
    pub bot_token: SecretKeySelector,
    /// The chat.
    pub chat_id: i64,
    /// The message.
    pub message: String,
    /// Whether it says when alerts resolve.
    pub send_resolved: bool,
}

/// An email config.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct EmailConfig {
    /// The recipient.
    pub to: String,
    /// The sender.
    pub from: String,
    /// The SMTP server, `host:port`.
    pub smarthost: String,
    /// Whether it needs STARTTLS.
    pub require_tls: bool,
    /// The SMTP user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_username: Option<String>,
    /// The SMTP password.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_password: Option<SecretKeySelector>,
    /// Whether it says when alerts resolve.
    pub send_resolved: bool,
}

/// A webhook config.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WebhookConfig {
    /// The URL.
    pub url_secret: SecretKeySelector,
    /// Its HTTP settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_config: Option<HttpConfig>,
    /// Whether it says when alerts resolve.
    pub send_resolved: bool,
}

/// The HTTP settings of a webhook.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct HttpConfig {
    /// The `Authorization` header.
    pub authorization: Authorization,
}

/// An `Authorization` header from a Secret key.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Authorization {
    /// The scheme, `Bearer`.
    #[serde(rename = "type")]
    pub type_: String,
    /// The credentials.
    pub credentials: SecretKeySelector,
}

fn key(name: &str, key: &str) -> SecretKeySelector {
    SecretKeySelector {
        name: object_name(name),
        key: key.to_owned(),
        optional: None,
    }
}

fn bearer(name: &str, settings: &AlertmanagerChannelSettings) -> Option<HttpConfig> {
    secret_values(settings)
        .iter()
        .any(|(k, _)| *k == "token")
        .then(|| HttpConfig {
            authorization: Authorization {
                type_: "Bearer".to_owned(),
                credentials: key(name, "token"),
            },
        })
}

const TITLE: &str = r#"{{ if eq .Status "resolved" }}Resolved: {{ end }}{{ (index .Alerts 0).Annotations.summary }}"#;
const TEXT: &str = "{{ range .Alerts }}{{ .Annotations.description }}\n{{ end }}";

/// One receiver of channel `name`.
fn receiver(
    receiver: &str,
    name: &str,
    settings: &AlertmanagerChannelSettings,
    send_resolved: bool,
) -> VmReceiver {
    let mut out = VmReceiver {
        name: receiver.to_owned(),
        ..VmReceiver::default()
    };
    match settings {
        AlertmanagerChannelSettings::Slack { .. } => out.slack_configs.push(SlackConfig {
            api_url: key(name, "url"),
            title: TITLE.to_owned(),
            text: TEXT.to_owned(),
            send_resolved,
        }),
        AlertmanagerChannelSettings::Discord { .. } => out.discord_configs.push(DiscordConfig {
            webhook_url_secret: key(name, "url"),
            title: TITLE.to_owned(),
            message: TEXT.to_owned(),
            send_resolved,
        }),
        AlertmanagerChannelSettings::Telegram { chat_id, .. } => {
            out.telegram_configs.push(TelegramConfig {
                bot_token: key(name, "token"),
                chat_id: *chat_id,
                message: format!("{TITLE}\n\n{TEXT}"),
                send_resolved,
            });
        }
        AlertmanagerChannelSettings::Email {
            to,
            from,
            smarthost,
            username,
            password,
        } => out.email_configs.push(EmailConfig {
            to: to.trim().to_owned(),
            from: from.trim().to_owned(),
            smarthost: smarthost.trim().to_owned(),
            require_tls: true,
            auth_username: (!username.trim().is_empty()).then(|| username.trim().to_owned()),
            auth_password: (!password.is_empty()).then(|| key(name, "password")),
            send_resolved,
        }),
        AlertmanagerChannelSettings::Webhook { .. } | AlertmanagerChannelSettings::Ntfy { .. } => {
            out.webhook_configs.push(WebhookConfig {
                url_secret: key(name, "url"),
                http_config: bearer(name, settings),
                send_resolved,
            });
        }
    }
    out
}

fn events_matcher(events: &[AlertmanagerEvent]) -> String {
    let mut labels: Vec<&str> = events.iter().map(|e| e.label()).collect();
    labels.sort_unstable();
    labels.dedup();
    labels.push("test");
    format!("{EVENTS_MATCHER}\"{}\"", labels.join("|"))
}

fn matchers(name: &str, events: &[AlertmanagerEvent]) -> Vec<String> {
    vec![
        events_matcher(events),
        format!("zeabur_channel=~\"|{name}\""),
    ]
}

fn target(settings: &AlertmanagerChannelSettings) -> Option<String> {
    match settings {
        AlertmanagerChannelSettings::Telegram { chat_id, .. } => Some(chat_id.to_string()),
        AlertmanagerChannelSettings::Email { to, .. } => Some(to.trim().to_owned()),
        AlertmanagerChannelSettings::Webhook { url, .. } => host(url),
        AlertmanagerChannelSettings::Ntfy { server, .. } => {
            host(server).or_else(|| Some("ntfy.sh".to_owned()))
        }
        AlertmanagerChannelSettings::Slack { .. } | AlertmanagerChannelSettings::Discord { .. } => {
            None
        }
    }
}

fn host(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    (!host.is_empty()).then(|| host.to_owned())
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

/// The `VMAlertmanagerConfig` of channel `name`. Its secrets stay in the Secret
/// ([`secret`]); the config only names their keys.
#[must_use]
pub fn config(
    namespace: &str,
    name: &str,
    settings: &AlertmanagerChannelSettings,
    events: &[AlertmanagerEvent],
) -> VmAlertmanagerConfig {
    let mut annotations = BTreeMap::from([(
        KIND_ANNOTATION.to_owned(),
        settings.kind().label().to_owned(),
    )]);
    if let Some(target) = target(settings) {
        annotations.insert(TARGET_ANNOTATION.to_owned(), target);
    }
    VmAlertmanagerConfig {
        api_version: CONFIGS.resource().api_version(),
        kind: CONFIGS.kind.to_owned(),
        metadata: ObjectMeta {
            annotations: Some(annotations),
            ..meta(
                namespace,
                &object_name(name),
                BTreeMap::from([(CHANNEL_LABEL.to_owned(), name.to_owned())]),
            )
        },
        spec: VmAlertmanagerConfigSpec {
            route: VmRoute {
                receiver: "events".to_owned(),
                matchers: matchers(name, events),
                group_by: strings(&["..."]),
                group_wait: Some("30s".to_owned()),
                group_interval: Some("5m".to_owned()),
                repeat_interval: Some("12h".to_owned()),
                routes: vec![VmRoute {
                    receiver: "states".to_owned(),
                    matchers: strings(&["zeabur_kind=\"state\""]),
                    group_by: strings(&["alertname"]),
                    group_wait: None,
                    group_interval: None,
                    repeat_interval: None,
                    routes: Vec::new(),
                }],
            },
            receivers: vec![
                receiver("events", name, settings, false),
                receiver("states", name, settings, true),
            ],
        },
        status: None,
    }
}

/// `config` with its route taking `events` instead.
#[must_use]
pub fn with_events(
    mut config: VmAlertmanagerConfig,
    name: &str,
    events: &[AlertmanagerEvent],
) -> VmAlertmanagerConfig {
    config.spec.route.matchers = matchers(name, events);
    config
}

/// The `VMAlertmanagerConfig` that `object` holds, the cluster port's answer for a custom resource.
///
/// Edge: the cluster port answers a custom resource as a [`DynamicObject`].
///
/// # Errors
///
/// When `object` does not read as one, such as a config without its route.
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers a custom resource as a `DynamicObject`"
)]
pub fn read(object: DynamicObject) -> Result<VmAlertmanagerConfig, NotReadable> {
    #[derive(Deserialize)]
    struct Fields {
        spec: VmAlertmanagerConfigSpec,
        #[serde(default)]
        status: Option<VmAlertmanagerConfigStatus>,
    }
    let fields = Fields::deserialize(&object.data).map_err(|e| NotReadable {
        api_version: CONFIGS.resource().api_version(),
        kind: CONFIGS.kind.to_owned(),
        name: object.metadata.name.clone().unwrap_or_default(),
        error: e.to_string(),
    })?;
    Ok(VmAlertmanagerConfig {
        api_version: CONFIGS.resource().api_version(),
        kind: CONFIGS.kind.to_owned(),
        metadata: object.metadata,
        spec: fields.spec,
        status: fields.status,
    })
}

/// The Job that tests channel `name`: it only has to exist for a minute or two. Its pod does
/// nothing and meets the restricted Pod Security Standard.
#[must_use]
pub fn test_job(namespace: &str, name: &str, job: &str) -> Job {
    let labels = BTreeMap::from([(TEST_LABEL.to_owned(), name.to_owned())]);
    let quantities = |cpu: &str, memory: &str| {
        BTreeMap::from([
            ("cpu".to_owned(), Quantity(cpu.to_owned())),
            ("memory".to_owned(), Quantity(memory.to_owned())),
        ])
    };
    Job {
        metadata: meta(namespace, job, labels.clone()),
        spec: Some(JobSpec {
            active_deadline_seconds: Some(120),
            ttl_seconds_after_finished: Some(300),
            backoff_limit: Some(0),
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: Some(labels),
                    ..ObjectMeta::default()
                }),
                spec: Some(PodSpec {
                    restart_policy: Some("Never".to_owned()),
                    automount_service_account_token: Some(false),
                    enable_service_links: Some(false),
                    security_context: Some(PodSecurityContext {
                        run_as_non_root: Some(true),
                        run_as_user: Some(65535),
                        seccomp_profile: Some(SeccompProfile {
                            type_: "RuntimeDefault".to_owned(),
                            localhost_profile: None,
                        }),
                        ..PodSecurityContext::default()
                    }),
                    containers: vec![Container {
                        name: "wait".to_owned(),
                        image: Some("registry.k8s.io/pause:3.10".to_owned()),
                        resources: Some(ResourceRequirements {
                            requests: Some(quantities("1m", "4Mi")),
                            limits: Some(quantities("10m", "8Mi")),
                            ..ResourceRequirements::default()
                        }),
                        security_context: Some(SecurityContext {
                            allow_privilege_escalation: Some(false),
                            read_only_root_filesystem: Some(true),
                            capabilities: Some(Capabilities {
                                drop: Some(vec!["ALL".to_owned()]),
                                add: None,
                            }),
                            ..SecurityContext::default()
                        }),
                        ..Container::default()
                    }],
                    ..PodSpec::default()
                }),
            },
            ..JobSpec::default()
        }),
        ..Job::default()
    }
}

/// The name of a test Job made at `unix_seconds`.
#[must_use]
pub fn test_job_name(name: &str, unix_seconds: i64) -> String {
    format!("{PREFIX}test-{name}-{unix_seconds}")
}

type Has = fn(&VmReceiver) -> bool;

fn kind(spec: &VmAlertmanagerConfigSpec) -> AlertmanagerChannelKind {
    let has = |field: Has| spec.receivers.iter().any(field);
    let kinds: [(Has, AlertmanagerChannelKind); 5] = [
        (
            |r| !r.slack_configs.is_empty(),
            AlertmanagerChannelKind::Slack,
        ),
        (
            |r| !r.discord_configs.is_empty(),
            AlertmanagerChannelKind::Discord,
        ),
        (
            |r| !r.telegram_configs.is_empty(),
            AlertmanagerChannelKind::Telegram,
        ),
        (
            |r| !r.email_configs.is_empty(),
            AlertmanagerChannelKind::Email,
        ),
        (
            |r| !r.webhook_configs.is_empty(),
            AlertmanagerChannelKind::Webhook,
        ),
    ];
    kinds
        .into_iter()
        .find(|(field, _)| has(*field))
        .map_or(AlertmanagerChannelKind::Other, |(_, kind)| kind)
}

/// The channel a `VMAlertmanagerConfig` is, as far as Zeabur can tell without its Secret.
#[must_use]
pub fn channel(object: &VmAlertmanagerConfig) -> AlertmanagerChannel {
    let config = object.metadata.name.clone().unwrap_or_default();
    let label = object
        .metadata
        .labels
        .as_ref()
        .and_then(|l| l.get(CHANNEL_LABEL))
        .cloned();
    let spec = &object.spec;
    let events: Vec<AlertmanagerEvent> = label
        .as_ref()
        .map(|_| spec.route.matchers.iter())
        .into_iter()
        .flatten()
        .filter_map(|m| m.strip_prefix(EVENTS_MATCHER))
        .flat_map(|m| m.trim_matches('"').split('|'))
        .filter_map(AlertmanagerEvent::from_label)
        .collect();
    let annotation = |key: &str| {
        object
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get(key))
            .cloned()
    };
    let kind = annotation(KIND_ANNOTATION)
        .filter(|_| label.is_some())
        .map_or_else(
            || kind(spec),
            |k| {
                AlertmanagerChannelKind::ALL
                    .into_iter()
                    .find(|c| c.label() == k)
                    .unwrap_or(AlertmanagerChannelKind::Other)
            },
        );
    let status = object.status.clone().unwrap_or_default();
    let (status, reason) = match status.update_status.as_deref() {
        Some("operational") => (AlertmanagerChannelStatus::Active, None),
        Some("failed") => (
            AlertmanagerChannelStatus::Rejected,
            status.reason.filter(|r| !r.is_empty()).map(hide_url),
        ),
        _ => (AlertmanagerChannelStatus::Waiting, None),
    };
    AlertmanagerChannel {
        name: label.clone().unwrap_or_else(|| config.clone()),
        config,
        kind,
        target: annotation(TARGET_ANNOTATION),
        events,
        managed: label.is_some(),
        status,
        fix: reason.as_deref().and_then(AlertmanagerChannelFix::of),
        reason,
        fields: if label.is_some() {
            shown_fields(spec)
        } else {
            BTreeMap::new()
        },
    }
}

fn shown_fields(spec: &VmAlertmanagerConfigSpec) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let first = spec.receivers.first();
    if let Some(chat) = first.and_then(|r| r.telegram_configs.first()) {
        out.insert("chatId".to_owned(), chat.chat_id.to_string());
    }
    if let Some(email) = first.and_then(|r| r.email_configs.first()) {
        out.insert("to".to_owned(), email.to.clone());
        out.insert("from".to_owned(), email.from.clone());
        out.insert("smarthost".to_owned(), email.smarthost.clone());
        out.insert(
            "username".to_owned(),
            email.auth_username.clone().unwrap_or_default(),
        );
    }
    out
}

/// A change to a channel, as [`edit`] works it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    /// The settings to write the config from. A setting kept in the Secret stands in with a
    /// valid value of its kind, empty when the Secret has no key for it.
    pub settings: AlertmanagerChannelSettings,
    /// The Secret's values to replace, by key; the other keys keep theirs.
    pub secret: BTreeMap<String, String>,
    /// The config's target annotation after the change, when the change says what it is.
    pub target: Option<String>,
}

const KEPT_URL: &str = "https://kept.invalid";
const KEPT: &str = "kept";

/// The Secret's keys, and those an edit types again.
struct Kept<'a> {
    stored: &'a BTreeSet<String>,
    fresh: BTreeSet<&'static str>,
}

impl Kept<'_> {
    /// `value` when typed; else a stand-in when the Secret has `key`, else empty.
    fn or(&mut self, value: &str, key: &'static str, stand_in: &str) -> String {
        if !value.trim().is_empty() {
            self.fresh.insert(key);
            value.to_owned()
        } else if self.stored.contains(key) {
            stand_in.to_owned()
        } else {
            String::new()
        }
    }
}

/// What changing a channel to `typed` writes, without reading its Secret's values.
///
/// A setting kept in the Secret (a URL, token, password, or ntfy's server and topic) left empty
/// keeps its value, and `stored` names the Secret's keys. ntfy's server and topic are one value,
/// so both are typed again to change either. A new URL needs its own token when one is stored.
///
/// # Errors
///
/// What to fix when the settings are not valid.
pub fn edit(
    typed: &AlertmanagerChannelSettings,
    stored: &BTreeSet<String>,
) -> Result<Edited, String> {
    use AlertmanagerChannelSettings as S;
    let mut kept = Kept {
        stored,
        fresh: BTreeSet::new(),
    };
    let settings = match typed {
        S::Slack { webhook_url } => S::Slack {
            webhook_url: kept.or(webhook_url, "url", KEPT_URL),
        },
        S::Discord { webhook_url } => S::Discord {
            webhook_url: kept.or(webhook_url, "url", KEPT_URL),
        },
        S::Telegram { bot_token, chat_id } => S::Telegram {
            bot_token: kept.or(bot_token, "token", KEPT),
            chat_id: *chat_id,
        },
        S::Email {
            to,
            from,
            smarthost,
            username,
            password,
        } => S::Email {
            to: to.clone(),
            from: from.clone(),
            smarthost: smarthost.clone(),
            username: username.clone(),
            password: kept.or(password, "password", KEPT),
        },
        S::Webhook { url, bearer_token } => S::Webhook {
            url: kept.or(url, "url", KEPT_URL),
            bearer_token: kept.or(bearer_token, "token", KEPT),
        },
        S::Ntfy {
            server,
            topic,
            access_token,
        } => {
            if topic.trim().is_empty() != server.trim().is_empty() {
                return Err("Enter both the server and the topic.".into());
            }
            let topic = kept.or(topic, "url", KEPT);
            S::Ntfy {
                server: if kept.fresh.contains("url") {
                    server.clone()
                } else {
                    String::new()
                },
                topic,
                access_token: kept.or(access_token, "token", KEPT),
            }
        }
    };
    let fresh = kept.fresh;
    if fresh.contains("url") && stored.contains("token") && !fresh.contains("token") {
        return Err("Enter a new token for the new destination.".into());
    }
    if let Some(problem) = settings_problem(&settings) {
        return Err(problem);
    }
    let secret = secret_data(&settings)
        .into_iter()
        .filter(|(key, _)| fresh.contains(key.as_str()))
        .collect();
    let target = match &settings {
        S::Webhook { .. } | S::Ntfy { .. } if !fresh.contains("url") => None,
        S::Slack { .. }
        | S::Discord { .. }
        | S::Telegram { .. }
        | S::Email { .. }
        | S::Webhook { .. }
        | S::Ntfy { .. } => target(&settings),
    };
    Ok(Edited {
        settings,
        secret,
        target,
    })
}

/// The values of a channel's Secret with `settings`, by key.
#[must_use]
pub fn secret_data(settings: &AlertmanagerChannelSettings) -> BTreeMap<String, String> {
    secret_values(settings)
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// The operator's reason, without the URL it read from a Secret: that URL can hold a token.
fn hide_url(reason: String) -> String {
    let Some((head, rest)) = reason.split_once("invalid URL ") else {
        return reason;
    };
    let Some((_, tail)) = rest.split_once(" in key ") else {
        return reason;
    };
    format!("{head}invalid URL (hidden) in key {tail}")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn debug_leaves_the_secrets_out() {
        let settings = AlertmanagerChannelSettings::Webhook {
            url: "https://hooks.example.com/T0K3N".to_owned(),
            bearer_token: "TOKEN-SECRET".to_owned(),
        };
        let shown = format!("{settings:?}");
        assert!(
            !shown.contains("T0K3N") && !shown.contains("TOKEN-SECRET"),
            "{shown}"
        );
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn json_of(object: impl Serialize) -> Value {
        serde_json::to_value(object).unwrap()
    }

    const EVENTS: [AlertmanagerEvent; 2] =
        [AlertmanagerEvent::OutOfMemory, AlertmanagerEvent::CrashLoop];

    #[test]
    fn a_config_names_its_secrets_but_never_holds_them() {
        let settings = AlertmanagerChannelSettings::Webhook {
            url: "https://hooks.example.com/zeabur?key=URL-SECRET".to_owned(),
            bearer_token: "TOKEN-SECRET".to_owned(),
        };
        let config = json_of(config("shop", "ops", &settings, &EVENTS));
        let text = config.to_string();
        assert!(
            !text.contains("URL-SECRET") && !text.contains("TOKEN-SECRET"),
            "{text}"
        );
        assert_eq!(
            config.pointer("/spec/receivers/0/webhook_configs/0/url_secret"),
            Some(&json!({"name": "zeabur-notify-ops", "key": "url"}))
        );
        let written = json_of(secret("shop", "ops", &settings, None));
        assert_eq!(written["stringData"]["token"], "TOKEN-SECRET");
        let shown = json_of(secret("shop", "ops", &settings, Some("(hidden)"))).to_string();
        assert!(!shown.contains("SECRET"), "{shown}");
    }

    #[test]
    fn a_channel_reads_back_as_it_was_made() {
        let settings = AlertmanagerChannelSettings::Ntfy {
            server: String::new(),
            topic: "shop-alerts".to_owned(),
            access_token: String::new(),
        };
        let mut made = json_of(config("shop", "phone", &settings, &EVENTS));
        made["status"] = json!({"updateStatus": "failed", "reason": "bad matcher"});
        let channel = channel(&read(object(made.clone())).unwrap());
        assert_eq!(channel.name, "phone");
        assert_eq!(channel.kind, AlertmanagerChannelKind::Ntfy);
        assert_eq!(channel.target.as_deref(), Some("ntfy.sh"));
        assert_eq!(
            channel.events,
            vec![AlertmanagerEvent::CrashLoop, AlertmanagerEvent::OutOfMemory]
        );
        assert_eq!(channel.status, AlertmanagerChannelStatus::Rejected);
        assert_eq!(channel.reason.as_deref(), Some("bad matcher"));

        let changed = with_events(
            read(object(made)).unwrap(),
            "phone",
            &[AlertmanagerEvent::BuildFailed],
        );
        assert_eq!(
            super::channel(&changed).events,
            vec![AlertmanagerEvent::BuildFailed]
        );
    }

    #[test]
    fn an_edit_replaces_only_the_secrets_typed_again() {
        let stored = BTreeSet::from(["url".to_owned(), "token".to_owned()]);
        let typed = AlertmanagerChannelSettings::Webhook {
            url: String::new(),
            bearer_token: "new-token".to_owned(),
        };
        let edited = edit(&typed, &stored).unwrap();
        assert_eq!(
            edited.secret,
            BTreeMap::from([("token".to_owned(), "new-token".to_owned())])
        );
        assert_eq!(edited.target, None);
        let made = json_of(config("shop", "ops", &edited.settings, &EVENTS))["spec"].to_string();
        assert!(made.contains("authorization"), "{made}");
        assert!(!made.contains("kept"), "{made}");

        let without_token = BTreeSet::from(["url".to_owned()]);
        let kept = edit(
            &AlertmanagerChannelSettings::Webhook {
                url: String::new(),
                bearer_token: String::new(),
            },
            &without_token,
        )
        .unwrap();
        assert!(kept.secret.is_empty());
        assert!(
            !json_of(config("shop", "ops", &kept.settings, &EVENTS))
                .to_string()
                .contains("authorization")
        );

        let nothing = BTreeSet::new();
        assert!(edit(&typed, &nothing).is_err(), "a URL is required");
        let server_only = AlertmanagerChannelSettings::Ntfy {
            server: "https://ntfy.example.com".to_owned(),
            topic: String::new(),
            access_token: String::new(),
        };
        assert!(edit(&server_only, &stored).is_err());
        let moved = AlertmanagerChannelSettings::Ntfy {
            server: "https://ntfy.example.com".to_owned(),
            topic: "shop".to_owned(),
            access_token: "new-token".into(),
        };
        let moved = edit(&moved, &stored).unwrap();
        assert_eq!(
            moved.secret["url"],
            "https://ntfy.example.com/shop?template=alertmanager"
        );
        assert_eq!(moved.target.as_deref(), Some("ntfy.example.com"));
    }

    #[test]
    fn a_new_authenticated_destination_needs_its_own_token() {
        use AlertmanagerChannelSettings as S;
        let keys = BTreeSet::from(["url".into(), "token".into()]);
        let server = "https://notify.example.com";
        let ntfy = |host: &str| S::Ntfy {
            server: host.into(),
            topic: "shop".into(),
            access_token: String::new(),
        };
        assert!(edit(&ntfy(""), &keys).is_err());
        assert!(edit(&ntfy(server), &keys).is_err());
        assert!(edit(&ntfy(server), &BTreeSet::from(["url".into()])).is_ok());
        let webhook = S::Webhook {
            url: server.into(),
            bearer_token: String::new(),
        };
        assert!(edit(&webhook, &keys).is_err());
    }

    #[test]
    fn a_reason_hides_the_url_from_the_secret() {
        assert_eq!(
            hide_url(
                "invalid URL ftp://x/T0K3N in key url from secret zeabur-notify-ops: \
                 unsupported scheme \"ftp\" for URL"
                    .to_owned()
            ),
            "invalid URL (hidden) in key url from secret zeabur-notify-ops: \
             unsupported scheme \"ftp\" for URL"
        );
        assert_eq!(hide_url("bad matcher".to_owned()), "bad matcher");
    }

    #[test]
    fn the_operators_reasons_map_to_what_to_do() {
        let fix = AlertmanagerChannelFix::of;
        assert_eq!(
            fix(
                "unable to fetch secret=\"zeabur-notify-ops\", ns=\"shop\": secrets \"zeabur-notify-ops\" not found"
            ),
            Some(AlertmanagerChannelFix::SecretMissing)
        );
        assert_eq!(
            fix("expected key=\"url\" was not found at object=\"secret/shop/zeabur-notify-ops\""),
            Some(AlertmanagerChannelFix::SecretMissing)
        );
        assert_eq!(
            fix(
                "invalid URL (hidden) in key url from secret zeabur-notify-ops: unsupported scheme \"ftp\" for URL"
            ),
            Some(AlertmanagerChannelFix::Scheme)
        );
        assert_eq!(
            fix("invalid URL (hidden) in key url from secret x: missing host for URL"),
            Some(AlertmanagerChannelFix::Url)
        );
        assert_eq!(
            fix("required field 'chat_id' must be set"),
            Some(AlertmanagerChannelFix::Required)
        );
        assert_eq!(
            fix("smarthost=\"mail.example.com\": port cannot be empty"),
            Some(AlertmanagerChannelFix::Port)
        );
        assert_eq!(fix("bad matcher"), None);
    }

    #[test]
    fn a_rejected_channel_comes_first_in_the_verdict() {
        let channel = |status| AlertmanagerChannel {
            name: "team".to_owned(),
            config: "zeabur-notify-team".to_owned(),
            kind: AlertmanagerChannelKind::Slack,
            target: None,
            events: Vec::new(),
            managed: true,
            status,
            reason: None,
            fix: None,
            fields: BTreeMap::new(),
        };
        let verdict = |statuses: &[AlertmanagerChannelStatus]| {
            let channels: Vec<_> = statuses.iter().copied().map(channel).collect();
            let v = ChannelsVerdict::of(&channels, 0);
            (v.outcome, v.count, v.health)
        };
        assert_eq!(verdict(&[]), (ChannelsOutcome::None, 0, Health::Idle));
        assert_eq!(
            verdict(&[
                AlertmanagerChannelStatus::Active,
                AlertmanagerChannelStatus::Rejected
            ]),
            (ChannelsOutcome::Rejected, 1, Health::Fail)
        );
        assert_eq!(
            verdict(&[AlertmanagerChannelStatus::Waiting]),
            (ChannelsOutcome::Waiting, 1, Health::Idle)
        );
        assert_eq!(
            verdict(&[
                AlertmanagerChannelStatus::Active,
                AlertmanagerChannelStatus::Waiting
            ]),
            (ChannelsOutcome::Ok, 1, Health::Ok)
        );
    }

    #[test]
    fn channels_that_could_not_be_read_leave_the_verdict_unknown_unless_one_is_refused() {
        let channel = |status| AlertmanagerChannel {
            name: "c".to_owned(),
            config: "c".to_owned(),
            kind: AlertmanagerChannelKind::Slack,
            target: None,
            events: Vec::new(),
            managed: true,
            status,
            reason: None,
            fix: None,
            fields: BTreeMap::new(),
        };
        let verdict = |statuses: &[AlertmanagerChannelStatus], unread| {
            let channels: Vec<_> = statuses.iter().copied().map(channel).collect();
            let v = ChannelsVerdict::of(&channels, unread);
            (v.outcome, v.count, v.health)
        };
        let unknown = |count| (ChannelsOutcome::Unknown, count, Health::Warn);
        assert_eq!(verdict(&[], 1), unknown(1));
        assert_eq!(verdict(&[AlertmanagerChannelStatus::Active], 2), unknown(2));
        assert_eq!(
            verdict(&[AlertmanagerChannelStatus::Rejected], 1),
            (ChannelsOutcome::Rejected, 1, Health::Fail)
        );
        assert_eq!(
            verdict(&[AlertmanagerChannelStatus::Waiting], 1),
            (ChannelsOutcome::Waiting, 1, Health::Idle)
        );
    }

    #[test]
    fn a_route_takes_the_chosen_events_and_only_its_own_tests() {
        let settings = AlertmanagerChannelSettings::Slack {
            webhook_url: "https://hooks.slack.com/services/x".to_owned(),
        };
        let config = json_of(config("shop", "team", &settings, &EVENTS));
        assert_eq!(
            config.pointer("/spec/route/matchers"),
            Some(&json!([
                "zeabur_event=~\"crash-loop|out-of-memory|test\"",
                "zeabur_channel=~\"|team\""
            ]))
        );
    }

    #[test]
    fn a_stored_channel_drops_events_zeabur_no_longer_sends() {
        let settings = AlertmanagerChannelSettings::Slack {
            webhook_url: "https://hooks.slack.com/services/x".to_owned(),
        };
        let mut stored = json_of(config("shop", "team", &settings, &EVENTS));
        stored["spec"]["route"]["matchers"][0] =
            json!("zeabur_event=~\"crash-loop|deploy-failed|test\"");
        let channel = channel(&read(object(stored.clone())).unwrap());
        assert_eq!(channel.events, vec![AlertmanagerEvent::CrashLoop]);

        let saved = with_events(read(object(stored)).unwrap(), "team", &channel.events);
        assert_eq!(
            saved.spec.route.matchers[0],
            "zeabur_event=~\"crash-loop|test\""
        );
    }

    #[test]
    fn a_config_zeabur_did_not_make_is_shown_without_events() {
        let other = object(json!({
            "apiVersion": "operator.victoriametrics.com/v1beta1",
            "kind": "VMAlertmanagerConfig",
            "metadata": {"name": "pager", "namespace": "shop"},
            "spec": {"route": {"receiver": "p"}, "receivers": [{"name": "p", "pagerduty_configs": [{}]}]},
            "status": {"updateStatus": "operational"}
        }));
        let channel = channel(&read(other).unwrap());
        assert!(!channel.managed);
        assert_eq!(channel.kind, AlertmanagerChannelKind::Other);
        assert_eq!(channel.events, Vec::new());
        assert_eq!(channel.status, AlertmanagerChannelStatus::Active);
    }

    #[test]
    fn a_config_without_its_route_does_not_read() {
        let broken = object(json!({
            "apiVersion": "operator.victoriametrics.com/v1beta1",
            "kind": "VMAlertmanagerConfig",
            "metadata": {"name": "pager", "namespace": "shop"},
            "spec": {"receivers": []}
        }));
        let error = read(broken).unwrap_err();
        assert_eq!(error.name, "pager");
        assert!(error.error.contains("route"), "{}", error.error);
    }

    #[test]
    fn a_channel_of_an_unknown_kind_is_shown_as_other() {
        let unknown = object(json!({
            "apiVersion": "operator.victoriametrics.com/v1beta1",
            "kind": "VMAlertmanagerConfig",
            "metadata": {"name": "zeabur-notify-pager", "namespace": "shop",
                "labels": {CHANNEL_LABEL: "pager"},
                "annotations": {KIND_ANNOTATION: "pigeon"}},
            "spec": {"route": {"receiver": "p"}, "receivers": [{"name": "p", "webhook_configs": [{}]}]},
            "status": {"updateStatus": "operational"}
        }));
        assert_eq!(
            channel(&read(unknown).unwrap()).kind,
            AlertmanagerChannelKind::Other
        );
    }

    #[test]
    fn requests_are_checked_before_anything_is_written() {
        let slack = |url: &str| AlertmanagerChannelSettings::Slack {
            webhook_url: url.to_owned(),
        };
        let ok = slack("https://hooks.slack.com/services/x");
        let project = &AlertmanagerEvent::PROJECT;
        assert_eq!(problem("team", &EVENTS, project, Some(&ok)), None);
        assert!(problem("Team", &EVENTS, project, Some(&ok)).is_some());
        assert!(problem(&"a".repeat(NAME_MAX + 1), &EVENTS, project, Some(&ok)).is_some());
        assert!(problem("team", &[], project, Some(&ok)).is_some());
        assert!(
            problem(
                "team",
                &[AlertmanagerEvent::NodeNotReady],
                project,
                Some(&ok)
            )
            .is_some()
        );
        assert!(problem("team", &EVENTS, project, Some(&slack("http://x"))).is_some());
        assert!(
            test_job_name(&"a".repeat(NAME_MAX), 9_999_999_999).len() <= 63,
            "a Job name must fit in a label value"
        );
    }
}
