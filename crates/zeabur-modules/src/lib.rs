#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

use kube::core::dynamic::ParseDynamicObjectError;
use serde::Deserialize;
use zeabur_kube::{DynamicObject, ResourceRef};
use zeabur_model::readiness::{Condition, GenericStatus};

#[macro_use]
mod plain_resource;

pub mod alertmanager;
pub mod backups;
pub mod blackbox_exporter;
pub mod cert_manager;
pub mod changes;
pub mod cloudnative_pg;
pub mod database_backups;
pub mod database_restore;
pub mod database_standing;
pub mod databases;
pub mod dragonfly;
pub mod falco;
pub mod k8up;
pub mod keda;
pub mod longhorn;
pub mod mariadb_operator;
pub mod merge_patch;
pub mod metrics_server;
pub mod moco;
pub mod mongodb_kubernetes;
pub mod network_policy;
pub mod percona_mongodb;
pub mod prometheus_api;
pub mod reloader;
pub mod seaweedfs;
pub mod system_upgrade_controller;
pub mod trivy_operator;
pub mod velero;
pub mod vertical_pod_autoscaler;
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
    pub fn object(&self, namespace: &str, name: &str) -> zeabur_model::ObjectReference {
        zeabur_model::ObjectReference::complete(
            &self.resource().api_version(),
            self.kind,
            Some(namespace),
            name,
        )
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
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path; each object is read as its kind"
)]
pub enum Reading<R> {
    /// The objects read.
    ///
    /// Edge: a module reads any kind through the generic list path; each object is read as its kind
    /// alone, so one that does not read is named.
    Objects(Vec<DynamicObject>),
    /// The component's API is not served; `R` is the caller's record of it.
    NotInstalled(R),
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
        &vertical_pod_autoscaler::MODULE,
        &keda::MODULE,
        &blackbox_exporter::MODULE,
        &longhorn::MODULE,
        &trivy_operator::MODULE,
    ]
}

/// An object that does not read as the kind its module expects, and why.
///
/// A reading that would change what a plan, a preview or a status says must fail with this, not
/// fall back to a default object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotReadable {
    /// The object's `apiVersion`.
    pub api_version: String,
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

impl NotReadable {
    /// The answer Kubernetes gives for an object that does not match its definition: `422
    /// Invalid`, with a cause that names the whole object.
    #[must_use]
    pub fn status(&self) -> zeabur_model::Status {
        zeabur_model::Status::invalid_field(
            &self.api_version,
            &self.kind,
            &self.name,
            "",
            &self.error,
        )
    }
}

/// `object` as the typed kind `K`, or why it is not one.
///
/// Edge: the one step from an object of any kind to its typed kind.
///
/// # Errors
///
/// When `object` does not match the definition of `K`, such as a missing required field.
#[expect(
    clippy::disallowed_types,
    reason = "the one step from an object of any kind to its typed kind"
)]
pub fn try_parsed<K>(object: &DynamicObject) -> Result<K, NotReadable>
where
    K: kube::Resource + serde::de::DeserializeOwned,
{
    let types = object.types.clone().unwrap_or_default();
    // `DynamicObject::try_parse` takes the object, so it would need a copy.
    serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .map_err(|e| NotReadable {
            api_version: types.api_version,
            kind: types.kind,
            name: object.metadata.name.clone().unwrap_or_default(),
            error: ParseDynamicObjectError::from(e).to_string(),
        })
}

impl From<NotReadable> for zeabur_kube::ClusterError {
    fn from(error: NotReadable) -> Self {
        Self::Decode(error.to_string())
    }
}

/// Each of `objects` as the typed kind `K`.
///
/// Edge: the one step from objects of any kind to their typed kind.
///
/// # Errors
///
/// The first of `objects` that does not read as a `K`, as [`try_parsed`] says, named by
/// [`NotReadable`].
#[expect(
    clippy::disallowed_types,
    reason = "the one step from objects of any kind to their typed kind"
)]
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
pub(crate) fn wire_name(value: &impl serde::Serialize) -> Option<String> {
    serde_json::to_value(value)
        .ok()?
        .as_str()
        .map(str::to_owned)
}

/// `value` unless it is empty.
pub(crate) fn filled(value: Option<&String>) -> Option<String> {
    value.filter(|s| !s.is_empty()).cloned()
}

/// The `status.conditions` of a custom resource, as its controller writes them.
///
/// # Errors
///
/// When its `status` does not read as conditions ([`generic_status`]).
#[expect(
    clippy::disallowed_types,
    reason = "the kstatus generic rule reads the `status.conditions` of any custom resource"
)]
pub fn conditions(object: &DynamicObject) -> Result<Vec<Condition>, NotReadable> {
    Ok(generic_status(object)?.conditions)
}

/// The `status` of any object, as the kstatus generic rule reads it; empty when it has none or
/// it is `null`.
///
/// Edge: the kstatus generic rule reads the `status` of any custom resource.
///
/// # Errors
///
/// When `status` is there and does not read as conditions, named by [`NotReadable`].
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the kstatus generic rule reads the `status` of any custom resource"
)]
pub fn generic_status(object: &DynamicObject) -> Result<GenericStatus, NotReadable> {
    let Some(status) = object.data.get("status").filter(|s| !s.is_null()) else {
        return Ok(GenericStatus::default());
    };
    GenericStatus::deserialize(status).map_err(|e| {
        let types = object.types.clone().unwrap_or_default();
        NotReadable {
            api_version: types.api_version,
            kind: types.kind,
            name: object.metadata.name.clone().unwrap_or_default(),
            error: format!("status: {e}"),
        }
    })
}

/// A known reason, an unknown reason and no conditions, for each operator's tests.
#[cfg(test)]
pub(crate) mod cases {
    use serde_json::{Value, json};
    use zeabur_model::readiness::{Condition, Reason, Status};

    use super::{DynamicObject, Read};
    use crate::databases::{Database, DatabaseProvider, Objects};

    /// The database `object` is, read `with` the objects of each kind. It must read.
    pub(crate) fn database(
        clusters: &Read,
        namespace: &str,
        object: &DynamicObject,
        with: &[(Read, &[DynamicObject])],
    ) -> Database {
        let provider = DatabaseProvider::of_resource(clusters.group, clusters.resource).unwrap();
        let mut objects = Objects::default();
        for (read, found) in with {
            objects.insert(*read, found.to_vec());
        }
        let database = provider.database(namespace, object, &objects);
        assert_eq!(database.id.errors, []);
        database
    }

    /// `status.conditions` to write, none in the last case, and the readiness the kstatus
    /// generic rule gives each.
    pub(crate) fn conditions() -> [(Option<Value>, (Status, Reason)); 3] {
        let ready = |status: &str, reason: &str| {
            json!([{"type": "Ready", "status": status, "reason": reason, "message": "m",
                "lastTransitionTime": "2026-10-22T16:02:02Z"}])
        };
        [
            (
                Some(ready("True", "Available")),
                (Status::Current, Reason::Ready),
            ),
            (
                Some(ready("False", "SomethingNew")),
                (Status::InProgress, Reason::NotReady),
            ),
            (None, (Status::Current, Reason::NoReadyCondition)),
        ]
    }

    /// `status` with the case's conditions.
    pub(crate) fn with(mut status: Value, conditions: Option<&Value>) -> Value {
        if let Some(conditions) = conditions {
            status["conditions"] = conditions.clone();
        }
        status
    }

    /// The conditions the API sends: as written, or none.
    pub(crate) fn sent(conditions: Option<&Value>) -> Vec<Condition> {
        conditions.map_or_else(Vec::new, |c| serde_json::from_value(c.clone()).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use zeabur_test_support::names::assert_serde_names;

    use super::*;

    #[test]
    fn derived_names_are_the_ones_serde_writes() {
        assert_serde_names(|value: alertmanager::AlertmanagerChannelKind| value.to_string());
        assert_serde_names(alertmanager::AlertmanagerEvent::label);
        assert_serde_names(|value: cloudnative_pg::crd::ConditionStatus| value.to_string());
        assert_serde_names(|value: mariadb_operator::crd::ConditionStatus| value.to_string());
        assert_serde_names(|value: moco::crd::ConditionStatus| value.to_string());
        assert_serde_names(|value: seaweedfs::crd::ConditionStatus| value.to_string());
        assert_serde_names(|name: zeabur_builder::phases::PhaseName| <&str>::from(name));
    }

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
