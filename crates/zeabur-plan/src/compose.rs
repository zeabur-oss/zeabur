//! A Docker Compose file, read as the services Zeabur makes from it.
//!
//! The conversion follows Kompose [kompose]: each Compose service with an image is a service of
//! its own, its named volumes are claims, `environment` and `env_file` are its variables, and the
//! ports it listens on are a Kubernetes Service. A [`crate::Change::Compose`] creates what the
//! "Docker image" and database forms create from it. Nothing keeps the Compose file.
//!
//! - **Interpolation.** `${VAR}`, `${VAR:-default}`, `${VAR-default}`, `${VAR:?error}` and `$VAR`
//!   read the `.env` file when the request has one [interpolation]; a variable it does not set is
//!   empty and listed in [`Conversion::unset`]. `$$` is a `$`.
//! - **Databases.** A service whose image is PostgreSQL, MySQL, MariaDB, MongoDB, Redis, Valkey or
//!   `MinIO` names the operator-managed counterpart in [`ComposeService::counterpart`]. The
//!   variables of other services that point at it say how in [`ComposeVariable::refers`].
//! - **Refused fields.** Fields that need rights on the node are left out and listed in
//!   [`ComposeService::findings`]: `privileged`, `cap_add`, `devices`, host network and process
//!   namespaces, and mounts of host paths, the Docker socket among them. A service that only has
//!   `build:` is not made.
//!
//! [kompose]: https://github.com/kubernetes/kompose/blob/main/docs/conversion.md
//! [interpolation]: https://docs.docker.com/reference/compose-file/interpolation/

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "interpolate arbitrary Compose YAML before decoding each service"
)]
use serde_json::Value;
use zeabur_model::adapters::images::repository_name;

use crate::plan::{ErrorKind, PlanError, error};

/// The longest Compose file read, in bytes.
const MAX_YAML: usize = 256 * 1024;
/// The most services made from one file.
const MAX_SERVICES: usize = 50;
/// The longest service name: of a Compose service, an uploaded folder and the image form.
pub const SERVICE_NAME_MAX: usize = 40;
/// The most replicas a service gets, from a Compose file or the image form.
pub const MAX_REPLICAS: u64 = 20;

/// A Compose file to convert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ComposeRequest {
    /// The Compose file, YAML.
    pub yaml: String,
    /// The files `env_file` names, and `.env` for interpolation, by path as the Compose file
    /// writes it.
    #[serde(default)]
    pub env_files: BTreeMap<String, String>,
}

/// A [`crate::Change::Compose`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ComposeChange {
    /// The Compose file, YAML.
    pub yaml: String,
    /// The files `env_file` names, and `.env`, as in [`ComposeRequest::env_files`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_files: BTreeMap<String, String>,
    /// The services an operator makes in place of their image, by Kubernetes name.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub managed: BTreeSet<String>,
    /// The public hostname of each service that gets one, by Kubernetes name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub published: BTreeMap<String, String>,
}

impl ComposeChange {
    /// The file to [`convert`].
    #[must_use]
    pub fn file(&self) -> ComposeRequest {
        ComposeRequest {
            yaml: self.yaml.clone(),
            env_files: self.env_files.clone(),
        }
    }
}

/// What a Compose file becomes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Conversion {
    /// The services, by Compose name.
    pub services: Vec<ComposeService>,
    /// Files `env_file` names that the request does not hold.
    pub missing_env_files: Vec<String>,
    /// Variables the file interpolates that nothing sets; they are empty.
    pub unset: Vec<String>,
    /// The image of the init containers that wait for a dependency (`depends_on`).
    pub wait_image: String,
}

/// One Compose service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ComposeService {
    /// Its Kubernetes name, a DNS label.
    pub name: String,
    /// Its name in the Compose file.
    pub compose_name: String,
    /// The image; absent when the service only has `build:`, which is then not made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The operator-managed counterpart of its image, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counterpart: Option<Counterpart>,
    /// What its operator makes in place of the image; absent when Zeabur has no template for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed: Option<ManagedService>,
    /// The container's command (`entrypoint`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    /// The container's arguments (`command`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// The TCP ports it listens on (`ports` targets, then `expose`), without repeats. A database
    /// image whose service names none has its usual port.
    pub ports: Vec<u16>,
    /// Compose publishes one of its ports on the host: the service may want a public domain.
    pub published: bool,
    /// Its variables, `env_file` first and `environment` over them.
    pub variables: Vec<ComposeVariable>,
    /// Its volumes.
    pub volumes: Vec<ComposeVolume>,
    /// The services it starts after, by Kubernetes name.
    pub depends_on: Vec<String>,
    /// How many replicas (`deploy.replicas` or `scale`), up to 20. Zero blocks the import.
    pub replicas: u32,
    /// What is left out, and why.
    pub findings: Vec<Finding>,
}

/// The operator-managed counterpart of a database or object-storage image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum Counterpart {
    /// `postgres`: CloudNativePG.
    Postgresql,
    /// `mysql`: MOCO.
    Mysql,
    /// `mariadb`: MariaDB Operator.
    Mariadb,
    /// `mongo`: Percona Operator for MongoDB.
    Mongodb,
    /// `redis`, `valkey`: Dragonfly Operator.
    Dragonfly,
    /// `minio`: the `SeaweedFS` operator.
    ObjectStorage,
}

impl Counterpart {
    /// The port its image listens on when the Compose file names none.
    const fn port(self) -> u16 {
        match self {
            Self::Postgresql => 5432,
            Self::Mysql | Self::Mariadb => 3306,
            Self::Mongodb => 27017,
            Self::Dragonfly => 6379,
            Self::ObjectStorage => 9000,
        }
    }
}

/// What an operator makes in place of a service's image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ManagedService {
    /// The port services reach it on.
    pub port: u16,
    /// How many members it has.
    pub members: u32,
    /// The disk of each member, a Kubernetes quantity.
    pub storage: String,
    /// The version it runs, when that is not the image's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// A variable of a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ComposeVariable {
    /// Its name.
    pub name: String,
    /// Its value, interpolated.
    pub value: String,
    /// The database service it points at, when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refers: Option<Refers>,
}

/// How a variable points at a database service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Refers {
    /// The database service, by Kubernetes name.
    pub service: String,
    /// What the value is.
    pub part: Part,
}

/// What a variable that points at a database holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// A connection URL with the database's scheme (`postgres://…@db:5432/app`).
    Url,
    /// The host, alone or with its port (`db`, `db:5432`).
    Host,
    /// The password the database service sets.
    Password,
    /// The user the database service sets.
    User,
    /// The database name the database service sets.
    Database,
    /// Text that names the host in another way, such as a JDBC URL; it stays as written.
    Mention,
}

/// A volume of a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ComposeVolume {
    /// Its name, a DNS label; the claim is `<service>-<name>`.
    pub name: String,
    /// Where it is mounted.
    pub mount_path: String,
    /// Mounted read-only.
    pub read_only: bool,
}

/// A field of a service that is left out, or a difference to know of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Finding {
    /// `privileged: true`.
    Privileged,
    /// `network_mode: host`.
    HostNetwork,
    /// `pid: host`.
    HostPid,
    /// `cap_add`.
    CapAdd {
        /// The capabilities.
        capabilities: Vec<String>,
    },
    /// `devices`.
    Devices,
    /// A mount of the Docker socket.
    DockerSocket {
        /// The path on the host.
        source: String,
    },
    /// A mount of another host path; nothing is mounted there.
    HostPath {
        /// The path on the host.
        source: String,
        /// Where it was mounted.
        target: String,
    },
    /// Several services match a connection variable. Its value stays as written.
    AmbiguousConnection {
        /// The variable name.
        variable: String,
        /// The possible targets.
        services: Vec<String>,
    },
    /// A temporary folder that is left out.
    Tmpfs {
        /// Where it was mounted.
        target: String,
    },
    /// `build:`. With an image the image is run; without one the service is not made.
    Build {
        /// The build context.
        context: String,
    },
    /// `healthcheck`; Zeabur checks the first port instead.
    Healthcheck,
    /// A UDP port, which a Kubernetes Service from this form does not carry.
    UdpPort {
        /// The port.
        port: u16,
    },
    /// A volume other services mount too; each gets a volume of its own.
    SharedVolume {
        /// The volume's name in the Compose file.
        volume: String,
    },
    /// The Compose name is not a DNS label; other services reach it by the new name.
    Renamed,
    /// A field that needs rights on the node and whose value does not read, so Zeabur cannot
    /// tell what it asks for; it is left out.
    Unreadable {
        /// The field, such as `privileged`.
        field: String,
    },
}

/// Reads `request`; `wait_image` is the image that waits for a dependency.
///
/// # Errors
///
/// When the YAML does not read, is too large, or holds no services.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a Compose file the person wrote, read as it is"
)]
pub fn convert(request: &ComposeRequest, wait_image: &str) -> Result<Conversion, PlanError> {
    if request.yaml.len() > MAX_YAML {
        return Err(error(
            ErrorKind::BadRequest,
            "too_large",
            "The Compose file is larger than 256 KB.",
        ));
    }
    // Edge: the person's Compose YAML, any shape, read as `Value`.
    let root: Value = serde_saphyr::from_str(&request.yaml).map_err(|e| {
        let mut refused = error(
            ErrorKind::BadRequest,
            "invalid_yaml",
            "The YAML does not read: check the indentation and the quotes on this line.",
        );
        refused.line = e.location().map(|l| l.line());
        refused
    })?;
    let Some(services) = root.get("services").and_then(Value::as_object) else {
        return Err(error(
            ErrorKind::BadRequest,
            "no_services",
            "The file has no services: a Compose file lists them under `services:`.",
        ));
    };
    if services.is_empty() || services.len() > MAX_SERVICES {
        return Err(error(
            ErrorKind::BadRequest,
            "service_count",
            "A Compose file to import has 1 to 50 services.",
        ));
    }
    let mut reader = Reader {
        dotenv: request
            .env_files
            .get(".env")
            .map_or_else(BTreeMap::new, |text| parse_env(text).into_iter().collect()),
        unset: BTreeSet::new(),
    };
    let names = kube_names(services.keys());
    let kube_of: BTreeMap<&str, &str> = services
        .keys()
        .map(String::as_str)
        .zip(names.iter().map(String::as_str))
        .collect();
    let mut missing = BTreeSet::new();
    // Interpolate unknown fields too, so missing variables are still reported.
    let specs: Vec<Spec> = services
        .values()
        .map(|v| {
            let expanded = reader.interpolate(v.clone());
            if expanded.is_object() {
                Spec::deserialize(expanded).map_err(|_error| {
                    error(
                        ErrorKind::BadRequest,
                        "invalid_yaml",
                        "A Compose service could not be read.",
                    )
                })
            } else {
                Ok(Spec::default())
            }
        })
        .collect::<Result<_, _>>()?;
    let mut out: Vec<ComposeService> = services
        .keys()
        .zip(&names)
        .zip(&specs)
        .map(|((compose_name, name), spec)| {
            service(compose_name, name, spec, &kube_of, request, &mut missing)
        })
        .collect();
    mark_shared_volumes(&mut out, &specs);
    link_databases(&mut out, &specs);
    for service in &mut out {
        if let (Some(counterpart), true) = (service.counterpart, service.ports.is_empty()) {
            service.ports.push(counterpart.port());
        }
    }
    Ok(Conversion {
        services: out,
        missing_env_files: missing.into_iter().collect(),
        unset: reader.unset.into_iter().collect(),
        wait_image: wait_image.to_owned(),
    })
}

struct Reader {
    dotenv: BTreeMap<String, String>,
    unset: BTreeSet<String>,
}

impl Reader {
    #[expect(
        clippy::disallowed_types,
        reason = "a Compose file the person wrote, read as it is"
    )]
    fn interpolate(&mut self, value: Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.text(&text)),
            Value::Array(items) => {
                Value::Array(items.into_iter().map(|v| self.interpolate(v)).collect())
            }
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(k, v)| (k, self.interpolate(v)))
                    .collect(),
            ),
            other @ (Value::Null | Value::Bool(_) | Value::Number(_)) => other,
        }
    }

    fn text(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('$') {
            out.push_str(rest.get(..at).unwrap_or_default());
            let after = rest.get(at + 1..).unwrap_or_default();
            if let Some(tail) = after.strip_prefix('$') {
                out.push('$');
                rest = tail;
            } else if let Some(braced) = after.strip_prefix('{')
                && let Some(end) = braced.find('}')
            {
                out.push_str(&self.lookup(braced.get(..end).unwrap_or_default()));
                rest = braced.get(end + 1..).unwrap_or_default();
            } else {
                let len = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                if len == 0 {
                    out.push('$');
                } else {
                    out.push_str(&self.lookup(after.get(..len).unwrap_or_default()));
                }
                rest = after.get(len..).unwrap_or_default();
            }
        }
        out.push_str(rest);
        out
    }

    /// `NAME`, `NAME:-default`, `NAME-default`, `NAME:?error`, `NAME?error`.
    fn lookup(&mut self, expression: &str) -> String {
        let split = expression
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(expression.len());
        let (name, operator) = expression.split_at(split);
        let value = self.dotenv.get(name).cloned();
        let (empty_too, default) = operator
            .strip_prefix(":-")
            .map_or_else(|| (false, operator.strip_prefix('-')), |d| (true, Some(d)));
        match (value, default) {
            (Some(v), Some(d)) if empty_too && v.is_empty() => self.text(d),
            (Some(v), _) => v,
            (None, Some(d)) => self.text(d),
            (None, None) => {
                self.unset.insert(name.to_owned());
                String::new()
            }
        }
    }
}

/// DNS labels for the Compose names, unique, at most [`SERVICE_NAME_MAX`] long.
fn kube_names<'a>(compose: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut taken = BTreeSet::new();
    compose
        .map(|name| {
            let base = label(name, SERVICE_NAME_MAX - 3);
            let base = if base.is_empty() {
                "app".to_owned()
            } else {
                base
            };
            let mut chosen = base.clone();
            let mut n = 2;
            while !taken.insert(chosen.clone()) {
                chosen = format!("{base}-{n}");
                n += 1;
            }
            chosen
        })
        .collect()
}

/// Lowercase letters, digits and single hyphens, starting with a letter.
fn label(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.to_ascii_lowercase().chars() {
        if c.is_ascii_lowercase() || (c.is_ascii_digit() && !out.is_empty()) {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= max {
            break;
        }
    }
    out.trim_end_matches('-').to_owned()
}

// An unreadable field must not discard its siblings or hide a request for host access.
#[derive(Deserialize, Default)]
#[serde(untagged)]
enum Field<T> {
    Read(T),
    Invalid(serde::de::IgnoredAny),
    #[default]
    #[serde(skip)]
    Missing,
}

impl<T> Field<T> {
    const fn read(&self) -> Option<&T> {
        if let Self::Read(v) = self {
            Some(v)
        } else {
            None
        }
    }
    const fn present(&self) -> bool {
        !matches!(self, Self::Missing)
    }
    fn checked(&self, key: &str, findings: &mut Vec<Finding>) -> Option<&T> {
        if matches!(self, Self::Invalid(_)) {
            findings.push(Finding::Unreadable {
                field: key.to_owned(),
            });
        }
        self.read()
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Spec {
    image: Field<String>,
    build: Field<Build>,
    healthcheck: Field<serde::de::IgnoredAny>,
    container_name: Field<String>,
    entrypoint: Field<Command>,
    command: Field<Command>,
    privileged: Field<Flag>,
    network_mode: Field<String>,
    pid: Field<Option<String>>,
    cap_add: Field<Vec<String>>,
    devices: Field<Vec<Device>>,
    ports: Field<Vec<Field<Port>>>,
    expose: Field<Vec<Field<Scalar>>>,
    depends_on: Field<Dependencies>,
    deploy: Field<Deploy>,
    scale: Field<Scalar>,
    env_file: Field<EnvFiles>,
    environment: Field<Environment>,
    volumes: Field<Vec<Field<Volume>>>,
    tmpfs: Field<Tmpfs>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Build {
    Short(String),
    Long { context: String },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Scalar {
    Text(String),
    Number(serde_json::Number),
    Bool(bool),
}
impl Scalar {
    fn text(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Number(n) => n.to_string(),
            Self::Bool(b) => b.to_string(),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Command {
    Line(String),
    Args(Vec<Field<Scalar>>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Port {
    Short(Scalar),
    Long {
        #[serde(default)]
        target: Field<Scalar>,
        #[serde(default)]
        published: Field<serde::de::IgnoredAny>,
        #[serde(default)]
        protocol: Field<String>,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Dependencies {
    Names(Vec<Field<Scalar>>),
    Conditions(
        #[expect(
            clippy::zero_sized_map_values,
            reason = "Compose maps dependency names to conditions. Only the keys are imported."
        )]
        BTreeMap<String, serde::de::IgnoredAny>,
    ),
}

#[derive(Deserialize)]
struct Deploy {
    #[serde(default)]
    replicas: Field<Scalar>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Environment {
    Map(BTreeMap<String, Field<Scalar>>),
    List(Vec<Field<Scalar>>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EnvFiles {
    One(String),
    Many(Vec<Field<EnvFile>>),
}
#[derive(Deserialize)]
#[serde(untagged)]
enum EnvFile {
    Short(String),
    Long {
        path: String,
        #[serde(default)]
        required: Field<bool>,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Tmpfs {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Volume {
    Short(String),
    Long {
        #[serde(default, rename = "type")]
        kind: Field<String>,
        #[serde(default)]
        source: Field<String>,
        #[serde(default)]
        target: Field<String>,
        #[serde(default)]
        read_only: Field<bool>,
    },
}

fn service(
    compose_name: &str,
    name: &str,
    spec: &Spec,
    kube_of: &BTreeMap<&str, &str>,
    request: &ComposeRequest,
    missing: &mut BTreeSet<String>,
) -> ComposeService {
    let mut findings = Vec::new();
    if name != compose_name {
        findings.push(Finding::Renamed);
    }
    let image = spec.image.read().cloned();
    if spec.build.present() {
        let context = match spec.build.read() {
            Some(Build::Short(path) | Build::Long { context: path }) => path.as_str(),
            None => ".",
        };
        findings.push(Finding::Build {
            context: context.to_owned(),
        });
    }
    refused_fields(spec, &mut findings);
    if spec.healthcheck.present() {
        findings.push(Finding::Healthcheck);
    }
    let (ports, published) = ports(spec, &mut findings);
    let depends_on = depends_on(spec)
        .into_iter()
        .filter_map(|d| kube_of.get(d.as_str()).map(|n| (*n).to_owned()))
        .collect();
    ComposeService {
        name: name.to_owned(),
        compose_name: compose_name.to_owned(),
        counterpart: image.as_deref().and_then(counterpart),
        managed: None,
        image,
        command: words(spec.entrypoint.read()),
        args: words(spec.command.read()),
        ports,
        published,
        variables: variables(spec, request, missing),
        volumes: volumes(spec, &mut findings),
        depends_on,
        replicas: replicas(spec),
        findings,
    }
}

/// The fields that need rights on the node, read as the Compose specification types them
/// [compose-spec]. A field that is there and does not read is [`Finding::Unreadable`]: Zeabur
/// cannot tell what it asks for.
///
/// [compose-spec]: https://github.com/compose-spec/compose-go/blob/main/schema/compose-spec.json
fn refused_fields(spec: &Spec, findings: &mut Vec<Finding>) {
    if spec
        .privileged
        .checked("privileged", findings)
        .is_some_and(|f| f.0)
    {
        findings.push(Finding::Privileged);
    }
    if spec
        .network_mode
        .checked("network_mode", findings)
        .is_some_and(|s| s == "host")
    {
        findings.push(Finding::HostNetwork);
    }
    if spec.pid.checked("pid", findings).and_then(|p| p.as_deref()) == Some("host") {
        findings.push(Finding::HostPid);
    }
    if let Some(capabilities) = spec.cap_add.checked("cap_add", findings)
        && !capabilities.is_empty()
    {
        findings.push(Finding::CapAdd {
            capabilities: capabilities.clone(),
        });
    }
    if spec
        .devices
        .checked("devices", findings)
        .is_some_and(|d| !d.is_empty())
    {
        findings.push(Finding::Devices);
    }
}

/// A Compose boolean such as `privileged`: a YAML boolean, or a string that compose-go's
/// `toBoolean` casts after interpolation [cast]: `true`, `y`, `yes` and `on` are true, `false`,
/// `n`, `no` and `off` are false, in any case. Another string does not read.
///
/// [cast]: https://github.com/compose-spec/compose-go/blob/main/loader/interpolate.go
struct Flag(bool);

impl<'de> Deserialize<'de> for Flag {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Text(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Bool(on) => Ok(Self(on)),
            Raw::Text(text) => match text.to_ascii_lowercase().as_str() {
                "true" | "y" | "yes" | "on" => Ok(Self(true)),
                "false" | "n" | "no" | "off" => Ok(Self(false)),
                _ => Err(serde::de::Error::custom(format!("invalid boolean: {text}"))),
            },
        }
    }
}

/// One item of `devices`: a `host:container[:permissions]` string, or a mapping with `source`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Device {
    Short(#[expect(dead_code, reason = "read to check its shape")] String),
    Long {
        #[expect(dead_code, reason = "read to check its shape")]
        source: String,
    },
}

fn counterpart(image: &str) -> Option<Counterpart> {
    match repository_name(image) {
        "postgres" | "postgis" => Some(Counterpart::Postgresql),
        "mysql" => Some(Counterpart::Mysql),
        "mariadb" => Some(Counterpart::Mariadb),
        "mongo" | "mongodb" => Some(Counterpart::Mongodb),
        "redis" | "valkey" | "redis-stack-server" => Some(Counterpart::Dragonfly),
        "minio" => Some(Counterpart::ObjectStorage),
        _ => None,
    }
}

fn strings(items: &[Field<Scalar>]) -> Vec<String> {
    items
        .iter()
        .filter_map(Field::read)
        .map(Scalar::text)
        .collect()
}

fn words(value: Option<&Command>) -> Vec<String> {
    match value {
        Some(Command::Line(line)) => split_words(line),
        Some(Command::Args(items)) => strings(items),
        None => Vec::new(),
    }
}

fn split_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"') | None, '\\') => {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
                started = true;
            }
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// The container ports, and whether Compose publishes any on the host.
fn ports(spec: &Spec, findings: &mut Vec<Finding>) -> (Vec<u16>, bool) {
    let mut found: Vec<u16> = Vec::new();
    let mut published = false;
    let mut add = |port: Option<u16>, udp: bool, findings: &mut Vec<Finding>| match port {
        Some(port) if udp => findings.push(Finding::UdpPort { port }),
        Some(port) if !found.contains(&port) => found.push(port),
        _ => {}
    };
    for entry in spec
        .ports
        .read()
        .into_iter()
        .flatten()
        .filter_map(Field::read)
    {
        if let Port::Long {
            target,
            published: host,
            protocol,
        } = entry
        {
            published |= host.present();
            let udp = protocol.read().is_some_and(|p| p == "udp");
            add(
                target
                    .read()
                    .and_then(|n| n.text().parse().ok())
                    .filter(|p| *p > 0),
                udp,
                findings,
            );
        } else if let Port::Short(value) = entry {
            let text = value.text();
            let (body, udp) = match text.split_once('/') {
                Some((body, protocol)) => (body.to_owned(), protocol == "udp"),
                None => (text.clone(), false),
            };
            published |= body.contains(':');
            let target = body.rsplit(':').next().unwrap_or(&body);
            let first = target.split('-').next().unwrap_or(target);
            add(first.parse().ok().filter(|p| *p > 0), udp, findings);
        }
    }
    for entry in spec.expose.read().into_iter().flatten() {
        if let Some(text) = entry.read().map(Scalar::text) {
            let (body, udp) = match text.split_once('/') {
                Some((body, protocol)) => (body.to_owned(), protocol == "udp"),
                None => (text, false),
            };
            let first = body.split('-').next().unwrap_or(&body);
            add(first.parse().ok().filter(|p| *p > 0), udp, findings);
        }
    }
    (found, published)
}

fn depends_on(spec: &Spec) -> Vec<String> {
    match spec.depends_on.read() {
        Some(Dependencies::Conditions(map)) => map.keys().cloned().collect(),
        Some(Dependencies::Names(list)) => strings(list),
        None => Vec::new(),
    }
}

fn replicas(spec: &Spec) -> u32 {
    let count = |field: &Field<Scalar>| field.read()?.text().trim().parse::<u64>().ok();
    let deployed = spec.deploy.read().and_then(|d| count(&d.replicas));
    let scale = count(&spec.scale);
    if scale == Some(0) || deployed == Some(0) {
        return 0;
    }
    u32::try_from(deployed.or(scale).unwrap_or(1).min(MAX_REPLICAS)).unwrap_or(1)
}

/// `env_file` first, then `environment` over it.
fn variables(
    spec: &Spec,
    request: &ComposeRequest,
    missing: &mut BTreeSet<String>,
) -> Vec<ComposeVariable> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (path, required) in env_file_paths(spec.env_file.read()) {
        let key = path.strip_prefix("./").unwrap_or(&path);
        let text = request
            .env_files
            .get(key)
            .or_else(|| request.env_files.get(&path));
        match text {
            Some(text) => pairs.extend(parse_env(text)),
            None if required => {
                missing.insert(key.to_owned());
            }
            None => {}
        }
    }
    match spec.environment.read() {
        Some(Environment::Map(map)) => {
            pairs.extend(map.iter().map(|(name, value)| {
                (
                    name.clone(),
                    value.read().map_or_else(String::new, Scalar::text),
                )
            }));
        }
        Some(Environment::List(items)) => {
            pairs.extend(
                items
                    .iter()
                    .filter_map(Field::read)
                    .map(Scalar::text)
                    .map(|item| {
                        let (name, value) = item.split_once('=').unwrap_or((&item, ""));
                        (name.to_owned(), value.to_owned())
                    }),
            );
        }
        None => {}
    }
    let mut out: Vec<ComposeVariable> = Vec::new();
    for (name, value) in pairs {
        out.retain(|v| v.name != name);
        out.push(ComposeVariable {
            name,
            value,
            refers: None,
        });
    }
    out
}

fn env_file_paths(value: Option<&EnvFiles>) -> Vec<(String, bool)> {
    match value {
        Some(EnvFiles::One(path)) => vec![(path.clone(), true)],
        Some(EnvFiles::Many(items)) => items
            .iter()
            .filter_map(Field::read)
            .map(|v| match v {
                EnvFile::Short(path) => (path.clone(), true),
                EnvFile::Long { path, required } => {
                    (path.clone(), required.read().copied().unwrap_or(true))
                }
            })
            .collect(),
        None => Vec::new(),
    }
}

/// `KEY=value` lines, as Compose reads an env file.
fn parse_env(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (name, value) = line.split_once('=')?;
            let value = value.trim();
            let value = ['"', '\'']
                .iter()
                .find_map(|q| value.strip_prefix(*q).and_then(|v| v.strip_suffix(*q)))
                .unwrap_or(value);
            Some((name.trim().to_owned(), value.to_owned()))
        })
        .collect()
}

fn volumes(spec: &Spec, findings: &mut Vec<Finding>) -> Vec<ComposeVolume> {
    let mut out: Vec<ComposeVolume> = Vec::new();
    for (kind, source, target, read_only) in mounts(spec) {
        let Some(target) = target else { continue };
        match kind {
            Mount::Bind if source.ends_with("docker.sock") => {
                findings.push(Finding::DockerSocket { source });
            }
            Mount::Bind => findings.push(Finding::HostPath { source, target }),
            Mount::Tmpfs => findings.push(Finding::Tmpfs { target }),
            Mount::Volume => {
                let base = if source.is_empty() {
                    "data".to_owned()
                } else {
                    label(&source, 20)
                };
                let base = if base.is_empty() {
                    "data".to_owned()
                } else {
                    base
                };
                let mut name = base.clone();
                let mut n = 2;
                while out.iter().any(|v| v.name == name) {
                    name = format!("{base}-{n}");
                    n += 1;
                }
                out.push(ComposeVolume {
                    name,
                    mount_path: target,
                    read_only,
                });
            }
        }
    }
    let paths = match spec.tmpfs.checked("tmpfs", findings) {
        Some(Tmpfs::One(path)) => std::slice::from_ref(path),
        Some(Tmpfs::Many(paths)) => paths.as_slice(),
        None => &[],
    };
    for path in paths {
        let target = path.split_once(':').map_or(path.as_str(), |(path, _)| path);
        findings.push(Finding::Tmpfs {
            target: target.to_owned(),
        });
    }
    out
}

enum Mount {
    Volume,
    Bind,
    Tmpfs,
}

/// `source:target[:mode]` or `target`; a source that is a path is a bind mount.
fn short_volume(text: &str) -> (Mount, String, Option<String>, bool) {
    let parts: Vec<&str> = text.split(':').collect();
    let (source, target, mode) = match parts.as_slice() {
        [target] => ("", *target, ""),
        [source, target] => (*source, *target, ""),
        [source, target, mode, ..] => (*source, *target, *mode),
        [] => ("", "", ""),
    };
    let read_only = mode.split(',').any(|m| m == "ro");
    let kind = if source.starts_with(['/', '.', '~', '$']) {
        Mount::Bind
    } else {
        Mount::Volume
    };
    let target = (!target.is_empty()).then(|| target.to_owned());
    (kind, source.to_owned(), target, read_only)
}

fn mounts(spec: &Spec) -> impl Iterator<Item = (Mount, String, Option<String>, bool)> {
    spec.volumes
        .read()
        .into_iter()
        .flatten()
        .filter_map(Field::read)
        .map(|volume| match volume {
            Volume::Short(text) => short_volume(text),
            Volume::Long {
                kind,
                source,
                target,
                read_only,
            } => {
                let mount = match kind.read().map(String::as_str) {
                    Some("bind") => Mount::Bind,
                    Some("tmpfs") => Mount::Tmpfs,
                    _ => Mount::Volume,
                };
                (
                    mount,
                    source.read().cloned().unwrap_or_default(),
                    target.read().filter(|s| !s.is_empty()).cloned(),
                    read_only.read().copied().unwrap_or(false),
                )
            }
        })
}

/// Named volumes that several services mount: each service gets its own claim, so say so.
fn mark_shared_volumes(out: &mut [ComposeService], services: &[Spec]) {
    let mut users: BTreeMap<String, usize> = BTreeMap::new();
    let named: Vec<Vec<String>> = services
        .iter()
        .map(|spec| {
            mounts(spec)
                .filter_map(|(kind, source, ..)| {
                    (matches!(kind, Mount::Volume) && !source.is_empty()).then_some(source)
                })
                .collect()
        })
        .collect();
    for volume in named.iter().flatten() {
        *users.entry(volume.clone()).or_default() += 1;
    }
    for (service, volumes) in out.iter_mut().zip(named) {
        service.findings.extend(
            volumes
                .into_iter()
                .filter(|volume| users.get(volume).is_some_and(|n| *n > 1))
                .map(|volume| Finding::SharedVolume { volume }),
        );
    }
}

/// What a database service sets for its clients, read from its variables.
#[derive(Default)]
struct Credentials {
    user: Option<String>,
    password: Option<String>,
    database: Option<String>,
    /// The service speaks HTTP: an `http://` or `https://` URL to it is its URL.
    http: bool,
}

fn credentials(service: &ComposeService) -> Credentials {
    let get = |names: &[&str]| {
        names.iter().find_map(|n| {
            service
                .variables
                .iter()
                .find(|v| v.name == *n && !v.value.is_empty())
                .map(|v| v.value.clone())
        })
    };
    match service.counterpart {
        Some(Counterpart::Postgresql) => {
            let user = get(&["POSTGRES_USER"]).unwrap_or_else(|| "postgres".to_owned());
            Credentials {
                password: get(&["POSTGRES_PASSWORD"]),
                database: get(&["POSTGRES_DB"]).or_else(|| Some(user.clone())),
                user: Some(user),
                http: false,
            }
        }
        Some(Counterpart::Mysql | Counterpart::Mariadb) => Credentials {
            user: get(&["MYSQL_USER", "MARIADB_USER"]),
            password: get(&[
                "MYSQL_PASSWORD",
                "MARIADB_PASSWORD",
                "MYSQL_ROOT_PASSWORD",
                "MARIADB_ROOT_PASSWORD",
            ]),
            database: get(&["MYSQL_DATABASE", "MARIADB_DATABASE"]),
            http: false,
        },
        Some(Counterpart::Mongodb) => Credentials {
            user: get(&["MONGO_INITDB_ROOT_USERNAME"]),
            password: get(&["MONGO_INITDB_ROOT_PASSWORD"]),
            database: get(&["MONGO_INITDB_DATABASE"]),
            http: false,
        },
        Some(Counterpart::Dragonfly) => Credentials {
            password: get(&["REDIS_PASSWORD", "VALKEY_PASSWORD"]).or_else(|| {
                let args = &service.args;
                args.iter()
                    .position(|a| a == "--requirepass")
                    .and_then(|i| args.get(i + 1).cloned())
            }),
            ..Credentials::default()
        },
        // The root user and password, or their older names.
        Some(Counterpart::ObjectStorage) => Credentials {
            user: get(&["MINIO_ROOT_USER", "MINIO_ACCESS_KEY"]),
            password: get(&["MINIO_ROOT_PASSWORD", "MINIO_SECRET_KEY"]),
            database: None,
            http: true,
        },
        None => Credentials::default(),
    }
}

const URL_SCHEMES: [&str; 8] = [
    "postgres",
    "postgresql",
    "mysql",
    "mariadb",
    "mongodb",
    "redis",
    "rediss",
    "valkey",
];

/// Marks the variables of other services that point at a database service.
fn link_databases(out: &mut [ComposeService], services: &[Spec]) {
    let databases: Vec<(String, Vec<String>, Credentials)> = out
        .iter()
        .zip(services)
        .filter(|(s, _)| s.counterpart.is_some())
        .map(|(s, spec)| {
            let mut hosts = vec![s.name.clone(), s.compose_name.clone()];
            if let Some(container) = spec.container_name.read() {
                hosts.push(container.clone());
            }
            (s.name.clone(), hosts, credentials(s))
        })
        .collect();
    for service in out.iter_mut() {
        let mut connections = BTreeMap::<String, BTreeSet<String>>::new();
        for variable in &mut service.variables {
            let matches: Vec<_> = databases
                .iter()
                .filter(|(db, ..)| *db != service.name)
                .filter_map(|(db, hosts, creds)| {
                    part_of(variable, hosts, creds).map(|part| Refers {
                        service: db.clone(),
                        part,
                    })
                })
                .collect();
            variable.refers = match matches.as_slice() {
                [] => None,
                [one] => Some(one.clone()),
                _ => {
                    service.findings.push(Finding::AmbiguousConnection {
                        variable: variable.name.clone(),
                        services: matches.into_iter().map(|r| r.service).collect(),
                    });
                    None
                }
            };
            let name = variable.name.to_ascii_uppercase();
            if let Some(prefix) = [
                "HOST",
                "URL",
                "URI",
                "ENDPOINT",
                "ACCESS_KEY_ID",
                "ACCESS_KEY",
            ]
            .iter()
            .find_map(|suffix| name.strip_suffix(suffix))
            .filter(|_| !name.ends_with("SECRET_ACCESS_KEY"))
            {
                let linked = connections.entry(prefix.to_owned()).or_default();
                if let Some(reference) = &variable.refers
                    && matches!(reference.part, Part::Host | Part::Url | Part::User)
                {
                    linked.insert(reference.service.clone());
                }
            }
        }
        link_credentials(service, &databases, &connections);
    }
}

fn link_credentials(
    service: &mut ComposeService,
    databases: &[(String, Vec<String>, Credentials)],
    connections: &BTreeMap<String, BTreeSet<String>>,
) {
    // Match the credential to its connection before comparing the value.
    for variable in &mut service.variables {
        let name = variable.name.to_ascii_uppercase();
        let Some((prefix, suffix)) = [
            "PASSWORD",
            "PASSWD",
            "PASS",
            "PWD",
            "PW",
            "SECRET_ACCESS_KEY",
            "SECRET_KEY",
            "TOKEN",
            "SECRET",
            "KEY",
        ]
        .into_iter()
        .find_map(|suffix| name.strip_suffix(suffix).map(|prefix| (prefix, suffix))) else {
            continue;
        };
        if variable.value.is_empty() {
            continue;
        }
        let targets: Vec<_> = databases
            .iter()
            .filter(|(db, ..)| *db != service.name)
            .filter(|(db, ..)| {
                if let Some(linked) = connections.get(prefix) {
                    return linked.contains(db);
                }
                service.depends_on.contains(db)
                    && (matches!(prefix, "DB_" | "DATABASE_")
                        || prefix.trim_end_matches('_').eq_ignore_ascii_case(db))
            })
            .collect();
        let (db, _, creds) = match targets.as_slice() {
            [] => continue,
            [only] => *only,
            _ => {
                service.findings.push(Finding::AmbiguousConnection {
                    variable: variable.name.clone(),
                    services: targets.into_iter().map(|(name, ..)| name.clone()).collect(),
                });
                variable.refers = None;
                continue;
            }
        };
        let password = match suffix {
            "SECRET_ACCESS_KEY" | "SECRET_KEY" => creds.http,
            "TOKEN" | "SECRET" | "KEY" => false,
            _ => true,
        };
        let part = if password && creds.password.as_ref() == Some(&variable.value) {
            Part::Password
        } else {
            Part::Mention
        };
        variable.refers = Some(Refers {
            service: db.clone(),
            part,
        });
    }
}

fn part_of(variable: &ComposeVariable, hosts: &[String], creds: &Credentials) -> Option<Part> {
    let value = variable.value.as_str();
    let upper = variable.name.to_ascii_uppercase();
    let secret = ["PASS", "PWD", "TOKEN", "SECRET"]
        .iter()
        .any(|word| upper.contains(word))
        || upper.ends_with("PW")
        || upper.ends_with("KEY")
        || upper
            .split(['_', '-', '.'])
            .any(|word| matches!(word, "KEY" | "PW"));
    if let Some((scheme, rest)) = value.split_once("://") {
        let authority = rest.split(['/', '?']).next().unwrap_or(rest);
        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        let host = host_port.split(':').next().unwrap_or(host_port);
        if hosts.iter().any(|h| h == host) {
            return Some(
                if !secret
                    && (URL_SCHEMES.contains(&scheme)
                        || (creds.http && matches!(scheme, "http" | "https")))
                {
                    Part::Url
                } else {
                    Part::Mention
                },
            );
        }
    }
    let (host, valid_port) = value
        .split_once(':')
        .map_or((value, true), |(h, p)| (h, p.parse::<u16>().is_ok()));
    let is_host = valid_port && hosts.iter().any(|h| h == host);
    let same = |wanted: &Option<String>| wanted.as_deref() == Some(value);
    let user = same(&creds.user);
    let access_key = creds.http
        && !upper.contains("SECRET")
        && (upper.ends_with("ACCESS_KEY_ID") || upper.ends_with("ACCESS_KEY"));
    if access_key && user {
        return Some(Part::User);
    }
    // The connection decides which database a password belongs to.
    if secret {
        return is_host.then_some(Part::Mention);
    }
    let database = same(&creds.database);
    let db_name = upper.ends_with("DATABASE")
        || upper.ends_with("_DB")
        || upper.ends_with("DBNAME")
        || upper.ends_with("DB_NAME")
        || upper.ends_with("DATABASE_NAME");
    let mut named = [
        (upper.contains("HOST"), is_host, Part::Host),
        (upper.contains("USER"), user, Part::User),
        (db_name, database, Part::Database),
    ]
    .into_iter()
    .filter(|(hint, ..)| *hint);
    if let Some((_, matches, part)) = named.next() {
        return (matches && named.next().is_none()).then_some(part);
    }
    match (is_host, user || same(&creds.password), database) {
        (true, false, false) => Some(Part::Host),
        (false, false, true) if upper == "DB" || upper.ends_with("NAME") => Some(Part::Database),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const WAIT: &str = "busybox:1.37.0";

    #[test]
    fn every_image_with_a_counterpart_is_a_data_store() {
        for image in [
            "postgres",
            "postgis",
            "mysql",
            "mariadb",
            "mongo",
            "mongodb",
            "redis",
            "valkey",
            "redis-stack-server",
            "minio",
        ] {
            assert!(counterpart(image).is_some(), "{image} has no counterpart");
            assert!(
                zeabur_model::adapters::images::data_store_image(image).is_some(),
                "{image} is not a data store"
            );
        }
    }

    fn convert_yaml(yaml: &str, env_files: &[(&str, &str)]) -> Conversion {
        let request = ComposeRequest {
            yaml: yaml.to_owned(),
            env_files: env_files
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        };
        convert(&request, WAIT).unwrap()
    }

    fn find<'a>(c: &'a Conversion, name: &str) -> &'a ComposeService {
        c.services.iter().find(|s| s.name == name).unwrap()
    }

    fn refers(s: &ComposeService, variable: &str) -> Option<(String, Part)> {
        let found = s.variables.iter().find(|v| v.name == variable);
        let r = found.and_then(|v| v.refers.as_ref())?;
        Some((r.service.clone(), r.part))
    }

    const WEB_APP: &str = r#"
x-common: &common
  restart: unless-stopped
services:
  web:
    <<: *common
    image: ghcr.io/acme/web:${WEB_TAG:-1.4}
    command: node server.js --port "3000"
    ports: ["8080:3000"]
    env_file: [./web.env, {path: ./optional.env, required: false}]
    environment:
      DATABASE_URL: postgres://acme:${DB_PASSWORD}@db:5432/acme
      DB_HOST: db
      DB_USER: acme
      DB_NAME: acme
      DB_PASSWORD: ${DB_PASSWORD}
      REDIS_URL: redis://cache:6379
      JDBC: jdbc:postgresql://db:5432/acme
      PRICE: $$5
    depends_on:
      db: {condition: service_healthy}
      cache: {condition: service_started}
    deploy: {replicas: 3}
  db:
    image: postgres:16
    environment:
      - POSTGRES_USER=acme
      - POSTGRES_PASSWORD=${DB_PASSWORD}
      - POSTGRES_DB=acme
    volumes: [db_data:/var/lib/postgresql/data]
    healthcheck: {test: ["CMD", "pg_isready"]}
  cache:
    image: valkey/valkey:8
    expose: ["6379"]
volumes:
  db_data: {}
"#;

    #[test]
    fn web_app_with_postgres_and_valkey() {
        let c = convert_yaml(
            WEB_APP,
            &[
                (".env", "DB_PASSWORD=s3cret\n"),
                ("web.env", "LOG=info\nDB_HOST=old\n"),
            ],
        );
        assert_eq!(c.missing_env_files, Vec::<String>::new());
        assert_eq!(c.unset, Vec::<String>::new());
        assert_eq!(c.wait_image, WAIT);

        let web = find(&c, "web");
        assert_eq!(web.image.as_deref(), Some("ghcr.io/acme/web:1.4"));
        assert_eq!(web.counterpart, None);
        assert_eq!(web.args, ["node", "server.js", "--port", "3000"]);
        assert_eq!(web.ports, [3000]);
        assert!(web.published);
        assert_eq!(web.replicas, 3);
        assert_eq!(web.depends_on, ["cache", "db"]);
        let names: Vec<&str> = web.variables.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(
            names[..2],
            ["LOG", "DATABASE_URL"],
            "environment wins over env_file"
        );
        assert_eq!(refers(web, "DATABASE_URL"), Some(("db".into(), Part::Url)));
        assert_eq!(refers(web, "DB_HOST"), Some(("db".into(), Part::Host)));
        assert_eq!(
            refers(web, "DB_PASSWORD"),
            Some(("db".into(), Part::Password))
        );
        assert_eq!(refers(web, "DB_USER"), Some(("db".into(), Part::User)));
        assert_eq!(refers(web, "DB_NAME"), Some(("db".into(), Part::Database)));
        assert_eq!(refers(web, "REDIS_URL"), Some(("cache".into(), Part::Url)));
        assert_eq!(refers(web, "JDBC"), Some(("db".into(), Part::Mention)));
        assert_eq!(refers(web, "PRICE"), None);
        assert_eq!(
            web.variables
                .iter()
                .find(|v| v.name == "PRICE")
                .unwrap()
                .value,
            "$5"
        );

        let db = find(&c, "db");
        assert_eq!(db.counterpart, Some(Counterpart::Postgresql));
        assert!(!db.published);
        assert_eq!(db.volumes[0].name, "db-data");
        assert_eq!(db.volumes[0].mount_path, "/var/lib/postgresql/data");
        assert_eq!(db.findings, [Finding::Healthcheck]);
        assert_eq!(find(&c, "cache").counterpart, Some(Counterpart::Dragonfly));
        assert_eq!(find(&c, "cache").ports, [6379]);
    }

    #[test]
    fn compose_uses_the_field_name_when_postgres_values_match() {
        let converted = convert_yaml(
            r"
services:
  web:
    image: example/web
    environment:
      DB_HOST: postgres
      DB_USER: postgres
      DB_PASSWORD: postgres
      DB_NAME: postgres
      OTHER: postgres
      APP_NAME: postgres
      DB_USER_PASSWORD: postgres
  postgres:
    image: postgres:16
    environment: {POSTGRES_PASSWORD: postgres}
",
            &[],
        );
        let web = find(&converted, "web");
        for (name, part) in [
            ("DB_HOST", Part::Host),
            ("DB_USER", Part::User),
            ("DB_PASSWORD", Part::Password),
            ("DB_NAME", Part::Database),
        ] {
            assert_eq!(refers(web, name), Some(("postgres".into(), part)), "{name}");
        }
        assert_eq!(refers(web, "OTHER"), None);
        assert_eq!(refers(web, "APP_NAME"), None);
        assert_eq!(
            refers(web, "DB_USER_PASSWORD"),
            Some(("postgres".into(), Part::Mention))
        );
    }

    #[test]
    fn a_variable_matching_two_databases_stays_as_written() {
        let converted = convert_yaml(
            r"
services:
  web:
    image: example/web
    environment: {DB_USER: postgres}
  first:
    image: postgres:16
  second:
    image: postgres:16
",
            &[],
        );
        assert_eq!(refers(find(&converted, "web"), "DB_USER"), None);
    }

    #[test]
    fn minio_clients_point_at_its_url_and_keys() {
        let c = convert_yaml(
            r"
services:
  app:
    image: ghcr.io/acme/app:1
    environment:
      S3_ENDPOINT: http://minio:9000
      S3_ACCESS_KEY_ID: acme
      S3_SECRET_ACCESS_KEY: s3cret
      S3_BUCKET: uploads
  minio:
    image: minio/minio:RELEASE.2025-01-01T00-00-00Z
    command: server /data
    environment:
      MINIO_ROOT_USER: acme
      MINIO_ROOT_PASSWORD: s3cret
",
            &[],
        );
        let app = find(&c, "app");
        assert_eq!(
            find(&c, "minio").counterpart,
            Some(Counterpart::ObjectStorage)
        );
        assert_eq!(
            refers(app, "S3_ENDPOINT"),
            Some(("minio".into(), Part::Url))
        );
        assert_eq!(
            refers(app, "S3_ACCESS_KEY_ID"),
            Some(("minio".into(), Part::User))
        );
        assert_eq!(
            refers(app, "S3_SECRET_ACCESS_KEY"),
            Some(("minio".into(), Part::Password))
        );
        assert_eq!(refers(app, "S3_BUCKET"), None);

        let same = convert_yaml(
            r"
services:
  app:
    image: ghcr.io/acme/app:1
    environment:
      S3_ACCESS_KEY_ID: minioadmin
      BACKUP_ACCESS_KEY: minioadmin
      S3_SECRET_ACCESS_KEY: minioadmin
  minio:
    image: minio/minio:RELEASE.2025-01-01T00-00-00Z
    environment:
      MINIO_ROOT_USER: minioadmin
      MINIO_ROOT_PASSWORD: minioadmin
",
            &[],
        );
        let app = find(&same, "app");
        assert_eq!(
            refers(app, "BACKUP_ACCESS_KEY"),
            Some(("minio".into(), Part::User))
        );
        assert_eq!(
            refers(app, "S3_ACCESS_KEY_ID"),
            Some(("minio".into(), Part::User))
        );
        assert_eq!(
            refers(app, "S3_SECRET_ACCESS_KEY"),
            Some(("minio".into(), Part::Password))
        );
    }

    #[test]
    fn a_secret_key_follows_its_access_key_to_the_object_store() {
        for (first, second) in [
            ("S3_ACCESS_KEY", "S3_SECRET_ACCESS_KEY"),
            ("S3_ACCESS_KEY", "S3_SECRET_KEY"),
            ("AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"),
            ("ACCESS_KEY", "SECRET_KEY"),
        ] {
            let c = convert_yaml(
                &format!(
                    r"
services:
  app:
    image: ghcr.io/acme/app:1
    environment:
      {first}: acme
      {second}: s3cret
  minio:
    image: minio/minio:RELEASE.2025-01-01T00-00-00Z
    environment:
      MINIO_ROOT_USER: acme
      MINIO_ROOT_PASSWORD: s3cret
"
                ),
                &[],
            );
            let app = find(&c, "app");
            assert_eq!(refers(app, first), Some(("minio".into(), Part::User)));
            assert_eq!(
                refers(app, second),
                Some(("minio".into(), Part::Password)),
                "{first} and {second}"
            );
        }
    }

    #[test]
    fn credentials_are_not_hosts() {
        let c = convert_yaml(
            r"
services:
  db:
    image: postgres
    environment: {POSTGRES_PASSWORD: local}
  web:
    image: web
    environment:
      ADMIN_PASSWORD: db
      API_KEY: db
      TOKEN: db
      SECRET: db
      DB_HOST: db
      DB_PASSWD: local
      DB_PWD: local
      DB_PW: local
      DB_TOKEN: local
      DB_SECRET: local
      DB_KEY: local
      VALKEY_HOST: cache
  cache:
    image: valkey/valkey:8
",
            &[],
        );
        let web = find(&c, "web");
        for name in [
            "ADMIN_PASSWORD",
            "API_KEY",
            "TOKEN",
            "SECRET",
            "DB_TOKEN",
            "DB_SECRET",
            "DB_KEY",
        ] {
            assert_eq!(refers(web, name), Some(("db".into(), Part::Mention)));
        }
        assert_eq!(
            refers(web, "VALKEY_HOST"),
            Some(("cache".into(), Part::Host))
        );
        for name in ["DB_PASSWD", "DB_PWD", "DB_PW"] {
            assert_eq!(refers(web, name), Some(("db".into(), Part::Password)));
        }
    }

    #[test]
    fn database_credentials_follow_the_connection() {
        let c = convert_yaml(
            r"
services:
  web:
    image: web
    environment: {DB_HOST: second, DB_PASSWORD: local, MODE: local, ADMIN_PASSWORD: local}
  worker:
    image: worker
    environment: {DB_PASSWORD: local}
  batch:
    image: worker
    depends_on: [first]
    environment: {DB_PASSWORD: local}
  report:
    image: worker
    depends_on: [first, second]
    environment: {DB_PASSWORD: local}
  first:
    image: postgres
    environment: {POSTGRES_PASSWORD: local}
  second:
    image: postgres
    environment: {POSTGRES_PASSWORD: local}
",
            &[],
        );
        let web = find(&c, "web");
        assert_eq!(
            refers(web, "DB_PASSWORD"),
            Some(("second".into(), Part::Password))
        );
        assert_eq!(refers(web, "MODE"), None);
        assert_eq!(refers(web, "ADMIN_PASSWORD"), None);
        assert_eq!(refers(find(&c, "worker"), "DB_PASSWORD"), None);
        assert_eq!(
            refers(find(&c, "batch"), "DB_PASSWORD"),
            Some(("first".into(), Part::Password))
        );
        let report = find(&c, "report");
        assert_eq!(refers(report, "DB_PASSWORD"), None);
        assert_eq!(
            report.findings,
            [Finding::AmbiguousConnection {
                variable: "DB_PASSWORD".into(),
                services: vec!["first".into(), "second".into()],
            }]
        );
    }

    #[test]
    fn missing_files_and_unset_variables_are_listed() {
        let c = convert_yaml(WEB_APP, &[]);
        assert_eq!(c.missing_env_files, ["web.env"]);
        assert_eq!(c.unset, ["DB_PASSWORD"]);
        // An empty password matches nothing.
        assert_eq!(refers(find(&c, "web"), "DB_PASSWORD"), None);
    }

    #[test]
    fn host_access_is_listed_and_left_out() {
        let c = convert_yaml(
            r#"
services:
  agent:
    build: ./agent
    privileged: true
    network_mode: host
    cap_add: [NET_ADMIN]
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - ./config:/etc/agent:ro
      - type: tmpfs
        target: /tmp
  Proxy_1:
    image: traefik:v3.2
    build: {context: ./proxy}
    ports: ["80:80", "53:53/udp", {target: 443, published: 443}]
    volumes: [certs:/certs, shared:/srv]
  files:
    image: nginx:1.29
    volumes: [shared:/usr/share/nginx/html:ro]
"#,
            &[],
        );
        let agent = find(&c, "agent");
        assert_eq!(agent.image, None);
        assert_eq!(agent.volumes, []);
        let (tmpfs, others) = agent.findings.split_last().unwrap();
        assert_eq!(
            serde_json::to_value(tmpfs).unwrap(),
            json!({"type": "tmpfs", "target": "/tmp"})
        );
        assert_eq!(
            others,
            [
                Finding::Build {
                    context: "./agent".into()
                },
                Finding::Privileged,
                Finding::HostNetwork,
                Finding::CapAdd {
                    capabilities: vec!["NET_ADMIN".into()]
                },
                Finding::DockerSocket {
                    source: "/var/run/docker.sock".into()
                },
                Finding::HostPath {
                    source: "./config".into(),
                    target: "/etc/agent".into()
                },
            ]
        );
        let proxy = find(&c, "proxy-1");
        assert_eq!(proxy.compose_name, "Proxy_1");
        assert_eq!(proxy.ports, [80, 443]);
        assert!(proxy.findings.contains(&Finding::Renamed));
        assert!(proxy.findings.contains(&Finding::UdpPort { port: 53 }));
        assert!(proxy.findings.contains(&Finding::SharedVolume {
            volume: "shared".into()
        }));
        let files = find(&c, "files");
        assert!(files.volumes[0].read_only);
        assert_eq!(
            files.findings,
            [Finding::SharedVolume {
                volume: "shared".into()
            }]
        );
    }

    fn agent_findings(fields: &str, env: &str) -> Vec<Finding> {
        let yaml = format!("services:\n  agent:\n    image: example/agent:1\n{fields}");
        let c = convert_yaml(&yaml, &[(".env", env)]);
        find(&c, "agent").findings.clone()
    }

    #[test]
    fn a_shared_database_alias_needs_a_choice() {
        let c = convert_yaml(
            "services:
  one: {image: postgres, container_name: db}
  two: {image: postgres, container_name: db}
  web: {image: nginx, environment: {DB_HOST: db}}",
            &[],
        );
        let web = find(&c, "web");
        assert!(refers(web, "DB_HOST").is_none());
        assert_eq!(
            web.findings,
            [Finding::AmbiguousConnection {
                variable: "DB_HOST".into(),
                services: vec!["one".into(), "two".into()]
            }]
        );
    }

    #[test]
    fn temporary_folders_are_listed_with_their_paths() {
        assert_eq!(
            serde_json::to_value(agent_findings("    tmpfs: /run", "")).unwrap(),
            json!([{"type": "tmpfs", "target": "/run"}])
        );
        assert_eq!(
            serde_json::to_value(agent_findings("    tmpfs: [/run, /cache:mode=1777]", ""))
                .unwrap(),
            json!([{"type": "tmpfs", "target": "/run"}, {"type": "tmpfs", "target": "/cache"}])
        );
    }

    #[test]
    fn each_form_compose_reads_as_privileged_is_listed() {
        for value in [
            "true",
            "\"true\"",
            "TRUE",
            "\"True\"",
            "yes",
            "\"Y\"",
            "on",
            "\"${PRIV}\"",
        ] {
            assert_eq!(
                agent_findings(&format!("    privileged: {value}\n"), "PRIV=true"),
                [Finding::Privileged],
                "privileged: {value}"
            );
        }
        for value in ["false", "\"false\"", "no", "\"off\"", "\"N\""] {
            assert_eq!(
                agent_findings(&format!("    privileged: {value}\n"), ""),
                [],
                "privileged: {value}"
            );
        }
    }

    #[test]
    fn each_form_of_cap_add_is_listed() {
        let capabilities = |fields: &str, env: &str| match agent_findings(fields, env).as_slice() {
            [Finding::CapAdd { capabilities }] => capabilities.clone(),
            other => panic!("{fields}: {other:?}"),
        };
        assert_eq!(
            capabilities("    cap_add: [NET_ADMIN, SYS_ADMIN]\n", ""),
            ["NET_ADMIN", "SYS_ADMIN"]
        );
        assert_eq!(
            capabilities("    cap_add:\n      - CAP_SYS_ADMIN\n", ""),
            ["CAP_SYS_ADMIN"]
        );
        assert_eq!(
            capabilities("    cap_add: [\"${CAP}\"]\n", "CAP=ALL"),
            ["ALL"]
        );
        assert_eq!(agent_findings("    cap_add: []\n", ""), []);
    }

    #[test]
    fn host_namespaces_read_after_interpolation() {
        assert_eq!(
            agent_findings("    network_mode: ${MODE}\n    pid: ${MODE}\n", "MODE=host"),
            [Finding::HostNetwork, Finding::HostPid]
        );
        assert_eq!(
            agent_findings("    network_mode: bridge\n    pid: null\n", ""),
            []
        );
        assert_eq!(
            agent_findings(
                "    devices: [/dev/fuse, {source: /dev/kvm, target: /dev/kvm}]\n",
                ""
            ),
            [Finding::Devices]
        );
    }

    #[test]
    fn a_host_access_field_that_does_not_read_is_listed() {
        let unreadable = |field: &str| Finding::Unreadable {
            field: field.to_owned(),
        };
        for (fields, field) in [
            ("    privileged: maybe\n", "privileged"),
            ("    privileged: 1\n", "privileged"),
            ("    privileged: [true]\n", "privileged"),
            ("    cap_add: NET_ADMIN\n", "cap_add"),
            ("    cap_add: [NET_ADMIN, {name: SYS_ADMIN}]\n", "cap_add"),
            ("    network_mode: {mode: host}\n", "network_mode"),
            ("    pid: [host]\n", "pid"),
            ("    devices: /dev/fuse\n", "devices"),
            ("    devices: [{target: /dev/kvm}]\n", "devices"),
        ] {
            assert_eq!(agent_findings(fields, ""), [unreadable(field)], "{fields}");
        }
    }

    #[test]
    fn bad_input_is_refused_with_a_code() {
        let code = |yaml: &str| {
            let request = ComposeRequest {
                yaml: yaml.to_owned(),
                env_files: BTreeMap::new(),
            };
            convert(&request, WAIT).unwrap_err()
        };
        let broken = code("services:\n  web:\n    image: [a\n");
        assert_eq!(broken.code, "invalid_yaml");
        assert!(broken.line.is_some());
        assert_eq!(code("version: '3'\n").code, "no_services");
        assert_eq!(code(&"#".repeat(MAX_YAML + 1)).code, "too_large");
    }

    #[test]
    fn malformed_fields_do_not_hide_host_access_or_valid_siblings() {
        let imported = convert_yaml(
            "services:
  api:
    image: nginx
    privileged: true
    devices: {wrong: true}
    command: [run, 42, false]
    ports: [bad, {target: 80, published: 8080}]
    volumes: [{type: bind, source: /srv, target: /data}]
    deploy: {replicas: 3}
    environment: {RETRIES: 5}
",
            &[],
        );
        let api = find(&imported, "api");
        assert_eq!(api.args, ["run", "42", "false"]);
        assert_eq!(api.ports, [80]);
        assert!(api.published);
        assert_eq!(api.replicas, 3);
        assert_eq!(api.variables[0].value, "5");
        assert!(api.findings.contains(&Finding::Privileged));
        assert!(api.findings.contains(&Finding::Unreadable {
            field: "devices".to_owned()
        }));
        assert!(api.findings.contains(&Finding::HostPath {
            source: "/srv".to_owned(),
            target: "/data".to_owned()
        }));
    }

    #[test]
    fn shell_words() {
        assert_eq!(
            split_words(r#"sh -c "echo 'a b'" c\ d '' e"#),
            ["sh", "-c", "echo 'a b'", "c d", "", "e"]
        );
    }
}
