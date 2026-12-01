#![doc = include_str!("../README.md")]

use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
use zeabur_kube::{DynamicObject, ResourceRef};

#[macro_use]
mod plain_resource;

pub mod alertmanager;
pub mod backups;
pub mod cert_manager;
pub mod cloudnative_pg;
pub mod databases;
pub mod dragonfly;
pub mod falco;
pub mod k8up;
pub mod mariadb_operator;
pub mod metrics_server;
pub mod moco;
pub mod mongodb_kubernetes;
pub mod network_policy;
pub mod percona_mongodb;
pub mod prometheus_api;
pub mod reloader;
pub mod seaweedfs;
pub mod system_upgrade_controller;
pub mod velero;
pub mod zeabur_builder;

/// One integration: a provider of a capability, and what it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Module {
    /// Its id (`metrics-server`), the provider's own name.
    pub id: &'static str,
    /// The capability it provides, as Zeabur Catalog names it (`metrics`).
    pub capability: &'static str,
    /// The Zeabur Catalog component that installs it (`victoria-metrics`); `None` when the
    /// catalogue has none.
    pub component: Option<&'static str>,
    /// The Kubernetes resources it reads.
    pub reads: &'static [Read],
    /// The HTTP APIs it reads from a Service, through kube-apiserver's service proxy. Which
    /// Service is a setting, not the module's.
    pub http: &'static [HttpApi],
}

impl Module {
    /// The group versions whose presence in discovery means the component is installed: those
    /// of the resources it reads.
    #[must_use]
    pub fn group_versions(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .reads
            .iter()
            .map(|r| r.resource().api_version())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

/// A resource a module reads, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read {
    /// The API group.
    pub group: &'static str,
    /// The version.
    pub version: &'static str,
    /// The plural resource name.
    pub resource: &'static str,
    /// The kind.
    pub kind: &'static str,
}

impl Read {
    /// The address of the object `name` of this resource in `namespace`, where the Objects page
    /// opens it.
    #[must_use]
    pub fn object(&self, namespace: &str, name: &str) -> backups::ObjectLink {
        backups::ObjectLink {
            namespace: namespace.to_owned(),
            group: self.group.to_owned(),
            version: self.version.to_owned(),
            resource: self.resource.to_owned(),
            name: name.to_owned(),
        }
    }

    /// The resource to read.
    #[must_use]
    pub fn resource(&self) -> ResourceRef {
        ResourceRef::new(self.group, self.version, self.resource, self.kind)
    }
}

/// An HTTP API a module reads from a Service (see [`Module::http`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpApi {
    /// The API and its version (`prometheus-http/v1`).
    pub name: &'static str,
    /// A path that answers `200` when the API is there, and asks nothing of it.
    pub probe: &'static str,
}

/// What reading a module's resources gave: the objects, nothing because the component is not
/// installed (discovery does not serve its API), or a refusal (the person may not read them).
#[derive(Debug, Clone, PartialEq)]
pub enum Reading<R> {
    /// The objects read.
    Objects(Vec<DynamicObject>),
    /// The component's API is not served.
    NotInstalled,
    /// The read was refused; `R` is the caller's record of the refusal.
    Refused(R),
}

/// Every module, in a fixed order; nothing registers itself (see the crate documentation).
#[must_use]
pub fn modules() -> Vec<&'static Module> {
    vec![
        &metrics_server::MODULE,
        &prometheus_api::MODULE,
        &system_upgrade_controller::MODULE,
        &network_policy::MODULE,
        &k8up::MODULE,
        &velero::MODULE,
        &cloudnative_pg::MODULE,
        &falco::MODULE,
        &reloader::MODULE,
        &cloudnative_pg::BARMAN_CLOUD,
        &percona_mongodb::MODULE,
        &mongodb_kubernetes::MODULE,
        &moco::MODULE,
        &mariadb_operator::MODULE,
        &dragonfly::MODULE,
        &seaweedfs::MODULE,
        &zeabur_builder::MODULE,
        &alertmanager::MODULE,
    ]
}

/// `object` read as the view `T` of the fields a module reads; an object of another shape reads
/// as the default.
pub(crate) fn read_as<T: Default + serde::de::DeserializeOwned>(object: &DynamicObject) -> T {
    T::deserialize(&object.data).unwrap_or_default()
}

/// `object` as the typed kind `K`; an object that does not parse keeps only its metadata. This is
/// where a `DynamicObject`, as the cluster port answers a custom resource, becomes typed.
#[must_use]
pub fn parsed<K>(object: &DynamicObject) -> K
where
    K: kube::Resource + Default + serde::de::DeserializeOwned,
{
    object.clone().try_parse().unwrap_or_else(|_| {
        let mut empty = K::default();
        object.metadata.clone_into(empty.meta_mut());
        empty
    })
}

/// An object that does not read as the kind its module expects, and why.
///
/// A reading that would change what a plan, a preview or a status says must fail with this, not
/// fall back to a default object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotReadable {
    /// The object's kind.
    pub kind: String,
    /// The object's name.
    pub name: String,
    /// Why it does not parse.
    pub error: String,
}

impl std::fmt::Display for NotReadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {} does not read as its definition: {}",
            self.kind, self.name, self.error
        )
    }
}

impl std::error::Error for NotReadable {}

/// `object` as the typed kind `K`, or why it is not one.
///
/// # Errors
///
/// When `object` does not match the definition of `K`, such as a missing required field.
pub fn try_parsed<K>(object: &DynamicObject) -> Result<K, NotReadable>
where
    K: kube::Resource + serde::de::DeserializeOwned,
{
    object.clone().try_parse().map_err(|e| NotReadable {
        kind: object
            .types
            .as_ref()
            .map_or_else(String::new, |t| t.kind.clone()),
        name: object.metadata.name.clone().unwrap_or_default(),
        error: e.to_string(),
    })
}

impl From<NotReadable> for zeabur_kube::ClusterError {
    fn from(error: NotReadable) -> Self {
        Self::Decode(error.to_string())
    }
}

/// Each of `objects` as the typed kind `K`.
///
/// # Errors
///
/// The first of `objects` that does not read as a `K`, as [`try_parsed`] says, named by
/// [`NotReadable`].
pub fn try_parsed_all<K>(objects: &[DynamicObject]) -> Result<Vec<K>, zeabur_kube::ClusterError>
where
    K: kube::Resource + serde::de::DeserializeOwned,
{
    objects
        .iter()
        .map(|object| try_parsed(object).map_err(zeabur_kube::ClusterError::from))
        .collect()
}

/// The name Velero or another controller writes for `value`, a variant of a generated enum.
pub(crate) fn wire_name(value: &impl Serialize) -> Option<String> {
    serde_json::to_value(value)
        .ok()?
        .as_str()
        .map(str::to_owned)
}

/// `value` unless it is empty, as [`text`] reads a string.
pub(crate) fn filled(value: Option<&String>) -> Option<String> {
    value.filter(|s| !s.is_empty()).cloned()
}

/// A string field of an object, by JSON pointer; `None` when missing or empty.
pub(crate) fn text(object: &DynamicObject, pointer: &str) -> Option<String> {
    object
        .data
        .pointer(pointer)
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// `value` read as an RFC 3339 time; `None` when missing or not a time.
pub(crate) fn filled_time(value: Option<&String>) -> Option<Timestamp> {
    value.and_then(|s| s.parse().ok())
}

/// A resource quantity as a manifest writes it: a string such as `4Gi`, or a bare number.
///
/// Generated types use it for the quantity maps (`resources.limits`, storage requests) in place
/// of `IntOrString`, whose integer is 32 bits: a quantity such as `4294967296` is valid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Quantity {
    /// An integer.
    Int(i64),
    /// A number with a fraction.
    Float(f64),
    /// A string.
    String(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_are_listed_once_each_and_read_something() {
        let list = modules();
        let mut ids: Vec<&str> = list.iter().map(|m| m.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), list.len());
        for module in list {
            assert!(
                !module.reads.is_empty() || !module.http.is_empty(),
                "{} reads nothing",
                module.id
            );
        }
    }
}
