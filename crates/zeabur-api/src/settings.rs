//! Zeabur's own settings: the metrics store, the cluster's name and the domains new URLs are
//! suggested under ([`domains`]).
//!
//! # Where a setting is kept
//!
//! A setting has a default the server is started with (`ZEABUR_METRICS_SERVICE`), and a
//! person's choice, kept in the ConfigMap `zeabur-settings` in the namespace Zeabur runs in. The
//! ConfigMap is read and written as the person, like everything else, so RBAC decides who may
//! change a setting: whoever may update that ConfigMap (and create it, the first time), in
//! practice the administrators of Zeabur's namespace. Reading it needs `get` on it, which
//! Zeabur's chart grants to everyone signed in (`metricsStore.everyoneReads`; Zeabur itself still
//! has no rights of its own). Where it cannot be read, the default applies and the answer names
//! the refusal, so the interface can say which store it asked and why.
//!
//! Zeabur on a person's own computer (`zeaburctl ui`) runs in no namespace and keeps no
//! settings: the default is all there is, and a change is refused with the way to set it.
//!
//! # The metrics store
//!
//! A Service port that serves the Prometheus HTTP API, as `namespace/name:port`, that usage
//! history, node disk and volume use (`crate::cluster::disks`) are read from, as the person, who
//! needs `get` on its `services/proxy`. Zeabur in the cluster reads the default store at its
//! Service's address after asking kube-apiserver whether the person has that right
//! (`store::store_text`); other stores, and every store on a person's computer, are read through
//! kube-apiserver's service proxy (see `zeabur_kube::Cluster::proxy_get`). The default is where
//! Zeabur's recommendation installs VictoriaMetrics: the operator names a `VMSingle`'s Service
//! `vmsingle-<name>`, and the k8s-stack chart names its `VMSingle` after the release
//! (`vm-victoria-metrics-k8s-stack`), on port 8428, as the chart's own rendering shows
//! (`fixtures/charts/metrics__victoria-metrics.yaml`).
//!
//! `GET` says which Service is in use, where it came from, whether it answers and whether the
//! person may change it; `PUT` changes it (`null`: back to the default).
//!
//! # The cluster's name
//!
//! What the interface calls the cluster (see [`cluster_name`]). The chart's `clusterName`
//! (`ZEABUR_CLUSTER_NAME`) is the default; a name chosen in the settings replaces it.
//!
//! # Public addresses
//!
//! The DNS records a domain should have and kube-apiserver's address, where the cluster's own
//! objects do not say them (see [`public_addresses`]).

pub mod cluster_name;
pub mod domains;
pub mod public_addresses;
pub mod sign_in;

use zeabur_kube::ServicePort;

/// The ConfigMap people's settings are kept in, in Zeabur's namespace.
pub const CONFIG_MAP: &str = "zeabur-settings";

/// The ConfigMap's key for the metrics store.
pub const METRICS_STORE_KEY: &str = "metrics-store";

/// The ConfigMap's key for the cluster's name.
pub const CLUSTER_NAME_KEY: &str = "cluster-name";

/// The ConfigMap's key for the domains new URLs are suggested under, one per line.
pub const DOMAIN_SUFFIXES_KEY: &str = "domain-suffixes";

/// The ConfigMap's key for the addresses people reach the cluster on, as JSON (see
/// [`public_addresses`]).
pub const PUBLIC_ADDRESSES_KEY: &str = "public-addresses";

/// Zeabur's settings as the server was started: the defaults, and where people's choices are
/// kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The metrics store when no one has chosen another.
    pub metrics_store: ServicePort,
    /// The log store (VictoriaLogs) log history is read from when Zeabur has no Zeabur Proxy.
    pub logs_store: ServicePort,
    /// The namespace whose `zeabur-settings` ConfigMap keeps people's choices; `None` when
    /// Zeabur runs on a person's computer, where they cannot be changed.
    pub namespace: Option<String>,
    /// The debug container's and the tools pod's images and limits.
    pub terminal: TerminalSettings,
    /// The cluster's name the server was started with (`ZEABUR_CLUSTER_NAME`).
    pub cluster_name: Option<String>,
    /// The host of the URL people open Zeabur at, when the server was started with one.
    pub public_host: Option<String>,
    /// The URL people open Zeabur at (`--public-url`), without a trailing slash, when the server
    /// was started with one: the base of the links Zeabur writes into objects.
    pub public_url: Option<String>,
    /// Where Zeabur Identity keeps its people (see [`crate::members`]).
    pub identity: IdentitySettings,
    /// The issuer's page where people manage how they sign in, as the server was started with it
    /// (`--account-url`); `None`: the issuer's passkey endpoints say (see [`crate::account`]).
    pub account_url: Option<String>,
    /// How a new service's public URL is made.
    pub domains: DomainSettings,
    /// Where a service deployed from Git keeps its images.
    pub builds: BuildSettings,
    /// A PEM bundle trusted on top of the platform's roots by every HTTPS connection Zeabur
    /// makes from the API: to registries, object stores and GitHub (`--extra-ca-file`); `None`:
    /// the platform's roots only.
    pub trusted_ca: Option<Vec<u8>>,
    /// The GitHub the cluster's GitHub App is made on (see [`crate::cluster::github_app`]).
    pub github: GitHubSettings,
    /// Where Zeabur reaches the registry to push an uploaded folder, as `host:port` or a URL,
    /// when that is not the host the upload Secret names: the port-forward of `zeaburctl up` in
    /// local mode.
    pub upload_address: Option<String>,
    /// Zeabur's own Deployment in `namespace` (`ZEABUR_DEPLOYMENT`), read to tell how Zeabur was
    /// installed; `None`: not known.
    pub deployment: Option<String>,
    /// Whether Zeabur checks GitHub for a newer release (see [`crate::cluster::upgrade`]): the
    /// chart's `updateCheck.enabled`, off under `DO_NOT_TRACK`.
    pub update_check: bool,
    /// Where Zeabur reads Zeabur Catalog's API (`ZEABUR_CATALOG_URL`), an `https://` URL ending
    /// in `/`.
    pub catalog_url: String,
    /// Whether Zeabur reads the templates of `catalog_url` (see [`crate::cluster::catalog`]):
    /// the chart's `templateFetch.enabled`. `false`: Zeabur offers no templates.
    pub template_fetch: bool,
}

/// The GitHub the cluster's GitHub App is made on: github.com by default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubSettings {
    /// Where people open GitHub, `https://github.com`.
    pub web_url: String,
    /// Its REST API, `https://api.github.com`.
    pub api_url: String,
}

impl GitHubSettings {
    /// The origin of [`web_url`](Self::web_url), `https://github.com`: what the page that sends
    /// the manifest may post to. `None` when `web_url` is not an `https` or `http` URL of a host.
    #[must_use]
    pub fn web_origin(&self) -> Option<String> {
        let (scheme, rest) = self.web_url.split_once("://")?;
        let authority = rest.split('/').next().unwrap_or_default();
        let host_chars = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':');
        (matches!(scheme, "https" | "http")
            && !authority.is_empty()
            && authority.chars().all(host_chars))
        .then(|| format!("{scheme}://{authority}"))
    }
}

/// github.com's REST API.
pub const GITHUB_API: &str = "https://api.github.com";

impl Default for GitHubSettings {
    fn default() -> Self {
        Self {
            web_url: "https://github.com".to_owned(),
            api_url: GITHUB_API.to_owned(),
        }
    }
}

/// How a new service's public URL is made, as an administrator installed Zeabur (the chart's
/// `domains`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DomainSettings {
    /// The domains a new URL is suggested under, as `<service>-<project>.<suffix>`, the first by
    /// default; a wildcard DNS record sends each to the cluster's ingress. Empty: people type the
    /// whole host. The list chosen on the cluster page, when there is one (see [`domains`]). A
    /// sslip.io or nip.io address is written with dashes (`203-0-113-7.sslip.io`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suffixes: Vec<String>,
    /// The cert-manager `ClusterIssuer` a new URL's certificate comes from. `None`: a new URL
    /// is HTTP only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_issuer: Option<String>,
}

/// Where a service deployed from Git keeps its images, as an administrator installed Zeabur (the
/// chart's `builds`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuildSettings {
    /// The registry Zeabur Builder pushes to and nodes pull from, such as `zot.zot.svc:5000`; a
    /// new service's images are `<registry>/<project>/<service>`. `None`: services are not
    /// deployed from Git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
}

/// Where Zeabur Identity keeps its people, and the address its setup links open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentitySettings {
    /// The namespace of its `User`, `Credential`, `Invitation` and `Grant` objects.
    pub namespace: String,
    /// Its issuer URL (`https://identity.example.com`), which setup links start with; `None`
    /// where the server was not started with one, and the Identity Deployment's is read instead.
    pub issuer: Option<String>,
    /// Whether the chart's member roles are installed, so members can be given Developer or
    /// Viewer in chosen projects (see [`crate::members::access`]).
    pub project_roles: bool,
}

impl Default for IdentitySettings {
    fn default() -> Self {
        Self {
            namespace: crate::members::DEFAULT_NAMESPACE.to_owned(),
            issuer: None,
            project_roles: false,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            metrics_store: default_metrics_store(),
            logs_store: default_logs_store(),
            namespace: None,
            terminal: TerminalSettings::default(),
            cluster_name: None,
            public_host: None,
            public_url: None,
            identity: IdentitySettings::default(),
            account_url: None,
            domains: DomainSettings::default(),
            builds: BuildSettings::default(),
            trusted_ca: None,
            github: GitHubSettings::default(),
            upload_address: None,
            deployment: None,
            update_check: false,
            catalog_url: zeabur_catalog::api::DEFAULT_URL.to_owned(),
            template_fetch: true,
        }
    }
}

/// The busybox 1.37.0 image index (`linux/amd64`, `linux/arm64` and others), by digest.
pub const DEBUG_IMAGE: &str = "docker.io/library/busybox:1.37.0@sha256:bdf57e528e45e4433820e045b29b4597825a1c9e38353532d90a01445013f82e";

/// The `alpine/k8s` 1.36.5 image index (`linux/amd64`, `linux/arm64`), by digest: `kubectl`
/// 1.36.5, `helm` and a busybox shell on Alpine.
pub const TOOLS_IMAGE: &str = "docker.io/alpine/k8s:1.36.5@sha256:094adf64cdc4827377cdbe7ea5747472ce115f9fbc64a4e35970ec66777f9a00";

/// The namespace of every tools pod, which only Zeabur's own service account and cluster
/// administrators use.
pub const TERMINAL_NAMESPACE: &str = "zeabur-terminals";

/// What the debug container and the tools pod are made from (see `zeabur_plan::terminal` and the
/// `tools` module), from the chart's `terminal` values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSettings {
    /// The debug container's image; it needs `sh`.
    pub debug_image: String,
    /// The tools pod's image; it needs `sh`, `sleep`, `kubectl` and `helm`.
    pub tools_image: String,
    /// The namespace every tools pod goes in.
    pub namespace: String,
    /// Zeabur's own service account token, which may use pods in `namespace` only; `None`
    /// (local mode, tests): no tools terminal.
    pub token_file: Option<std::path::PathBuf>,
    /// How long a tools pod may run at most, in seconds (`activeDeadlineSeconds`).
    pub tools_deadline_seconds: i64,
    /// How long after its last terminal closes a tools pod is deleted, for a reconnect.
    pub tools_grace: std::time::Duration,
    /// The tools container's requests and limits.
    pub tools_resources: zeabur_plan::terminal::ToolsResources,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            debug_image: DEBUG_IMAGE.to_owned(),
            tools_image: TOOLS_IMAGE.to_owned(),
            namespace: TERMINAL_NAMESPACE.to_owned(),
            token_file: None,
            tools_deadline_seconds: 30 * 60,
            tools_grace: std::time::Duration::from_mins(1),
            tools_resources: zeabur_plan::terminal::ToolsResources::default(),
        }
    }
}

/// Where Zeabur's recommendation installs VictoriaMetrics (see the module documentation).
#[must_use]
pub fn default_metrics_store() -> ServicePort {
    ServicePort {
        namespace: "observability".to_owned(),
        name: "vmsingle-vm-victoria-metrics-k8s-stack".to_owned(),
        port: "8428".to_owned(),
    }
}

/// Where Zeabur's recommendation installs VictoriaLogs.
#[must_use]
pub fn default_logs_store() -> ServicePort {
    ServicePort {
        namespace: "observability".to_owned(),
        name: "vlsingle-victoria-logs".to_owned(),
        port: "9428".to_owned(),
    }
}

/// A Service port from `namespace/name:port`.
///
/// The namespace and the name are DNS labels, the port a number (1 to 65535) or a port name (an
/// IANA service name: at most 15 lower-case letters, digits and `-`, with a letter, not starting
/// or ending with `-`) [k8s-service-port].
///
/// # Errors
///
/// What is wrong with `text`, to show the person.
///
/// [k8s-service-port]: https://kubernetes.io/docs/reference/kubernetes-api/service-resources/service-v1/#ServiceSpec
pub fn parse_service_port(text: &str) -> Result<ServicePort, String> {
    let shape = || format!("{text:?} is not a Service port: write it as namespace/name:port.");
    let (namespace, rest) = text.trim().split_once('/').ok_or_else(shape)?;
    let (name, port) = rest.split_once(':').ok_or_else(shape)?;
    for (what, value) in [("namespace", namespace), ("Service name", name)] {
        if !zeabur_core::dns::is_dns_label(value) {
            return Err(format!(
                "The {what} {value:?} is not a Kubernetes name (lower-case letters, digits and -)."
            ));
        }
    }
    let number = port.parse::<u16>().is_ok_and(|n| n > 0);
    let named = !port.is_empty()
        && port.len() <= 15
        && port
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && port.bytes().any(|b| b.is_ascii_lowercase())
        && !port.starts_with('-')
        && !port.ends_with('-')
        && !port.contains("--");
    if !(number || named) {
        return Err(format!(
            "The port {port:?} is neither a number from 1 to 65535 nor a port name."
        ));
    }
    Ok(ServicePort {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        port: port.to_owned(),
    })
}

/// A Service port, from its in-cluster address, such as the build registry `zot.zot.svc:5000`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceAddress {
    /// The Service's namespace.
    pub namespace: String,
    /// The Service's name.
    pub name: String,
    /// The Service port.
    pub port: u16,
}

impl ServiceAddress {
    /// `<name>.<namespace>.svc[.cluster.local][:port]` (port 443 when left out); `None` for
    /// another address.
    #[must_use]
    pub fn parse(address: &str) -> Option<Self> {
        let address = address.strip_prefix("https://").unwrap_or(address);
        let (host, port) = match address.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (address, 443),
        };
        let host = host.strip_suffix(".cluster.local").unwrap_or(host);
        let mut labels = host.strip_suffix(".svc")?.split('.');
        let (Some(name), Some(namespace), None) = (labels.next(), labels.next(), labels.next())
        else {
            return None;
        };
        (!name.is_empty() && !namespace.is_empty()).then(|| Self {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            port,
        })
    }
}

impl std::fmt::Display for ServiceAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}:{}", self.namespace, self.name, self.port)
    }
}

/// The most characters a cluster's name may have.
pub const CLUSTER_NAME_MAX: usize = 63;

/// A cluster's name as a person or the chart's values wrote it: trimmed, at most
/// [`CLUSTER_NAME_MAX`] characters, no control characters.
///
/// # Errors
///
/// What is wrong with `text`, to show the person.
pub fn parse_cluster_name(text: &str) -> Result<String, String> {
    let name = text.trim();
    if name.is_empty() {
        return Err("A cluster's name must not be empty.".to_owned());
    }
    if name.chars().count() > CLUSTER_NAME_MAX {
        return Err(format!(
            "Choose a name with at most {CLUSTER_NAME_MAX} characters."
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("A cluster's name must be on one line, without control characters.".to_owned());
    }
    Ok(name.to_owned())
}

pub use store::{MetricsStoreChange, MetricsStoreSetting, SettingSource, StoreState};
pub(crate) use store::{
    Proxied, ProxyFailure, StoreRead, can_change, metrics_store, proxy_refusal, read_stored,
    store_get, store_text, write_key,
};

pub(crate) mod store {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use axum::extract::State;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use utoipa::ToSchema;
    use zeabur_core::problem::{Denied, Kind, Problem, Status, StatusDetails};
    use zeabur_kube::k8s_openapi::api::core::v1::ConfigMap;
    use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
    use zeabur_kube::{
        Cluster, ClusterError, ClusterExt as _, ObjectTarget, ServicePort, WriteBody, WriteRequest,
    };
    use zeabur_model::{AccessReview, ObjectReference};

    use super::{CONFIG_MAP, METRICS_STORE_KEY, Settings, parse_service_port};
    use crate::error::{ApiError, Problems, read_problem};
    use crate::extract::Json;
    use crate::handlers::{AppState, Person};
    use crate::services::direct::{Read, ServiceHttp};

    /// Where the metrics store in use comes from.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
    #[serde(rename_all = "kebab-case")]
    pub enum SettingSource {
        /// What the server was started with.
        Default,
        /// A person's choice, kept in the settings ConfigMap.
        Setting,
    }

    /// Whether the metrics store answered, as the person. An open set.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
    #[serde(rename_all = "kebab-case")]
    pub enum StoreState {
        /// It answered.
        Available,
        /// There is no such Service, or it does not serve the Prometheus HTTP API (`404`).
        NotConfigured,
        /// The person may not reach it through the service proxy (`403`).
        Unreadable,
        /// It is there but did not answer: no ready pod (`503`), an error, or an answer that is
        /// not the API's.
        Unavailable,
    }

    /// The metrics store in use, as one request sees it.
    #[derive(Debug, Clone)]
    pub(crate) struct Store {
        pub(crate) service: ServicePort,
        pub(crate) source: SettingSource,
        /// The settings ConfigMap, when it could not be read.
        pub(crate) errors: Option<Status>,
        /// The settings ConfigMap's `resourceVersion` and data, when it exists.
        pub(crate) stored: Option<ConfigMap>,
    }

    fn config_map(namespace: &str, name: &str) -> ObjectTarget {
        ObjectTarget {
            api_version: "v1".to_owned(),
            kind: "ConfigMap".to_owned(),
            plural: "configmaps".to_owned(),
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        }
    }

    /// The settings ConfigMap as one person reads it.
    #[derive(Debug, Clone, Default)]
    pub(crate) struct Stored {
        /// The ConfigMap, when it exists and could be read.
        pub(crate) object: Option<ConfigMap>,
        /// The refusal, when it could not be read.
        pub(crate) errors: Option<Status>,
    }

    impl Stored {
        /// The text kept under `key`.
        pub(crate) fn get(&self, key: &str) -> Option<&str> {
            self.object
                .as_ref()?
                .data
                .as_ref()?
                .get(key)
                .map(String::as_str)
        }
    }

    /// The settings ConfigMap, read as the person; nothing where Zeabur keeps no settings. A
    /// refusal is kept to say so; another failure reads as no ConfigMap.
    pub(crate) async fn read_stored(cluster: &dyn Cluster, settings: &Settings) -> Stored {
        let Some(namespace) = &settings.namespace else {
            return Stored::default();
        };
        read_config_map(cluster, namespace, CONFIG_MAP).await
    }

    /// The ConfigMap `name` in `namespace`, read as the person. A refusal is kept to say so;
    /// another failure reads as no ConfigMap.
    pub(crate) async fn read_config_map(
        cluster: &dyn Cluster,
        namespace: &str,
        name: &str,
    ) -> Stored {
        match cluster.find::<ConfigMap>(Some(namespace), name).await {
            Ok(object) => Stored {
                object,
                errors: None,
            },
            Err(error) => Stored {
                object: None,
                errors: error.into_unreadable("configmaps").ok().map(Into::into),
            },
        }
    }

    /// The metrics store for this person: the setting when the ConfigMap holds a valid one, else
    /// the default. A refused or failed read of the ConfigMap falls back to the default too, and
    /// a refusal is kept to say so.
    pub(crate) async fn metrics_store(cluster: &dyn Cluster, settings: &Settings) -> Store {
        let stored = read_stored(cluster, settings).await;
        let chosen = stored
            .get(METRICS_STORE_KEY)
            .and_then(|text| parse_service_port(text).ok());
        Store {
            source: if chosen.is_some() {
                SettingSource::Setting
            } else {
                SettingSource::Default
            },
            service: chosen.unwrap_or_else(|| settings.metrics_store.clone()),
            errors: stored.errors,
            stored: stored.object,
        }
    }

    /// Whether the person may write the settings ConfigMap (`patch` it, or `create` it when
    /// `exists` is false), as far as their RBAC rules in Zeabur's namespace tell.
    pub(crate) async fn can_change(
        cluster: &dyn Cluster,
        settings: &Settings,
        exists: bool,
    ) -> AccessReview {
        let Some(namespace) = &settings.namespace else {
            return AccessReview::denied();
        };
        can_change_config_map(cluster, namespace, CONFIG_MAP, exists).await
    }

    /// Whether the person may change the ConfigMap `name` in `namespace`, or create it when it
    /// does not exist, from one `SelfSubjectAccessReview`.
    pub(crate) async fn can_change_config_map(
        cluster: &dyn Cluster,
        namespace: &str,
        name: &str,
        exists: bool,
    ) -> AccessReview {
        let verb = if exists { "patch" } else { "create" };
        // Creating has no name to authorise yet.
        let request = Denied::new(
            verb,
            "",
            "configmaps",
            Some(namespace),
            exists.then_some(name),
        );
        cluster.review_access(&request).await.into()
    }

    /// Keeps `value` under `key` in the settings ConfigMap of `namespace` (removes the key for
    /// `None`), as the person, from the ConfigMap as `stored` read it.
    pub(crate) async fn write_key(
        cluster: &dyn Cluster,
        namespace: &str,
        stored: Option<&ConfigMap>,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), ApiError> {
        write_config_map_key(cluster, namespace, CONFIG_MAP, stored, key, value).await
    }

    /// [`write_key`] for the ConfigMap `name`.
    pub(crate) async fn write_config_map_key(
        cluster: &dyn Cluster,
        namespace: &str,
        name: &str,
        stored: Option<&ConfigMap>,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), ApiError> {
        let Some(body) = write_body(name, stored, key, value) else {
            return Ok(());
        };
        let verb = match &body {
            WriteBody::Create(_) | WriteBody::CreateAs { .. } => "create",
            WriteBody::JsonPatch(_)
            | WriteBody::MergePatch(_)
            | WriteBody::Apply(_)
            | WriteBody::ApplyAs { .. }
            | WriteBody::Delete(_)
            | WriteBody::EphemeralContainers(_) => "patch",
        };
        let request = WriteRequest {
            target: config_map(namespace, name),
            body,
            dry_run: false,
        };
        cluster.write(&request).await.map(|_| ()).map_err(|error| {
            // The `test` of the version read failed: someone changed the settings meanwhile.
            if matches!(&error, ClusterError::Status(status) if status.code == 422) {
                return ApiError::from(Problem::new(
                    Kind::Conflict,
                    "Someone changed the settings after you loaded them. Load them again, then \
                     make your change.",
                ));
            }
            let refused = Denied::new(
                verb,
                "",
                "configmaps",
                Some(namespace),
                (verb == "patch").then_some(name),
            );
            read_problem(error, "the settings ConfigMap", refused)
        })
    }

    /// What a `GET` through the proxy gave: the answer, or the state it means and kube-apiserver's
    /// (or the store's) words.
    ///
    /// `Answer` is a raw wire format and an edge: the store's JSON as the proxy returned it, which
    /// `zeabur_modules::prometheus_api` decodes.
    #[expect(
        clippy::disallowed_types,
        reason = "the store's JSON as the proxy returned it, which `zeabur_modules::prometheus_api` decodes"
    )]
    pub(crate) enum Proxied {
        Answer(Value),
        Failed {
            state: StoreState,
            status: Option<Status>,
            message: String,
        },
    }

    /// Why a read through the proxy gave no answer: the state it means, kube-apiserver's status
    /// when it answered, and the words.
    pub(crate) struct ProxyFailure {
        pub(crate) state: StoreState,
        pub(crate) status: Option<Status>,
        pub(crate) message: String,
    }

    /// How a store is read: at its Service's address from inside the cluster, or through
    /// kube-apiserver's service proxy. Both as the person, who needs `get` on the Service's
    /// `services/proxy`.
    #[derive(Clone, Copy)]
    pub(crate) struct StoreRead<'a> {
        pub(crate) cluster: &'a dyn Cluster,
        pub(crate) service: &'a ServicePort,
        /// The client for the Service's address: Zeabur runs in the cluster and this is the
        /// default store, the one the cluster suggestion `store-open` fences.
        pub(crate) direct: Option<&'a dyn ServiceHttp>,
    }

    impl Store {
        /// How this store is read: at its address when it is the default and Zeabur runs in the
        /// cluster (`direct`), else through the service proxy.
        pub(crate) fn read<'a>(
            &'a self,
            cluster: &'a dyn Cluster,
            direct: Option<&'a Arc<dyn ServiceHttp>>,
        ) -> StoreRead<'a> {
            StoreRead {
                cluster,
                service: &self.service,
                direct: direct
                    .filter(|_| self.source == SettingSource::Default)
                    .map(AsRef::as_ref),
            }
        }
    }

    /// The failure a kube-apiserver error means.
    fn failure(error: ClusterError) -> ProxyFailure {
        match error {
            ClusterError::Status(status) => ProxyFailure {
                state: if status.is_refusal() {
                    StoreState::Unreadable
                } else if status.is_not_found() {
                    StoreState::NotConfigured
                } else {
                    StoreState::Unavailable
                },
                message: status.message.clone(),
                status: Some(status),
            },
            ClusterError::Transport(message) | ClusterError::Decode(message) => ProxyFailure {
                state: StoreState::Unavailable,
                status: None,
                message,
            },
            // A store whose Service name no object can have: there is no such store.
            ClusterError::InvalidName(message) => ProxyFailure {
                state: StoreState::NotConfigured,
                status: None,
                message,
            },
        }
    }

    /// `GET path_and_query` of the store, as the person: its body.
    ///
    /// At the Service's address, a `SelfSubjectAccessReview` first asks whether the person may
    /// `get` the Service's `services/proxy`, under the name kube-apiserver's proxy path gives it
    /// (`name:port`) [k8s-request-info], so the same people read the store either way. A named
    /// port has no address to connect to, so that store is read through the proxy.
    ///
    /// [k8s-request-info]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/request/requestinfo.go
    pub(crate) async fn store_text(
        read: StoreRead<'_>,
        path_and_query: &str,
    ) -> Result<String, ProxyFailure> {
        let StoreRead {
            cluster,
            service,
            direct,
        } = read;
        let (Some(direct), Ok(port)) = (direct, service.port.parse::<u16>()) else {
            return cluster
                .proxy_get(service, path_and_query)
                .await
                .map_err(failure);
        };
        let name = format!("{}:{}", service.name, service.port);
        let right = Denied::new(
            "get",
            "",
            "services/proxy",
            Some(&service.namespace),
            Some(&name),
        );
        if !cluster.review_access(&right).await.map_err(failure)? {
            let message = format!(
                "services \"{name}\" is forbidden: you may not get services/proxy in the \
                 namespace \"{}\"",
                service.namespace
            );
            return Err(ProxyFailure {
                state: StoreState::Unreadable,
                status: Some(Status::forbidden("", "services", message.clone())),
                message,
            });
        }
        match direct.get(service, port, path_and_query).await {
            Read::Answer(200..=299, body) => {
                String::from_utf8(body).map_err(|error| ProxyFailure {
                    state: StoreState::Unavailable,
                    status: None,
                    message: error.to_string(),
                })
            }
            Read::Answer(status, body) => Err(ProxyFailure {
                // As through the proxy: a store that has no such path is not the API's.
                state: if status == 404 {
                    StoreState::NotConfigured
                } else {
                    StoreState::Unavailable
                },
                status: None,
                message: format!(
                    "The store answered {status}: {}",
                    String::from_utf8_lossy(&body)
                        .chars()
                        .take(200)
                        .collect::<String>()
                ),
            }),
            Read::NoService(message) => Err(ProxyFailure {
                state: StoreState::NotConfigured,
                status: None,
                message,
            }),
            Read::Failed(message) => Err(ProxyFailure {
                state: StoreState::Unavailable,
                status: None,
                message,
            }),
        }
    }

    /// `GET path_and_query` of the store, as the person: its JSON.
    pub(crate) async fn store_get(read: StoreRead<'_>, path_and_query: &str) -> Proxied {
        match store_text(read, path_and_query).await {
            Ok(text) => serde_json::from_str(&text).map_or_else(
                |error| Proxied::Failed {
                    state: StoreState::Unavailable,
                    status: None,
                    message: error.to_string(),
                },
                Proxied::Answer,
            ),
            Err(ProxyFailure {
                state,
                status,
                message,
            }) => Proxied::Failed {
                state,
                status,
                message,
            },
        }
    }

    /// The part of a Prometheus HTTP API answer the probe reads.
    #[derive(Deserialize)]
    struct ProbeAnswer {
        status: String,
    }

    /// Whether the store answers its probe (`/api/v1/status/buildinfo`), and the refusal or the
    /// words of a failure.
    pub(crate) async fn probe(read: StoreRead<'_>) -> (StoreState, Option<Status>, Option<String>) {
        let path = zeabur_modules::prometheus_api::PROMETHEUS_HTTP.probe;
        match store_get(read, path).await {
            Proxied::Answer(answer)
                if ProbeAnswer::deserialize(&answer).is_ok_and(|a| a.status == "success") =>
            {
                (StoreState::Available, None, None)
            }
            Proxied::Answer(_) => (
                StoreState::Unavailable,
                None,
                Some("The Service answered, but not as the Prometheus HTTP API.".to_owned()),
            ),
            Proxied::Failed {
                state,
                status,
                message,
            } => {
                let refusal = (state == StoreState::Unreadable)
                    .then_some(status)
                    .flatten()
                    .map(|status| proxy_refusal(read.service, status));
                (state, refusal, Some(message))
            }
        }
    }

    /// A refused proxy read, as an unreadable entry naming the Service.
    pub(crate) fn proxy_refusal(service: &ServicePort, status: Status) -> Status {
        let details = StatusDetails {
            name: service.name.clone(),
            kind: "services/proxy".to_owned(),
            ..status.details.as_deref().cloned().unwrap_or_default()
        };
        status.with_details(details)
    }

    /// The metrics store setting.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
    #[serde(rename_all = "camelCase")]
    pub struct MetricsStoreSetting {
        /// `settings/metrics-store`.
        pub id: String,
        /// The Service port in use, `namespace/name:port`.
        pub service: String,
        /// What the server was started with (`ZEABUR_METRICS_SERVICE`).
        pub default: String,
        /// Where `service` comes from.
        pub source: SettingSource,
        /// The ConfigMap a change is kept in; absent where Zeabur keeps no settings (on a
        /// person's computer).
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stored_in: Option<ObjectReference>,
        /// Whether the person may change it, as far as their RBAC rules in that namespace tell.
        pub can_change: AccessReview,
        /// Whether the store answers, as the person.
        pub state: StoreState,
        /// kube-apiserver's or the store's words when it does not.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub message: Option<String>,
        /// What could not be read: the settings ConfigMap, or the store through the proxy.
        pub errors: Vec<Status>,
    }

    /// A change of the metrics store.
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct MetricsStoreChange {
        /// The Service port, `namespace/name:port`; `null` goes back to the default.
        pub service: Option<String>,
    }

    /// The setting as `cluster` sees it, `store` already read.
    async fn view(cluster: &dyn Cluster, app: &AppState, store: Store) -> MetricsStoreSetting {
        let settings = app.settings.as_ref();
        let (state, refused, message) = probe(store.read(cluster, app.store_http.as_ref())).await;
        let can_change = can_change(cluster, settings, store.stored.is_some()).await;
        MetricsStoreSetting {
            id: "settings/metrics-store".to_owned(),
            service: store.service.to_string(),
            default: settings.metrics_store.to_string(),
            source: store.source,
            stored_in: settings.namespace.as_deref().map(|namespace| {
                ObjectReference::complete("v1", "ConfigMap", Some(namespace), CONFIG_MAP)
            }),
            can_change,
            state,
            message,
            errors: store.errors.into_iter().chain(refused).collect(),
        }
    }

    /// The metrics store: which Service history is read from, where that came from, whether it
    /// answers and whether you may change it. Readable by everyone signed in; the store answers
    /// only those allowed `get` on its `services/proxy`.
    #[utoipa::path(get, path = "/api/v1/settings/metrics-store", tag = "settings",
        operation_id = "getMetricsStore",
        responses((status = 200, body = MetricsStoreSetting),
                  Problems<401>))]
    pub(crate) async fn get_setting(
        State(state): State<AppState>,
        Person(cluster): Person,
    ) -> Json<MetricsStoreSetting> {
        let store = metrics_store(cluster.as_ref(), &state.settings).await;
        Json(view(cluster.as_ref(), &state, store).await)
    }

    /// Changes the metrics store, or goes back to the default with `null`, by writing the
    /// settings ConfigMap as you (created the first time). Whoever may update (and
    /// create) the ConfigMap `zeabur-settings` in Zeabur's namespace may do this. Answers with the
    /// setting after the change, with the new store's probe.
    #[utoipa::path(put, path = "/api/v1/settings/metrics-store", tag = "settings",
        operation_id = "setMetricsStore",
        request_body = MetricsStoreChange,
        responses((status = 200, body = MetricsStoreSetting),
                  Problems<400>,
                  Problems<403>,
                  Problems<409>))]
    pub(crate) async fn set(
        State(state): State<AppState>,
        Person(cluster): Person,
        Json(change): Json<MetricsStoreChange>,
    ) -> Result<Json<MetricsStoreSetting>, ApiError> {
        let Some(namespace) = state.settings.namespace.clone() else {
            return Err(ApiError::from(Problem::new(
                Kind::BadRequest,
                "Zeabur runs on this computer and keeps no settings. To read history from \
                 another store, start it with --metrics-service namespace/name:port.",
            )));
        };
        let service = change
            .service
            .as_deref()
            .map(parse_service_port)
            .transpose()
            .map_err(|detail| ApiError::from(Problem::new(Kind::BadRequest, detail)))?;
        let store = metrics_store(cluster.as_ref(), &state.settings).await;
        let wanted = service.as_ref().map(ToString::to_string);
        write_key(
            cluster.as_ref(),
            &namespace,
            store.stored.as_ref(),
            METRICS_STORE_KEY,
            wanted.as_deref(),
        )
        .await?;
        let store = metrics_store(cluster.as_ref(), &state.settings).await;
        Ok(Json(view(cluster.as_ref(), &state, store).await))
    }

    /// The write that makes the ConfigMap hold `value` under `key` (or nothing, for the
    /// default); `None` when it already does. A patch tests the `resourceVersion` it was read at,
    /// so a change made in between is refused (`409`) rather than overwritten.
    ///
    /// The JSON Patch operations are a raw wire format and an edge: `WriteBody::JsonPatch` sends
    /// them as written.
    fn write_body(
        name: &str,
        stored: Option<&ConfigMap>,
        key: &str,
        value: Option<&str>,
    ) -> Option<WriteBody> {
        let pointer = format!("/data/{key}");
        let Some(stored) = stored else {
            let value = value?;
            let config_map = ConfigMap {
                metadata: ObjectMeta {
                    name: Some(name.to_owned()),
                    ..ObjectMeta::default()
                },
                data: Some(BTreeMap::from([(key.to_owned(), value.to_owned())])),
                ..ConfigMap::default()
            };
            return serde_json::to_value(config_map).ok().map(WriteBody::Create);
        };
        let current = stored
            .data
            .as_ref()
            .and_then(|data| data.get(key))
            .map(String::as_str);
        let wanted = value.map(str::to_owned);
        if current == wanted.as_deref() {
            return None;
        }
        let test = json!({"op": "test", "path": "/metadata/resourceVersion",
            "value": stored.metadata.resource_version});
        let change = match (wanted, stored.data.is_some()) {
            (Some(wanted), true) => json!({"op": "add", "path": pointer, "value": wanted}),
            (Some(wanted), false) => {
                json!({"op": "add", "path": "/data", "value": {key: wanted}})
            }
            (None, _) => json!({"op": "remove", "path": pointer}),
        };
        Some(WriteBody::JsonPatch(json!([test, change])))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn service() -> ServicePort {
            super::super::default_metrics_store()
        }

        fn at_version(version: &str, data: Option<&[(&str, &str)]>) -> ConfigMap {
            ConfigMap {
                metadata: ObjectMeta {
                    resource_version: Some(version.to_owned()),
                    ..ObjectMeta::default()
                },
                data: data.map(|pairs| {
                    pairs
                        .iter()
                        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                        .collect()
                }),
                ..ConfigMap::default()
            }
        }

        #[test]
        fn the_first_choice_creates_the_config_map() {
            let Some(WriteBody::Create(body)) = write_body(
                CONFIG_MAP,
                None,
                METRICS_STORE_KEY,
                Some(&service().to_string()),
            ) else {
                panic!("not a create");
            };
            assert_eq!(
                body["data"][METRICS_STORE_KEY],
                "observability/vmsingle-vm-victoria-metrics-k8s-stack:8428"
            );
            assert_eq!(write_body(CONFIG_MAP, None, METRICS_STORE_KEY, None), None);
        }

        #[test]
        fn a_change_tests_the_version_it_was_read_at() {
            let stored = at_version("7", Some(&[("other", "x")]));
            let Some(WriteBody::JsonPatch(patch)) = write_body(
                CONFIG_MAP,
                Some(&stored),
                METRICS_STORE_KEY,
                Some(&service().to_string()),
            ) else {
                panic!("not a patch");
            };
            assert_eq!(
                patch[0],
                json!({"op": "test", "path": "/metadata/resourceVersion", "value": "7"})
            );
            assert_eq!(patch[1]["op"], "add");
            assert_eq!(patch[1]["path"], "/data/metrics-store");
            let empty = at_version("7", None);
            let Some(WriteBody::JsonPatch(patch)) = write_body(
                CONFIG_MAP,
                Some(&empty),
                METRICS_STORE_KEY,
                Some(&service().to_string()),
            ) else {
                panic!("not a patch");
            };
            assert_eq!(patch[1]["path"], "/data");
        }

        #[test]
        fn going_back_to_the_default_removes_the_key_once() {
            let stored = at_version("7", Some(&[(METRICS_STORE_KEY, "a/b:80")]));
            let Some(WriteBody::JsonPatch(patch)) =
                write_body(CONFIG_MAP, Some(&stored), METRICS_STORE_KEY, None)
            else {
                panic!("not a patch");
            };
            assert_eq!(
                patch[1],
                json!({"op": "remove", "path": "/data/metrics-store"})
            );
            let unchanged = at_version("7", Some(&[]));
            assert_eq!(
                write_body(CONFIG_MAP, Some(&unchanged), METRICS_STORE_KEY, None),
                None
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_in_cluster_service_address_is_forwarded() {
        let zot = ServiceAddress {
            namespace: "zot".to_owned(),
            name: "zot".to_owned(),
            port: 5000,
        };
        assert_eq!(ServiceAddress::parse("zot.zot.svc:5000"), Some(zot.clone()));
        assert_eq!(
            ServiceAddress::parse("https://zot.zot.svc.cluster.local:5000"),
            Some(zot)
        );
        assert_eq!(
            ServiceAddress::parse("registry.reg.svc").map(|s| s.port),
            Some(443)
        );
        for other in [
            "registry.example.com:5000",
            "ghcr.io",
            "a.b.c.svc:5000",
            "zot.svc:5000",
            "127.0.0.1:5000",
        ] {
            assert_eq!(ServiceAddress::parse(other), None, "{other}");
        }
    }

    #[test]
    fn the_form_may_post_to_github_s_origin_only() {
        let origin = |web_url: &str| {
            GitHubSettings {
                web_url: web_url.to_owned(),
                api_url: GITHUB_API.to_owned(),
            }
            .web_origin()
        };
        assert_eq!(
            origin("https://github.com").as_deref(),
            Some("https://github.com")
        );
        assert_eq!(
            origin("https://ghe.example.com:8443/").as_deref(),
            Some("https://ghe.example.com:8443")
        );
        assert_eq!(origin("https://github.com; script-src *"), None);
        assert_eq!(origin("https://*.github.com"), None);
        assert_eq!(origin("javascript://x"), None);
        assert_eq!(origin("github.com"), None);
    }

    #[test]
    fn a_service_port_is_namespace_name_and_port() {
        let port = parse_service_port("monitoring/prometheus-operated:web").unwrap();
        assert_eq!(
            (
                port.namespace.as_str(),
                port.name.as_str(),
                port.port.as_str()
            ),
            ("monitoring", "prometheus-operated", "web")
        );
        assert_eq!(port.to_string(), "monitoring/prometheus-operated:web");
        assert!(parse_service_port(" observability/vm:8428 ").is_ok());
        for bad in [
            "vm:8428",
            "observability/vm",
            "Observability/vm:8428",
            "observability/vm:0",
            "observability/vm:70000",
            "observability/vm:-web",
            "observability/vm:1234567890123456",
            "observability/vm/x:80",
            "a/b:80/../c",
        ] {
            assert!(parse_service_port(bad).is_err(), "{bad}");
        }
    }
}
