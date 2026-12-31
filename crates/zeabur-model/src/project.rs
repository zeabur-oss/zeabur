//! A project: one namespace, seen as services.

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};

use crate::attribution::{Attribution, LocalObjectRef, WorkloadRef};
use crate::container::Container;
use crate::health::Health;
pub use crate::kernel::data_store::DataStore;
use crate::network::{Endpoint, Route};
use crate::provenance::Provenance;
use crate::source::{ObjectRef, ObjectReference};
use crate::workload::WorkloadSummary;

/// One namespace projected into services, the resources around them and how they relate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// The namespace.
    pub namespace: String,
    /// One service per workload, sorted by kind then name.
    pub services: Vec<Service>,
    /// Every Kubernetes Service that selects a service's pods, once, sorted by name; a service
    /// names its own in `endpointNames`.
    pub endpoints: Vec<Endpoint>,
    /// Every Ingress that routes to one of those Services, once, sorted by name; a service names
    /// its own in `routeNames`.
    pub routes: Vec<Route>,
    /// The ConfigMaps, Secrets, PVCs, Services and Ingresses, sorted by kind then name.
    pub resources: Vec<Resource>,
    /// Which services appear to call which, sorted by source then target.
    pub connections: Vec<Connection>,
    /// The server of the error pages and the maintenance page. Absent when the project has none,
    /// or has more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_server: Option<PageServer>,
    /// The objects that the project's objects name as their controller, up to the roots, sorted by
    /// API group, kind and name. `ReplicaSet`, `Pod`, `ControllerRevision` and `EndpointSlice`
    /// objects are left out.
    #[serde(default)]
    pub owners: Vec<Owner>,
}

/// An object that controls other objects of the project, of any kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    /// `projects/<p>/objects/<group>/<version>/<resource>/<name>`; see [`crate::id::object`].
    pub id: String,
    /// Its `apiVersion` (`k8up.io/v1`).
    pub api_version: String,
    /// Its kind (`Prune`).
    pub kind: String,
    /// Its metadata as kube-apiserver returns it, without `managedFields`. For an owner the person
    /// cannot read, only what its dependents' owner reference says: name and UID.
    #[cfg_attr(feature = "openapi", schema(value_type = crate::object_schema::ObjectMeta))]
    pub metadata: ObjectMeta,
    /// Its kstatus readiness ([`crate::readiness::generic`]); absent when it was not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness: Option<crate::readiness::Readiness>,
    /// The worst health of the owner and the objects below it. Of the children that run to
    /// completion (Jobs, and owners with only such children), only the newest of each kind counts.
    pub rollup: Health,
    /// Its database engine (`PostgreSQL`), when its kind is a database's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// The tab of the object it serves that it belongs on, when that is not a root of its own:
    /// `backups` for a backup tool's schedule or run, such as a K8up `Schedule` and the `Backup`
    /// and `Prune` it makes. Absent for a root such as a database or a workload's owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<crate::placement::Capability>,
}

/// The page server Zeabur Catalog's `error-pages` template deploys: the Service and the ConfigMap
/// with the label `zeabur.com/page-server: "true"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PageServer {
    /// The Service's name.
    pub service: String,
    /// The ConfigMap of the pages, by file name such as `503.html`. Absent when no ConfigMap, or
    /// more than one, has the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<String>,
}

/// One service appearing to call another.
///
/// Kubernetes has no field for "this workload talks to that one", so every connection is read
/// from evidence and says which. It describes configuration, never observed traffic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    /// The caller.
    pub from: WorkloadRef,
    /// The service called.
    pub to: WorkloadRef,
    /// True when the only evidence is text inside a variable's value, false when a reference
    /// field of a Kubernetes object supports it.
    pub inferred: bool,
    /// Why the connection is drawn, sorted.
    pub evidence: Vec<ConnectionEvidence>,
}

/// A service that uses a database or an object store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Reader {
    /// The service.
    pub workload: WorkloadRef,
    /// The variables it uses it with, by container. Empty when it loads a whole Secret, through
    /// `envFrom` or a volume, and no variable of its own names the store.
    pub parts: Vec<ReaderPart>,
}

/// The variables of a container that belong to its connection to a database or an object store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReaderPart {
    /// The container.
    pub container: String,
    /// The variables, in the order of the container.
    pub variables: Vec<String>,
}

/// Why a [`Connection`] is drawn.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ConnectionEvidence {
    /// The caller and a data store read the same Secret or ConfigMap, which usually holds the
    /// store's address or credentials.
    #[serde(rename_all = "camelCase")]
    SharedObject {
        /// The Secret or ConfigMap.
        object: ObjectRef,
    },
    /// A literal variable's value names a Kubernetes Service that selects the target's pods,
    /// such as `redis://redis:6379` or `http://api.shop.svc.cluster.local`.
    #[serde(rename_all = "camelCase")]
    EnvValue {
        /// The caller's container.
        container: String,
        /// The variable.
        variable: String,
        /// The Kubernetes Service named.
        service: String,
    },
}

/// A service's endpoints and routes, looked up by name.
///
/// A project lists each Kubernetes Service and Ingress once, and a service names its own
/// ([`Service::endpoint_names`], [`Service::route_names`]), so they do not grow with the square of
/// the workloads.
impl Project {
    /// The endpoint named `name`.
    #[must_use]
    pub fn endpoint(&self, name: &str) -> Option<&Endpoint> {
        by_name(&self.endpoints, name, |e| &e.name)
    }

    /// The route named `name`.
    #[must_use]
    pub fn route(&self, name: &str) -> Option<&Route> {
        by_name(&self.routes, name, |r| &r.name)
    }

    /// The endpoints `service` names, in its order.
    pub fn endpoints_of<'a>(&'a self, service: &'a Service) -> impl Iterator<Item = &'a Endpoint> {
        service
            .endpoint_names
            .iter()
            .filter_map(|name| self.endpoint(name))
    }

    /// The routes `service` names, in its order.
    pub fn routes_of<'a>(&'a self, service: &'a Service) -> impl Iterator<Item = &'a Route> {
        service
            .route_names
            .iter()
            .filter_map(|name| self.route(name))
    }
}

/// The entry of `list`, sorted by `key`, whose key is `name`.
fn by_name<'a, T>(list: &'a [T], name: &str, key: impl Fn(&T) -> &String) -> Option<&'a T> {
    list.binary_search_by(|entry| key(entry).as_str().cmp(name))
        .ok()
        .and_then(|index| list.get(index))
}

/// Builds that push to one container's repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct BuildSourceMatch {
    /// All the candidates by name, including the selected one.
    pub candidates: Vec<String>,
    /// Absent when the person still needs to choose.
    pub build: Option<String>,
    /// Why this Build was selected.
    pub reason: Option<BuildMatchReason>,
}

/// What identifies a container's Build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum BuildMatchReason {
    /// The person chose it.
    Choice,
    /// Only this Build made the image.
    Digest,
    /// Only this Build pushes to the repository.
    Repository,
}

/// A workload and what it uses: what people think of as "a service".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Service {
    /// Its resource name, `projects/<project>/services/<kind>/<name>`; see [`crate::id`].
    pub id: String,
    /// The service's explicit display name, from the workload's display-name annotation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// The workload's `app.kubernetes.io/name` label, the default title before its resource name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    /// The workload.
    #[serde(flatten)]
    pub workload: WorkloadSummary,
    /// Its health and the word for it, from the workload and its pods.
    pub status: crate::ServiceStatus,
    /// Its pods, sorted by name.
    pub pods: Vec<crate::PodSummary>,
    /// Its regular containers, then its init containers.
    pub containers: Vec<Container>,
    /// The names of the Secrets its pods pull images with (`imagePullSecrets`), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image_pull_secrets: Vec<String>,
    /// Builds by container name. A container without a match is absent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub build_sources: BTreeMap<String, BuildSourceMatch>,
    /// The names of the Kubernetes Services selecting its pods, sorted by name; each is in
    /// the document's `endpoints`.
    pub endpoint_names: Vec<String>,
    /// The names of the Ingresses and `HTTPRoute`s routing to those Services, sorted by name;
    /// each is in the document's `routes`.
    pub route_names: Vec<String>,
    /// What kind of data store it is, when it is one: named like a well-known data store
    /// image, in the `databases` group, or a StatefulSet with persistent storage. Image names
    /// are a convention, so this is a hint for how to show the service, not a fact about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_store: Option<DataStore>,
    /// Which of its ConfigMaps and Secrets Stakater Reloader restarts it for, from its
    /// annotations; absent when they ask for none. Whether Reloader runs is the cluster's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_reload: Option<crate::ConfigReload>,
    /// Whether Keel moves it to new images, and which policies its images allow; absent for a
    /// Job or CronJob. Whether Keel runs is the cluster's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_updates: Option<crate::ImageUpdates>,
    /// The user and groups its pods run as; absent when its template sets none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_as: Option<crate::RunAs>,
    /// The security profile its template has: `restricted` when it meets that level, `baseline`
    /// when it meets that one and sets nothing that stops an image that runs as root. Absent for
    /// any other template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_security: Option<crate::PodSecurityLevel>,
    /// The settings that break the `restricted` level, when it has no `podSecurity`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breaks_restricted: Vec<crate::PodSecuritySetting>,
    /// Its pods can access the node they run on: a host namespace or path, a privileged
    /// container, or a capability the `baseline` level refuses.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub reaches_host: bool,
    /// How a Deployment, StatefulSet or DaemonSet selects its pods (`spec.selector`); absent
    /// for a Job or CronJob.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<WorkloadSelector>,
    /// What is going wrong with it, in plain words, sorted by kind then container. The
    /// projection leaves this empty: diagnoses need the namespace's events and the time of the
    /// read, so the API fills it in when it serves the project document.
    #[serde(default)]
    pub diagnoses: Vec<crate::Diagnosis>,
    /// What it does for the project; see [`Service::role_now`].
    pub role: ServiceRole,
}

/// What a service does for its project, for how a client groups and draws it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum ServiceRole {
    /// An Ingress or `HTTPRoute` sends public traffic to it.
    Web,
    /// Only a Kubernetes Service selects it.
    Internal,
    /// Nothing sends traffic to it.
    #[default]
    Worker,
    /// A Job or a CronJob.
    Job,
    /// A data store (see [`Service::data_store`]).
    Data,
}

impl Service {
    /// Its role from its routes, data store, kind and endpoints, in that order.
    #[must_use]
    pub const fn role_now(&self) -> ServiceRole {
        if !self.route_names.is_empty() {
            ServiceRole::Web
        } else if self.data_store.is_some() {
            ServiceRole::Data
        } else if matches!(
            self.workload.kind,
            crate::WorkloadKind::CronJob | crate::WorkloadKind::Job
        ) {
            ServiceRole::Job
        } else if !self.endpoint_names.is_empty() {
            ServiceRole::Internal
        } else {
            ServiceRole::Worker
        }
    }
}

/// A workload's pod selector, as a Kubernetes Service can repeat it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct WorkloadSelector {
    /// `matchLabels`.
    pub match_labels: BTreeMap<String, String>,
    /// It also has `matchExpressions`, which a Service's selector cannot say.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub expressions: bool,
}

/// The kinds the project's resource list shows. Attribution covers every kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum ResourceKind {
    /// A ConfigMap.
    ConfigMap,
    /// An Ingress.
    Ingress,
    /// A persistent volume claim.
    PersistentVolumeClaim,
    /// A Secret: metadata and type only, never its values.
    Secret,
    /// A Kubernetes Service.
    Service,
}

/// A resource of the namespace and the workloads it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    /// Its resource name, `projects/<project>/resources/<kind>/<name>`; see [`crate::id`].
    pub id: String,
    /// The resource's kind.
    pub kind: ResourceKind,
    /// The resource's name.
    pub name: String,
    /// Owned, shared or orphan, and by which workloads.
    pub attribution: Attribution,
    /// The tool that manages the resource, if any.
    pub provenance: Provenance,
    /// For a ConfigMap or Secret, how many keys it holds, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_count: Option<usize>,
    /// The resource object.
    pub origin: ObjectReference,
}

/// How a workload uses a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum RelationKind {
    /// An `env` entry reads one key (`valueFrom`).
    EnvReference,
    /// An `envFrom` entry imports every key.
    EnvImport,
    /// A pod volume (directly, or as a projected volume source).
    Volume,
    /// A StatefulSet's claim template created the PVC (`<template>-<set>-<ordinal>`).
    ClaimTemplate,
    /// `imagePullSecrets`.
    ImagePullSecret,
    /// A Service's or `PodDisruptionBudget`'s selector matches the workload's pod labels.
    Selector,
    /// An Ingress routes to a Service that selects the workload, or names a TLS Secret
    /// (`spec.tls[].secretName`) for the hostnames it serves.
    Route,
    /// A `HorizontalPodAutoscaler`'s `scaleTargetRef` names the workload.
    ScaleTarget,
    /// The workload is the object's controller, or its controller's, up the owner references:
    /// the garbage collector deletes the object with the workload.
    Owner,
    /// Owner references tie the object to one the workload uses: it is the top owner of one, or
    /// its nearest owner belongs to the workload. It is not deleted with the workload.
    ThroughOwner,
    /// A field that the catalog declares for a custom object's kind names its parent, such as a
    /// MariaDB `Backup`'s `spec.mariaDbRef.name`.
    Declared,
}

/// One reference between a workload and a resource.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Relation {
    /// The workload.
    pub workload: WorkloadRef,
    /// The resource.
    pub object: LocalObjectRef,
    /// How the workload uses it.
    pub kind: RelationKind,
    /// Where the reference is written: in the workload, or for `Selector`, `Route`,
    /// `ScaleTarget` and `Owner` in the resource.
    pub origin: ObjectReference,
}

/// The resource kinds' Kubernetes names.
impl ResourceKind {
    /// Every kind, in [`Ord`] order.
    pub const ALL: [Self; 5] = [
        Self::ConfigMap,
        Self::Ingress,
        Self::PersistentVolumeClaim,
        Self::Secret,
        Self::Service,
    ];

    /// The Kubernetes kind name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConfigMap => "ConfigMap",
            Self::Ingress => "Ingress",
            Self::PersistentVolumeClaim => "PersistentVolumeClaim",
            Self::Secret => "Secret",
            Self::Service => "Service",
        }
    }

    /// The kind as a path segment: lower case (`configmap`); see [`crate::id`].
    #[must_use]
    pub const fn segment(self) -> &'static str {
        match self {
            Self::ConfigMap => "configmap",
            Self::Ingress => "ingress",
            Self::PersistentVolumeClaim => "persistentvolumeclaim",
            Self::Secret => "secret",
            Self::Service => "service",
        }
    }

    /// The kind named `text` in any case (`configmap`, `ConfigMap`).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str().eq_ignore_ascii_case(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::readiness::{Readiness, Reason, Status};
    use crate::{
        Classification, DataStore, PodCause, Replicas, ServiceStatus, StatusWord, WorkloadKind,
    };

    fn service(kind: WorkloadKind) -> Service {
        Service {
            id: "projects/p/services/deployment/web".to_owned(),
            workload: WorkloadSummary {
                kind,
                name: "web".to_owned(),
                namespace: "p".to_owned(),
                classification: Classification::default(),
                readiness: Readiness {
                    status: Status::Current,
                    reason: Reason::Available,
                },
                conditions: Vec::new(),
                replicas: Some(Replicas {
                    ready: 0,
                    desired: 1,
                }),
                image: None,
                created_at: None,
                documentation: None,
                schedule: None,
                provenance: Provenance {
                    tool: None,
                    managed_by: None,
                },
                origin: ObjectReference::object(kind.as_str(), "web"),
                owner_references: Vec::new(),
            },
            status: ServiceStatus {
                health: Health::Ok,
                word: StatusWord::Ready,
                reason: None,
                cause: None::<PodCause>,
            },
            pods: Vec::new(),
            containers: Vec::new(),
            image_pull_secrets: Vec::new(),
            endpoint_names: Vec::new(),
            route_names: Vec::new(),
            data_store: None,
            display_name: None,
            app_name: None,
            config_reload: None,
            build_sources: BTreeMap::new(),
            image_updates: None,
            run_as: None,
            pod_security: None,
            breaks_restricted: Vec::new(),
            reaches_host: false,
            selector: None,
            diagnoses: Vec::new(),
            role: ServiceRole::Worker,
        }
    }

    #[test]
    fn a_role_comes_from_routes_then_data_store_then_kind_then_endpoints() {
        let mut s = service(WorkloadKind::Deployment);
        assert_eq!(s.role_now(), ServiceRole::Worker);
        s.endpoint_names = vec!["web".to_owned()];
        assert_eq!(s.role_now(), ServiceRole::Internal);
        s.data_store = Some(DataStore::Postgres);
        assert_eq!(s.role_now(), ServiceRole::Data);
        s.route_names = vec!["web".to_owned()];
        assert_eq!(s.role_now(), ServiceRole::Web);
        let mut job = service(WorkloadKind::CronJob);
        job.endpoint_names = vec!["web".to_owned()];
        assert_eq!(job.role_now(), ServiceRole::Job);
    }
}
