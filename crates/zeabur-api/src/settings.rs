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
//! history, node disk and volume use are read from (see `crate::history`). The default is where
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

use std::sync::Arc;

use zeabur_http::PrivateHost;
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
    /// The log store (VictoriaLogs).
    pub logs_store: ServicePort,
    /// The namespace whose `zeabur-settings` ConfigMap keeps people's choices; `None` when
    /// Zeabur runs on a person's computer, where they cannot be changed.
    pub namespace: Option<String>,
    /// The debug container's and the tools pod's images and limits.
    pub terminal: TerminalSettings,
    /// The projected token for the server’s ServiceAccount.
    pub token_file: Option<std::path::PathBuf>,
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
    /// Where Zeabur reaches the registry of `builds` to push an uploaded folder, as `host:port` or
    /// a URL, when that is not its own address: the port-forward of `zeaburctl up` in local mode.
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
    /// Whether a component's install is done only after its ACME issuers have registered their
    /// accounts. `false`: it is done once they are written, also on a server that can't reach
    /// the ACME server.
    pub acme_registration: bool,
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

impl Settings {
    /// The cluster's outbound hosts, from the deployment only. A named Service port goes
    /// through kube-apiserver and has no numeric port to declare here.
    ///
    /// # Errors
    ///
    /// A declaration is not a host and port, or a URL has no authority.
    pub fn allowed_private_hosts(&self, extra: &[String]) -> Result<Arc<[PrivateHost]>, String> {
        let mut hosts = Vec::new();
        for host in extra.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            hosts.push(
                host.parse()
                    .map_err(|e| format!("--allowed-private-hosts: {e}"))?,
            );
        }
        if let Some(registry) = &self.builds.registry {
            hosts.push(registry.parse()?);
        }
        for service in [&self.metrics_store, &self.logs_store] {
            if let Ok(port) = service.port.parse::<u16>() {
                hosts.push(format!("{}.{}.svc:{port}", service.name, service.namespace).parse()?);
            }
        }
        for url in [&self.catalog_url, &self.github.api_url] {
            let uri: axum::http::Uri = url.parse().map_err(|e| format!("Invalid API URL: {e}"))?;
            let authority = uri.authority().ok_or("The API URL has no host")?;
            hosts.push(authority.as_str().parse()?);
        }
        Ok(hosts.into())
    }

    /// Zeabur's own namespaces: its own, its members', its terminals'. None is deleted as a
    /// project.
    #[must_use]
    pub fn own_namespaces(&self) -> Vec<String> {
        let mut out: Vec<String> = self.namespace.iter().cloned().collect();
        out.push(self.identity.namespace.clone());
        out.push(self.terminal.namespace.clone());
        out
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
    /// The namespace of its `User`, `Credential`, `Invitation`, `Grant` and `OAuthClient` objects.
    pub namespace: String,
    /// Its issuer URL (`https://identity.example.com`), which setup links start with; `None`
    /// where the server was not started with one, and the Identity Deployment's is read instead.
    pub issuer: Option<String>,
    /// Whether the chart's member roles are installed, so members can be given Developer or
    /// Viewer in chosen projects (see [`crate::members::access`]).
    pub project_roles: bool,
    /// The client ID Zeabur signs in with, whose `OAuthClient` nobody changes here.
    pub client_id: String,
}

impl Default for IdentitySettings {
    fn default() -> Self {
        Self {
            namespace: crate::members::DEFAULT_NAMESPACE.to_owned(),
            issuer: None,
            project_roles: false,
            client_id: "zeabur".to_owned(),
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
            token_file: None,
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
            acme_registration: true,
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

pub use store::{MetricsStoreChange, MetricsStoreSetting, SettingSource};
pub(crate) use store::{can_change, metrics_store, read_stored, write_key};

pub(crate) mod store;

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
    fn a_github_api_setting_declares_only_its_authority() {
        let mut settings = Settings::default();
        settings.github.api_url = "https://git.internal:8443/api/v3".to_owned();
        let hosts = settings.allowed_private_hosts(&[]).unwrap();
        assert!(hosts.contains(&"git.internal:8443".parse().unwrap()));
        assert!(!hosts.contains(&"git.internal".parse().unwrap()));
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
