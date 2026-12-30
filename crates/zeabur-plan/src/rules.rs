//! The small rules a plan is made of.
//!
//! Each is one fixture operation (`fixtures/mutation`): input checks, route names, the
//! managed-object refusal codes, the diff a person confirms, and where a workload keeps its pod
//! template.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{
    ConfigMapKeySelector, EnvVar, EnvVarSource, ObjectFieldSelector, SecretKeySelector,
};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use zeabur_model::adapters::provenance::Tool;
use zeabur_model::kernel::dns::is_hostname;

/// A refusal, as a stable `snake_case` code (the fixtures' `error`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refusal(pub String);

impl Refusal {
    fn of(code: &str) -> Self {
        Self(code.to_owned())
    }
}

/// The label "Deploy an image" and "Deploy from Git" put on every object they create, and select
/// the service's pods by.
pub const SERVICE_LABEL: &str = "app.kubernetes.io/name";

pub use zeabur_model::kernel::names::LABEL_SERVICE;

/// The labels of an object Zeabur makes for service `name`: [`SERVICE_LABEL`] and
/// [`LABEL_SERVICE`]. A selector keeps to [`SERVICE_LABEL`], so the pods of an older service
/// still match.
#[must_use]
pub fn service_labels(name: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        (SERVICE_LABEL.to_owned(), name.to_owned()),
        (LABEL_SERVICE.to_owned(), name.to_owned()),
    ])
}

/// The label of a route "Add domain" makes for workload `name`: [`LABEL_SERVICE`], or none when
/// `name` is longer than a label value can be (63 characters).
#[must_use]
pub fn route_labels(name: &str) -> Option<BTreeMap<String, String>> {
    (name.len() <= 63).then(|| BTreeMap::from([(LABEL_SERVICE.to_owned(), name.to_owned())]))
}

// ── Environment variables ────────────────────────────────────────────────────────────────────

/// One requested change to a container's environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum EnvEdit<F = EnvValueFrom> {
    /// Set a variable.
    Set(EnvSet<F>),
    /// Remove a variable.
    Remove {
        /// The variable.
        name: String,
    },
}

impl<F> EnvEdit<F> {
    /// Sets `name` to what `source` gives.
    pub fn set(name: impl Into<String>, source: EnvSource<F>) -> Self {
        Self::Set(EnvSet {
            name: name.into(),
            source,
        })
    }

    /// The variable.
    #[must_use]
    pub const fn name(&self) -> &String {
        match self {
            Self::Set(EnvSet { name, .. }) | Self::Remove { name } => name,
        }
    }
}

/// A variable as the `env` of a container has it, with a value or a `valueFrom`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(try_from = "EnvFields<F>")]
pub struct EnvSet<F = EnvValueFrom> {
    /// The variable.
    pub name: String,
    /// Its value.
    #[serde(flatten)]
    pub source: EnvSource<F>,
}

/// Where the value of a variable comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum EnvSource<F = EnvValueFrom> {
    /// The value itself.
    Value(String),
    /// Read from an object when the container starts.
    ValueFrom(F),
}

impl<F> EnvSource<F> {
    pub(crate) fn one_of(
        name: &str,
        value: Option<String>,
        from: Option<F>,
    ) -> Result<Self, String> {
        match (value, from) {
            (Some(value), None) => Ok(Self::Value(value)),
            (None, Some(from)) => Ok(Self::ValueFrom(from)),
            (None, None) | (Some(_), Some(_)) => {
                Err(format!("set either `value` or `valueFrom` of {name}"))
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EnvFields<F> {
    name: String,
    value: Option<String>,
    #[serde(
        default = "Option::default",
        deserialize_with = "value_from",
        bound(deserialize = "F: Deserialize<'de>")
    )]
    value_from: Option<F>,
}

/// Names the field in the error: an error inside an internally tagged enum has no path.
pub(crate) fn value_from<'de, D: Deserializer<'de>, F: Deserialize<'de>>(
    fields: D,
) -> Result<Option<F>, D::Error> {
    Option::deserialize(fields).map_err(|e| D::Error::custom(format!("`valueFrom`: {e}")))
}

impl<F> TryFrom<EnvFields<F>> for EnvSet<F> {
    type Error = String;

    fn try_from(fields: EnvFields<F>) -> Result<Self, String> {
        let source = EnvSource::one_of(&fields.name, fields.value, fields.value_from)?;
        Ok(Self {
            name: fields.name,
            source,
        })
    }
}

/// What a variable reads, as Kubernetes' `EnvVarSource` names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", try_from = "ValueFromFields")]
pub enum EnvValueFrom {
    /// A key of a Secret.
    SecretKeyRef(KeyRef),
    /// A key of a ConfigMap.
    ConfigMapKeyRef(KeyRef),
    /// A field of the pod (the downward API).
    FieldRef(FieldRef),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ValueFromFields {
    secret_key_ref: Option<KeyRef>,
    config_map_key_ref: Option<KeyRef>,
    field_ref: Option<FieldRef>,
}

impl TryFrom<ValueFromFields> for EnvValueFrom {
    type Error = &'static str;

    fn try_from(fields: ValueFromFields) -> Result<Self, Self::Error> {
        let sources = [
            fields.secret_key_ref.map(Self::SecretKeyRef),
            fields.config_map_key_ref.map(Self::ConfigMapKeyRef),
            fields.field_ref.map(Self::FieldRef),
        ];
        at_most_one(sources)
            .flatten()
            .ok_or("set one of `secretKeyRef`, `configMapKeyRef` and `fieldRef`")
    }
}

/// The one that is given, if any; `None` for more than one.
pub(crate) fn at_most_one<T, const N: usize>(given: [Option<T>; N]) -> Option<Option<T>> {
    let mut given = given.into_iter().flatten();
    let first = given.next();
    given.next().is_none().then_some(first)
}

/// A key of a Secret, where nothing else can hold the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SecretValueFrom {
    /// The key.
    pub secret_key_ref: KeyRef,
}

impl SecretValueFrom {
    /// Key `key` of Secret `name`.
    pub fn new(name: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            secret_key_ref: KeyRef {
                name: name.into(),
                key: key.into(),
            },
        }
    }
}

/// A key of a Secret or ConfigMap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct KeyRef {
    /// The object.
    pub name: String,
    /// The key in it.
    pub key: String,
}

/// A field of a pod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldRef {
    /// Its path, such as `metadata.name`.
    pub field_path: String,
}

impl From<SecretValueFrom> for EnvVarSource {
    fn from(from: SecretValueFrom) -> Self {
        EnvValueFrom::SecretKeyRef(from.secret_key_ref).into()
    }
}

impl From<EnvValueFrom> for EnvVarSource {
    fn from(from: EnvValueFrom) -> Self {
        match from {
            EnvValueFrom::SecretKeyRef(KeyRef { name, key }) => Self {
                secret_key_ref: Some(SecretKeySelector {
                    name,
                    key,
                    optional: None,
                }),
                ..Self::default()
            },
            EnvValueFrom::ConfigMapKeyRef(KeyRef { name, key }) => Self {
                config_map_key_ref: Some(ConfigMapKeySelector {
                    name,
                    key,
                    optional: None,
                }),
                ..Self::default()
            },
            EnvValueFrom::FieldRef(FieldRef { field_path }) => Self {
                field_ref: Some(ObjectFieldSelector {
                    api_version: None,
                    field_path,
                }),
                ..Self::default()
            },
        }
    }
}

impl From<EnvSet> for EnvVar {
    fn from(set: EnvSet) -> Self {
        let (value, value_from) = match set.source {
            EnvSource::Value(value) => (Some(value), None),
            EnvSource::ValueFrom(from) => (None, Some(from.into())),
        };
        Self {
            name: set.name,
            value,
            value_from,
        }
    }
}

/// Checks a list of environment changes (`mutation.validateEnv`).
///
/// Names must be C identifiers, the portable form POSIX defines for environment variable names
/// [posix-env]; Kubernetes accepts more since 1.34, but a shell or a `.env` loader may not.
///
/// [posix-env]: https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap08.html
///
/// # Errors
///
/// `no_changes`, `invalid_env_name`, `duplicate_env_name`.
pub fn validate_env<F>(changes: &[EnvEdit<F>]) -> Result<(), Refusal> {
    if changes.is_empty() {
        return Err(Refusal::of("no_changes"));
    }
    let mut seen = BTreeSet::new();
    for name in changes.iter().map(EnvEdit::name) {
        if !is_c_identifier(name) {
            return Err(Refusal::of("invalid_env_name"));
        }
        if !seen.insert(name) {
            return Err(Refusal::of("duplicate_env_name"));
        }
    }
    Ok(())
}

pub(crate) fn is_c_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

// ── Hostnames and routes ─────────────────────────────────────────────────────────────────────

/// Checks a hostname (`mutation.validateHostname`).
///
/// A lower-case hostname ([`is_hostname`]), optionally behind one `*.` wildcard: the form Ingress
/// and Gateway API hostnames take [gateway-hostname].
///
/// [gateway-hostname]: https://gateway-api.sigs.k8s.io/reference/spec/#hostname
///
/// # Errors
///
/// `hostname_required`, `invalid_hostname`.
pub fn validate_hostname(hostname: &str) -> Result<(), Refusal> {
    if hostname.is_empty() {
        return Err(Refusal::of("hostname_required"));
    }
    let name = hostname.strip_prefix("*.").unwrap_or(hostname);
    if is_hostname(name) {
        Ok(())
    } else {
        Err(Refusal::of("invalid_hostname"))
    }
}

/// The name of the route Zeabur creates for `hostname` on `workload` (`mutation.routeName`).
///
/// The workload, then the hostname in lower case with dots as hyphens, so asking again for the
/// same hostname finds the same route.
#[must_use]
pub fn route_name(workload: &str, hostname: &str) -> String {
    let host = hostname
        .to_ascii_lowercase()
        .replace("*.", "wildcard.")
        .replace('.', "-");
    let mut name = format!("{workload}-{host}");
    name.truncate(253);
    name
}

// ── Managed objects ──────────────────────────────────────────────────────────────────────────

/// The refusal code of an edit to an object `tool` manages.
#[must_use]
pub const fn managed_code(tool: Tool) -> &'static str {
    match tool {
        Tool::Helm => "managed_by_helm",
        Tool::ArgoCd => "managed_by_argo_cd",
        Tool::Flux => "managed_by_flux",
    }
}

// ── Diff ─────────────────────────────────────────────────────────────────────────────────────

/// What a person sees instead of a Secret's value: the same marker as the YAML view.
pub const REDACTED: &str = zeabur_graph::manifest::HIDDEN;

/// One changed field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FieldChange {
    /// The field, dotted; keyed list entries as `[name=app]` or `[containerPort=53,protocol=UDP]`,
    /// others by position.
    pub path: String,
    /// The value before, absent when the field is new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The value after, absent when the field is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// The fields that differ between `before` and `after` (`mutation.diff`), sorted by path.
///
/// Fields the server rewrites on every write and `status` are left out; a Secret's `data` and
/// `stringData` values are compared as they are but shown as [`REDACTED`].
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn diff(before: Option<&Value>, after: &Value) -> Vec<FieldChange> {
    let secret = after.get("kind").and_then(Value::as_str) == Some("Secret");
    let mut old = Vec::new();
    if let Some(before) = before {
        flatten("", before, &mut old);
    }
    let mut new = Vec::new();
    flatten("", after, &mut new);
    let (old, new) = (without_filled(&old, &new), without_filled(&new, &old));
    let paths: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    let shown = |path: &str, value: Option<String>| {
        if secret && is_secret_value(path) {
            value.map(|_| REDACTED.to_owned())
        } else {
            value
        }
    };
    paths
        .into_iter()
        .filter_map(|path| {
            let (before, after) = (old.get(path).cloned(), new.get(path).cloned());
            (before != after).then(|| FieldChange {
                path: path.clone(),
                before: shown(path, before),
                after: shown(path, after),
            })
        })
        .collect()
}

/// `list` without its empty maps, empty lists and nulls that `other` has fields under: filling
/// `labels: {}` adds the labels, it does not remove `labels`. Of several values at one path, such
/// as those of two entries with the same key, the first stays.
fn without_filled(
    list: &[(String, String)],
    other: &[(String, String)],
) -> BTreeMap<String, String> {
    let filled = |path: &str| {
        other.iter().any(|(child, _)| {
            child.strip_prefix(path).is_some_and(|rest| {
                rest.starts_with('[')
                    || rest.starts_with('.')
                    || (path.is_empty() && !rest.is_empty())
            })
        })
    };
    list.iter()
        .rev()
        .filter(|(path, value)| !(matches!(value.as_str(), "{}" | "[]" | "null") && filled(path)))
        .cloned()
        .collect()
}

fn is_secret_value(path: &str) -> bool {
    path.starts_with("data.") || path.starts_with("stringData.")
}

/// Server-maintained fields that change on every write.
fn is_noise(path: &str) -> bool {
    path == "status"
        || path.starts_with("status.")
        || [
            "metadata.resourceVersion",
            "metadata.generation",
            "metadata.managedFields",
            "metadata.uid",
            "metadata.creationTimestamp",
            "metadata.selfLink",
        ]
        .iter()
        .any(|noise| {
            path == *noise
                || path.starts_with(&format!("{noise}."))
                || path.starts_with(&format!("{noise}["))
        })
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn flatten(path: &str, value: &Value, out: &mut Vec<(String, String)>) {
    if is_noise(path) {
        return;
    }
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (name, child) in map {
                let child_path = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}.{name}")
                };
                flatten(&child_path, child, out);
            }
        }
        Value::Array(items) if !items.is_empty() => {
            let fields: &[&str] = if path.rsplit('.').next() == Some("volumeMounts") {
                &["mountPath"]
            } else {
                &["name", "mountPath", "containerPort", "devicePath"]
            };
            for (index, item) in items.iter().enumerate() {
                let key = fields
                    .iter()
                    .find_map(|field| Some((*field, scalar(item.get(*field)?))))
                    .map_or_else(
                        || format!("[{index}]"),
                        |(field, value)| match item.get("protocol").and_then(Value::as_str) {
                            // Kubernetes tells the ports of a container apart by number and
                            // protocol; without one it is TCP.
                            Some(protocol) if field == "containerPort" && protocol != "TCP" => {
                                format!("[{field}={value},protocol={protocol}]")
                            }
                            _ => format!("[{field}={value}]"),
                        },
                    );
                flatten(&format!("{path}{key}"), item, out);
            }
        }
        leaf @ (Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::String(_)
        | Value::Object(_)
        | Value::Array(_)) => out.push((path.to_owned(), scalar(leaf))),
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other @ (Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::Object(_)
        | Value::Array(_)) => other.to_string(),
    }
}
