//! A service from a container image: the objects the "Docker image" form and a Compose file
//! create, as one change.
//!
//! The objects are created as a `create` of each is, in this order: the variables' Secret, the
//! registry login's Secret, the claims, the Deployment, the Service and the Ingress. None carries
//! `app.kubernetes.io/managed-by`: a plan refuses to change an object another tool manages.
//! Neither security profile mounts the service account's token: an ordinary service never calls
//! the Kubernetes API.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use k8s_openapi::api::apps::v1::{Deployment, DeploymentSpec, DeploymentStrategy};
use k8s_openapi::api::core::v1::{
    Capabilities, Container, ContainerPort, EnvFromSource, EnvVar, EnvVarSource, Lifecycle,
    LifecycleHandler, LocalObjectReference, PersistentVolumeClaim, PersistentVolumeClaimSpec,
    PersistentVolumeClaimVolumeSource, PodSecurityContext, PodSpec, PodTemplateSpec, Probe,
    ResourceRequirements, SeccompProfile, Secret, SecretEnvSource, SecretKeySelector,
    SecurityContext, Service, ServicePort, ServiceSpec, SleepAction, TCPSocketAction, Volume,
    VolumeMount, VolumeResourceRequirements,
};
use k8s_openapi::api::networking::v1::{
    HTTPIngressPath, HTTPIngressRuleValue, Ingress, IngressBackend, IngressRule,
    IngressServiceBackend, IngressSpec, IngressTLS, ServiceBackendPort,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeabur_model::image::Reference;
use zeabur_model::kernel::dns::{is_hostname, is_rfc1035_label};
use zeabur_model::{PodSecurityLevel, StartCommand, starting};

use crate::change::NameValue;
use crate::checks::{VolumeRequest, validate_storage};
use crate::compose::{MAX_REPLICAS, SERVICE_NAME_MAX};
use crate::plan::{ErrorKind, PlanError, Planner, error, to_json};
use crate::rules::{
    EnvSource, SERVICE_LABEL, SecretValueFrom, is_c_identifier, service_labels, value_from,
};

/// An image reference as the form takes it, for the API's description.
pub const IMAGE_PATTERN: &str = "^[a-z0-9][A-Za-z0-9._/:@-]*$";

/// How long a stopping container of a new service keeps serving, out of the pod's 30 seconds of
/// grace.
const STOP_DELAY_SECONDS: i64 = 5;

/// A [`crate::Change::CreateImageService`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageServiceChange {
    /// The service's name, which its workload, Service and Ingress share.
    #[cfg_attr(
        feature = "openapi",
        schema(max_length = 40, pattern = "^[a-z]([-a-z0-9]*[a-z0-9])?$")
    )]
    pub name: String,
    /// The image reference.
    #[cfg_attr(feature = "openapi", schema(pattern = "^[a-z0-9][A-Za-z0-9._/:@-]*$"))]
    pub image: String,
    /// The port the app listens on. Left out: a worker, which takes no connections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(minimum = 1))]
    pub port: Option<u16>,
    /// Ports besides `port` the Kubernetes Service carries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_ports: Vec<u16>,
    /// A public hostname for the port, with HTTPS where the cluster has an issuer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The app's variables.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<ServiceVariable>,
    /// Keep plain values in the Secret `<name>-env` rather than in the Deployment. A value that
    /// `expands` stays in the Deployment, as Kubernetes expands `$(…)` only there.
    pub secret_variables: bool,
    /// Claims `<name>-<volume>`; a service with one runs one replica and replaces its pod by
    /// stopping the old one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<ServiceVolume>,
    /// How many pods run.
    #[cfg_attr(feature = "openapi", schema(minimum = 1, maximum = 20))]
    pub replicas: u32,
    /// What a private image is pulled with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<ImagePull>,
    /// `restricted`, or `baseline` for any other level.
    pub security: PodSecurityLevel,
    /// What the container runs; absent for the image's own command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_command: Option<StartCommand>,
    /// Hosts and ports an init container waits for before the app starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_for: Option<WaitFor>,
}

/// What a private image is pulled with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ImagePull {
    /// A login to its registry. A new service keeps it in the Secret `<name>-registry`.
    Login(RegistryLogin),
    /// A `kubernetes.io/dockerconfigjson` or `kubernetes.io/dockercfg` Secret of the project.
    Secret {
        /// The Secret.
        name: String,
    },
}

/// A variable of a new service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(try_from = "VariableFields")]
pub struct ServiceVariable {
    /// The variable's name.
    pub name: String,
    /// Its value.
    #[serde(flatten)]
    pub value: ServiceValue,
}

impl ServiceVariable {
    /// The variable `name` with `value` as it is, whatever it contains.
    pub fn literal(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: ServiceValue::Text {
                value: value.into(),
                expands: false,
            },
        }
    }

    /// The variable `name` with a `value` that reads other variables with `$(…)`.
    pub fn expanding(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: ServiceValue::Text {
                value: value.into(),
                expands: true,
            },
        }
    }

    /// The variable `name` read from key `key` of Secret `secret`.
    pub fn from_secret(
        name: impl Into<String>,
        secret: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            value: ServiceValue::Secret {
                value_from: SecretValueFrom::new(secret, key),
            },
        }
    }

    /// Its value, when that is literal.
    const fn as_literal(&self) -> Option<&String> {
        match &self.value {
            ServiceValue::Text {
                value,
                expands: false,
            } => Some(value),
            ServiceValue::Text { expands: true, .. } | ServiceValue::Secret { .. } => None,
        }
    }
}

/// The value of a variable of a new service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum ServiceValue {
    /// The value itself.
    Text {
        /// The value.
        value: String,
        /// The value reads other variables with `$(…)`, so it stays in the Deployment, where
        /// Kubernetes expands it. A value without this is literal, whatever it contains.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        expands: bool,
    },
    /// Read when the container starts.
    #[serde(rename_all = "camelCase")]
    Secret {
        /// The Secret key.
        value_from: SecretValueFrom,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VariableFields {
    name: String,
    value: Option<String>,
    expands: Option<bool>,
    #[serde(default, deserialize_with = "value_from")]
    value_from: Option<SecretValueFrom>,
}

impl TryFrom<VariableFields> for ServiceVariable {
    type Error = String;

    fn try_from(fields: VariableFields) -> Result<Self, String> {
        let VariableFields { name, expands, .. } = fields;
        let value = match EnvSource::one_of(&name, fields.value, fields.value_from)? {
            EnvSource::Value(value) => ServiceValue::Text {
                value,
                expands: expands.unwrap_or_default(),
            },
            EnvSource::ValueFrom(value_from) if expands.is_none() => {
                ServiceValue::Secret { value_from }
            }
            EnvSource::ValueFrom(_) => {
                return Err(format!("`expands` of {name} goes only with a `value`"));
            }
        };
        Ok(Self { name, value })
    }
}

/// A claim of a new service and where it is mounted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ServiceVolume {
    /// The volume's name; the claim is `<service>-<name>`.
    #[cfg_attr(
        feature = "openapi",
        schema(max_length = 63, pattern = "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$")
    )]
    pub name: String,
    /// Where the container sees it; absolute.
    pub mount_path: String,
    /// The size, a Kubernetes quantity such as `1Gi`.
    pub size: String,
    /// Mounted read-only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

/// A login to a private registry.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegistryLogin {
    /// The registry's host, such as `ghcr.io`.
    pub server: String,
    /// The user name.
    pub username: String,
    /// The password or token.
    pub password: String,
}

impl std::fmt::Debug for RegistryLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegistryLogin")
            .field("server", &self.server)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// Hosts an init container waits for, with the image that waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct WaitFor {
    /// Each host and port, waited for in turn.
    pub hosts: Vec<HostPort>,
    /// An image with `sh` and `nc`.
    pub image: String,
}

/// A host and a port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct HostPort {
    /// The host.
    pub host: String,
    /// The port.
    pub port: u16,
}

pub(crate) fn refused(code: &str, detail: &str, field: &str) -> PlanError {
    let mut refused = error(ErrorKind::BadRequest, code, detail);
    refused.field = Some(field.to_owned());
    refused
}

/// Whether `image` is a reference the form takes, [`IMAGE_PATTERN`], that a container runtime
/// accepts.
fn is_image(image: &str) -> bool {
    let mut bytes = image.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b"._/:@-".contains(&b))
        && Reference::parse(image).is_some()
}

pub(crate) fn check_name(name: &str) -> Result<(), PlanError> {
    if is_rfc1035_label(name, SERVICE_NAME_MAX) {
        return Ok(());
    }
    Err(refused(
        "invalid_name",
        "A service name is lower case letters, digits and hyphens, starts with a letter and has at most 40 characters.",
        "name",
    ))
}

pub(crate) fn check_host(host: Option<&str>, port: Option<u16>) -> Result<(), PlanError> {
    if port == Some(0) {
        return Err(refused("invalid_port", "A port is 1 to 65535.", "port"));
    }
    let Some(host) = host else {
        return Ok(());
    };
    if port.is_none() {
        return Err(refused(
            "host_without_port",
            "A public hostname needs the port the app listens on.",
            "host",
        ));
    }
    let host = host.trim();
    if host.contains('.') && is_hostname(host) {
        return Ok(());
    }
    Err(refused(
        "invalid_host",
        "Use a hostname like app.example.com.",
        "host",
    ))
}

pub(crate) fn check_variable_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
    field: &str,
) -> Result<(), PlanError> {
    if names.into_iter().all(is_c_identifier) {
        return Ok(());
    }
    Err(refused(
        "invalid_env_name",
        "A variable name is letters, digits and underscores, and does not start with a digit.",
        field,
    ))
}

fn check(change: &ImageServiceChange) -> Result<(), PlanError> {
    check_name(&change.name)?;
    if !is_image(change.image.trim()) {
        return Err(refused(
            "invalid_image",
            "Use an image reference like ghcr.io/acme/web:1.4.",
            "image",
        ));
    }
    check_host(change.host.as_deref(), change.port)?;
    if change.more_ports.contains(&0) {
        return Err(refused(
            "invalid_port",
            "A port is 1 to 65535.",
            "morePorts",
        ));
    }
    if !(1..=MAX_REPLICAS).contains(&u64::from(change.replicas)) {
        return Err(refused(
            "invalid_replicas",
            "A new service runs 1 to 20 replicas.",
            "replicas",
        ));
    }
    let mut paths: Vec<&str> = Vec::new();
    for volume in &change.volumes {
        let request = VolumeRequest {
            name: volume.name.clone(),
            size: volume.size.trim().to_owned(),
            mount_path: volume.mount_path.trim().to_owned(),
            ..VolumeRequest::default()
        };
        validate_storage(&request, &paths)
            .map_err(|r| refused(&r.0, "The volume is not valid.", "volumes"))?;
        paths.push(volume.mount_path.trim());
    }
    if let Some(ImagePull::Login(registry)) = &change.pull
        && [&registry.server, &registry.username, &registry.password]
            .iter()
            .any(|v| v.trim().is_empty())
    {
        return Err(refused(
            "invalid_registry",
            "A registry login needs the server, the user name and the password.",
            "registry",
        ));
    }
    Ok(())
}

/// Neither profile mounts the service account's token. `baseline` keeps the container from
/// gaining privileges and keeps the runtime's seccomp profile; only root is let back in.
pub(crate) fn security(level: PodSecurityLevel) -> (PodSpec, SecurityContext) {
    let restricted = level == PodSecurityLevel::Restricted;
    let pod = PodSpec {
        automount_service_account_token: Some(false),
        security_context: Some(PodSecurityContext {
            run_as_non_root: restricted.then_some(true),
            seccomp_profile: Some(SeccompProfile {
                type_: "RuntimeDefault".to_owned(),
                localhost_profile: None,
            }),
            ..PodSecurityContext::default()
        }),
        ..PodSpec::default()
    };
    let container = SecurityContext {
        allow_privilege_escalation: Some(false),
        capabilities: restricted.then(|| Capabilities {
            drop: Some(vec!["ALL".to_owned()]),
            add: None,
        }),
        ..SecurityContext::default()
    };
    (pod, container)
}

fn quantities(list: &[(&str, &str)]) -> BTreeMap<String, Quantity> {
    list.iter()
        .map(|(key, value)| ((*key).to_owned(), Quantity((*value).to_owned())))
        .collect()
}

/// What a new service asks for and may use: the [`starting`] values.
fn starting_resources() -> ResourceRequirements {
    ResourceRequirements {
        requests: Some(quantities(&[
            ("cpu", starting::CPU),
            ("memory", starting::MEMORY),
        ])),
        limits: Some(quantities(&[("memory", starting::MEMORY_LIMIT)])),
        ..ResourceRequirements::default()
    }
}

fn meta(name: &str, labels: &BTreeMap<String, String>) -> ObjectMeta {
    ObjectMeta {
        name: Some(name.to_owned()),
        labels: Some(labels.clone()),
        ..ObjectMeta::default()
    }
}

/// An `Opaque` Secret of `values`.
pub(crate) fn opaque_secret<'a>(
    name: &str,
    labels: &BTreeMap<String, String>,
    values: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Secret {
    Secret {
        metadata: meta(name, labels),
        type_: Some("Opaque".to_owned()),
        string_data: Some(
            values
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        ),
        ..Secret::default()
    }
}

/// The labels of an object of service `name` (see [`service_labels`]).
pub(crate) fn labels_of(name: &str) -> BTreeMap<String, String> {
    service_labels(name)
}

/// The labels service `name` selects its pods by.
fn selector_of(name: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(SERVICE_LABEL.to_owned(), name.to_owned())])
}

fn registry_secret(name: &str, login: &RegistryLogin, labels: &BTreeMap<String, String>) -> Secret {
    let auth = STANDARD.encode(format!("{}:{}", login.username, login.password));
    let config = json!({"auths": {login.server.trim(): {
        "username": login.username,
        "password": login.password,
        "auth": auth,
    }}});
    Secret {
        metadata: meta(&format!("{name}-registry"), labels),
        type_: Some("kubernetes.io/dockerconfigjson".to_owned()),
        string_data: Some(BTreeMap::from([(
            ".dockerconfigjson".to_owned(),
            config.to_string(),
        )])),
        ..Secret::default()
    }
}

fn claim(
    name: &str,
    volume: &ServiceVolume,
    labels: &BTreeMap<String, String>,
) -> PersistentVolumeClaim {
    PersistentVolumeClaim {
        metadata: meta(&format!("{name}-{}", volume.name), labels),
        spec: Some(PersistentVolumeClaimSpec {
            access_modes: Some(vec!["ReadWriteOnce".to_owned()]),
            resources: Some(VolumeResourceRequirements {
                requests: Some(quantities(&[("storage", volume.size.trim())])),
                limits: None,
            }),
            ..PersistentVolumeClaimSpec::default()
        }),
        ..PersistentVolumeClaim::default()
    }
}

fn env_var(variable: &ServiceVariable) -> EnvVar {
    let (value, value_from) = match variable.value.clone() {
        ServiceValue::Text { value, .. } => (Some(value), None),
        ServiceValue::Secret {
            value_from: SecretValueFrom { secret_key_ref },
        } => {
            let source = EnvVarSource {
                secret_key_ref: Some(SecretKeySelector {
                    name: secret_key_ref.name,
                    key: secret_key_ref.key,
                    optional: None,
                }),
                ..EnvVarSource::default()
            };
            (None, Some(source))
        }
    };
    EnvVar {
        name: variable.name.clone(),
        value,
        value_from,
    }
}

fn wait_containers(wait: &WaitFor) -> Vec<Container> {
    wait.hosts
        .iter()
        .enumerate()
        .map(|(i, HostPort { host, port })| Container {
            name: format!("wait-{}", i + 1),
            image: Some(wait.image.clone()),
            command: Some(vec![
                "sh".to_owned(),
                "-c".to_owned(),
                format!("until nc -z -w 2 {host} {port}; do sleep 2; done"),
            ]),
            resources: Some(ResourceRequirements {
                requests: Some(quantities(&[("cpu", "10m"), ("memory", "16Mi")])),
                limits: Some(quantities(&[("memory", "32Mi")])),
                ..ResourceRequirements::default()
            }),
            // As nobody, so a pod that must not run as root starts it too.
            security_context: Some(SecurityContext {
                allow_privilege_escalation: Some(false),
                capabilities: Some(Capabilities {
                    drop: Some(vec!["ALL".to_owned()]),
                    add: None,
                }),
                run_as_non_root: Some(true),
                run_as_user: Some(65534),
                ..SecurityContext::default()
            }),
            ..Container::default()
        })
        .collect()
}

fn container(
    change: &ImageServiceChange,
    ports: &[i32],
    env_secret: Option<&str>,
    env: Vec<EnvVar>,
    security: SecurityContext,
) -> Container {
    let first = ports.first().copied();
    let (command, args) = change
        .start_command
        .as_ref()
        .map_or((None, None), StartCommand::fields);
    Container {
        name: change.name.clone(),
        image: Some(change.image.trim().to_owned()),
        command,
        args,
        ports: first.map(|_| {
            ports
                .iter()
                .map(|&p| ContainerPort {
                    container_port: p,
                    ..ContainerPort::default()
                })
                .collect()
        }),
        env_from: env_secret.map(|secret| {
            vec![EnvFromSource {
                secret_ref: Some(SecretEnvSource {
                    name: secret.to_owned(),
                    optional: None,
                }),
                ..EnvFromSource::default()
            }]
        }),
        env: (!env.is_empty()).then_some(env),
        resources: Some(starting_resources()),
        readiness_probe: first.map(|p| Probe {
            tcp_socket: Some(TCPSocketAction {
                port: IntOrString::Int(p),
                host: None,
            }),
            ..Probe::default()
        }),
        // Kubernetes stops a replaced pod while the Service still sends it requests. It serves them
        // until the Service has let go of it.
        lifecycle: first.map(|_| Lifecycle {
            pre_stop: Some(LifecycleHandler {
                sleep: Some(SleepAction {
                    seconds: STOP_DELAY_SECONDS,
                }),
                ..LifecycleHandler::default()
            }),
            ..Lifecycle::default()
        }),
        volume_mounts: (!change.volumes.is_empty()).then(|| {
            change
                .volumes
                .iter()
                .map(|v| VolumeMount {
                    name: v.name.clone(),
                    mount_path: v.mount_path.trim().to_owned(),
                    read_only: v.read_only.then_some(true),
                    ..VolumeMount::default()
                })
                .collect()
        }),
        security_context: Some(security),
        ..Container::default()
    }
}

fn deployment(
    change: &ImageServiceChange,
    container: Container,
    labels: &BTreeMap<String, String>,
    annotations: Option<BTreeMap<String, String>>,
) -> Deployment {
    let name = change.name.as_str();
    let stateful = !change.volumes.is_empty();
    let (mut pod, _) = security(change.security);
    pod.containers = vec![container];
    pod.image_pull_secrets = change.pull.as_ref().map(|pull| {
        let name = match pull {
            ImagePull::Login(_) => format!("{name}-registry"),
            ImagePull::Secret { name } => name.clone(),
        };
        vec![LocalObjectReference { name }]
    });
    pod.init_containers = change
        .wait_for
        .as_ref()
        .filter(|w| !w.hosts.is_empty())
        .map(wait_containers);
    pod.volumes = stateful.then(|| {
        change
            .volumes
            .iter()
            .map(|v| Volume {
                name: v.name.clone(),
                persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                    claim_name: format!("{name}-{}", v.name),
                    read_only: None,
                }),
                ..Volume::default()
            })
            .collect()
    });
    Deployment {
        metadata: ObjectMeta {
            annotations,
            ..meta(name, labels)
        },
        spec: Some(DeploymentSpec {
            replicas: Some(if stateful {
                1
            } else {
                i32::try_from(change.replicas).unwrap_or(1)
            }),
            // A ReadWriteOnce claim is mounted by one node at a time: the old pod stops first.
            strategy: stateful.then(|| DeploymentStrategy {
                type_: Some("Recreate".to_owned()),
                rolling_update: None,
            }),
            selector: LabelSelector {
                match_labels: Some(selector_of(name)),
                match_expressions: None,
            },
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: Some(selector_of(name)),
                    ..ObjectMeta::default()
                }),
                spec: Some(pod),
            },
            ..DeploymentSpec::default()
        }),
        ..Deployment::default()
    }
}

fn service(name: &str, ports: &[i32], labels: &BTreeMap<String, String>) -> Service {
    Service {
        metadata: meta(name, labels),
        spec: Some(ServiceSpec {
            selector: Some(selector_of(name)),
            ports: Some(
                ports
                    .iter()
                    .enumerate()
                    .map(|(i, &port)| ServicePort {
                        name: Some(if i == 0 {
                            "http".to_owned()
                        } else {
                            format!("port-{port}")
                        }),
                        port,
                        target_port: Some(IntOrString::Int(port)),
                        ..ServicePort::default()
                    })
                    .collect(),
            ),
            ..ServiceSpec::default()
        }),
        ..Service::default()
    }
}

fn ingress(
    name: &str,
    host: &str,
    port: i32,
    labels: &BTreeMap<String, String>,
    cluster_issuer: Option<&str>,
) -> Ingress {
    Ingress {
        metadata: ObjectMeta {
            annotations: cluster_issuer.map(|issuer| {
                BTreeMap::from([(
                    "cert-manager.io/cluster-issuer".to_owned(),
                    issuer.to_owned(),
                )])
            }),
            ..meta(name, labels)
        },
        spec: Some(IngressSpec {
            rules: Some(vec![IngressRule {
                host: Some(host.to_owned()),
                http: Some(HTTPIngressRuleValue {
                    paths: vec![HTTPIngressPath {
                        path: Some("/".to_owned()),
                        path_type: "Prefix".to_owned(),
                        backend: IngressBackend {
                            service: Some(IngressServiceBackend {
                                name: name.to_owned(),
                                port: Some(ServiceBackendPort {
                                    number: Some(port),
                                    name: None,
                                }),
                            }),
                            resource: None,
                        },
                    }],
                }),
            }]),
            tls: cluster_issuer.map(|_| {
                vec![IngressTLS {
                    hosts: Some(vec![host.to_owned()]),
                    secret_name: Some(format!("{name}-tls")),
                }]
            }),
            ..IngressSpec::default()
        }),
        ..Ingress::default()
    }
}

/// The objects of `change`, in the order they are created. `annotations` go on the Deployment.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn image_objects(
    change: &ImageServiceChange,
    cluster_issuer: Option<&str>,
    annotations: Option<BTreeMap<String, String>>,
) -> Result<Vec<Value>, PlanError> {
    if let Some(port) = change.port
        && let Some(runtime) = change
            .variables
            .iter()
            .filter(|v| v.name == "PORT")
            .filter_map(ServiceVariable::as_literal)
            .map(|value| value.parse::<u16>())
            .find(|n| *n != Ok(port))
    {
        let value =
            runtime.map_or_else(|_| "isn't a port number".to_owned(), |n| format!("is {n}"));
        return Err(refused(
            "port_mismatch",
            &format!("PORT {value} and the service port is {port}. Use the same port for both."),
            "variables",
        ));
    }
    let name = change.name.as_str();
    let labels = labels_of(name);
    let ports: Vec<i32> = change
        .port
        .into_iter()
        .chain(
            change
                .port
                .map(|_| change.more_ports.iter().copied())
                .into_iter()
                .flatten(),
        )
        .map(i32::from)
        .collect();
    let in_secret = |v: &ServiceVariable| change.secret_variables && v.as_literal().is_some();
    let plain: Vec<(&str, &str)> = change
        .variables
        .iter()
        .filter(|_| change.secret_variables)
        .filter_map(|v| Some((v.name.as_str(), v.as_literal()?.as_str())))
        .collect();
    let env_secret = (!plain.is_empty()).then(|| format!("{name}-env"));
    let env = change
        .variables
        .iter()
        .filter(|v| !in_secret(v))
        .map(env_var)
        .collect();
    let (_, container_security) = security(change.security);
    let container = container(
        change,
        &ports,
        env_secret.as_deref(),
        env,
        container_security,
    );

    let mut out = Vec::new();
    if let Some(secret) = &env_secret {
        out.push(to_json(&opaque_secret(secret, &labels, plain))?);
    }
    if let Some(ImagePull::Login(login)) = &change.pull {
        out.push(to_json(&registry_secret(name, login, &labels))?);
    }
    for volume in &change.volumes {
        out.push(to_json(&claim(name, volume, &labels))?);
    }
    out.push(to_json(&deployment(
        change,
        container,
        &labels,
        annotations,
    ))?);
    if let Some(&port) = ports.first() {
        out.push(to_json(&service(name, &ports, &labels))?);
        if let Some(host) = change.host.as_deref().map(str::trim) {
            out.push(to_json(&ingress(
                name,
                host,
                port,
                &labels,
                cluster_issuer,
            ))?);
        }
    }
    Ok(out)
}

/// A service built from `variables` as a `Build` runs it: every variable a plain value.
pub(crate) fn plain_variables(variables: &[NameValue]) -> Vec<ServiceVariable> {
    variables
        .iter()
        .map(|v| ServiceVariable::literal(&v.name, &v.value))
        .collect()
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    pub(crate) fn create_image_service(
        &mut self,
        change: &ImageServiceChange,
        index: usize,
    ) -> Result<(), PlanError> {
        check(change)?;
        for object in image_objects(change, self.input.settings.cluster_issuer, None)? {
            self.create_object(&object, index)?;
        }
        Ok(())
    }
}

/// The objects a creation change makes, for a person to edit them as YAML before planning.
///
/// # Errors
///
/// What the plan refuses about the change.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn image_service_objects(
    change: &ImageServiceChange,
    cluster_issuer: Option<&str>,
) -> Result<Vec<Value>, PlanError> {
    check(change)?;
    image_objects(change, cluster_issuer, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_takes_what_the_described_pattern_and_a_runtime_accept() {
        let pattern = regex::Regex::new(IMAGE_PATTERN).unwrap();
        for image in [
            "nginx",
            "ghcr.io/acme/web:1.4",
            "registry.example.com:5000/a/b_c",
        ] {
            assert!(is_image(image) && pattern.is_match(image), "{image}");
        }
        for image in ["Nginx", "-x", "a b", ""] {
            assert!(!is_image(image) && !pattern.is_match(image), "{image}");
        }
        for image in ["nginx@sha256:abc", "acme/web..api", "nginx:1:2"] {
            assert!(!is_image(image), "{image}");
        }
    }
}
