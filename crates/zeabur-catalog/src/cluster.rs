//! The catalog engine's cluster calls over Zeabur's [`zeabur_kube::Cluster`], as the person.
//!
//! The engine plans and applies components ([`zeabur_catalog_engine::plan`],
//! [`zeabur_catalog_engine::apply`]); every read and write it makes goes through the person's
//! client, so kube-apiserver authorises each with the person's rights. Zeabur forces the apply of
//! the person's layer: a value the person saves replaces one `kubectl` set at the same key.

#![expect(
    clippy::disallowed_types,
    reason = "the engine's calls carry objects of any kind"
)]

use std::collections::BTreeMap;

use kube::core::params::Preconditions as EnginePreconditions;
use kube::core::response::{Status as KubeStatus, StatusCause, StatusDetails, StatusSummary};
use kube::core::{ApiResource, DynamicObject};
use zeabur_catalog_engine::cluster::{Cluster, ClusterError, Written};
use zeabur_catalog_engine::facts::{ClusterFacts, Unreadable};
use zeabur_catalog_engine::objects::{FIELD_MANAGER, SETTINGS_FIELD_MANAGER, ServedResource};
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{
    ClusterExt as _, ObjectTarget, Preconditions, ResourceRef, WriteBody, WriteRequest,
};
use zeabur_model::status::{self, Status};

/// The person's cluster, as the engine reads and writes it.
#[derive(Clone, Copy)]
pub struct PersonCluster<'a>(pub &'a dyn zeabur_kube::Cluster);

impl std::fmt::Debug for PersonCluster<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersonCluster").finish_non_exhaustive()
    }
}

impl PersonCluster<'_> {
    async fn send(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        body: WriteBody,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        let request = WriteRequest {
            target: target(resource, namespace, name),
            body,
            dry_run,
        };
        let written = self.0.write(&request).await.map_err(from_zeabur)?;
        Ok(Written {
            uid: written.uid,
            resource_version: written.resource_version,
            generation: written.generation,
            warnings: written.warnings,
        })
    }

    async fn apply_as(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        field_manager: &'static str,
        force: bool,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        let name = object.metadata.name.as_deref().ok_or_else(|| {
            ClusterError::Decode(format!("{} has no metadata.name", resource.kind))
        })?;
        let namespace = object.metadata.namespace.as_deref();
        let object =
            serde_json::to_value(object).map_err(|e| ClusterError::Decode(e.to_string()))?;
        // Zeabur's client applies as `zeabur` by default.
        let body = if field_manager == FIELD_MANAGER && !force {
            WriteBody::Apply(object)
        } else {
            WriteBody::ApplyAs {
                field_manager,
                object,
                force,
            }
        };
        self.send(resource, namespace, name, body, dry_run).await
    }
}

impl Cluster for PersonCluster<'_> {
    async fn version(&self) -> Result<String, ClusterError> {
        self.0.version().await.map_err(from_zeabur)
    }

    async fn served_resources(&self) -> Result<Vec<ServedResource>, ClusterError> {
        let served = self.0.served_resources().await.map_err(from_zeabur)?;
        Ok(served
            .into_iter()
            .map(|r| ServedResource {
                group: r.group,
                version: r.version,
                resource: r.resource,
                kind: r.kind,
                namespaced: r.namespaced,
                verbs: r.verbs,
            })
            .collect())
    }

    async fn get(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
    ) -> Result<Option<DynamicObject>, ClusterError> {
        self.0
            .find_object(&resource_ref(resource), namespace, name)
            .await
            .map_err(from_zeabur)
    }

    async fn list(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> Result<Vec<DynamicObject>, ClusterError> {
        let selector = Selector::parse(label_selector)?;
        let objects = self
            .0
            .list_objects(&resource_ref(resource), namespace)
            .await
            .map_err(from_zeabur)?
            .unwrap_or_default();
        Ok(objects
            .into_iter()
            .filter(|o| selector.selects(&o.metadata))
            .collect())
    }

    async fn list_metadata(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> Result<Vec<ObjectMeta>, ClusterError> {
        let selector = Selector::parse(label_selector)?;
        let listed = self
            .0
            .list_metadata(&resource_ref(resource), namespace)
            .await
            .map_err(from_zeabur)?
            .unwrap_or_default();
        Ok(listed.into_iter().filter(|m| selector.selects(m)).collect())
    }

    async fn secret_data(
        &self,
        namespace: &str,
        name: &str,
    ) -> Result<Option<BTreeMap<String, Vec<u8>>>, ClusterError> {
        let found = self
            .0
            .find_object(&ResourceRef::of::<Secret>(), Some(namespace), name)
            .await
            .map_err(from_zeabur)?;
        if found.is_none() {
            return Ok(None);
        }
        match self.0.reveal_secret(namespace, name).await {
            Ok(values) => Ok(Some(values)),
            Err(zeabur_kube::ClusterError::Status(s)) if s.code == 404 => Ok(None),
            Err(e) => Err(from_zeabur(e)),
        }
    }

    async fn apply(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        force: bool,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        self.apply_as(resource, object, FIELD_MANAGER, force, dry_run)
            .await
    }

    async fn apply_settings(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        self.apply_as(resource, object, SETTINGS_FIELD_MANAGER, true, dry_run)
            .await
    }

    async fn delete(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        preconditions: &EnginePreconditions,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        let preconditions = Preconditions {
            uid: preconditions.uid.clone(),
            resource_version: preconditions.resource_version.clone(),
            ..Preconditions::default()
        };
        self.send(
            resource,
            namespace,
            name,
            WriteBody::Delete(preconditions),
            dry_run,
        )
        .await
    }
}

/// The `key=value` terms of a label selector, the only form the engine sends.
struct Selector(Vec<(String, String)>);

impl Selector {
    fn parse(selector: Option<&str>) -> Result<Self, ClusterError> {
        let terms = selector
            .into_iter()
            .flat_map(|s| s.split(','))
            .filter(|t| !t.is_empty())
            .map(|term| {
                term.split_once('=')
                    .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
                    .ok_or_else(|| {
                        ClusterError::Decode(format!("unsupported label selector {term}"))
                    })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self(terms))
    }

    fn selects(&self, metadata: &ObjectMeta) -> bool {
        self.0.iter().all(|(key, value)| {
            metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(key))
                .is_some_and(|v| v == value)
        })
    }
}

/// Zeabur's reference to `resource`.
#[must_use]
pub fn resource_ref(resource: &ApiResource) -> ResourceRef {
    ResourceRef::new(
        &resource.group,
        &resource.version,
        &resource.plural,
        &resource.kind,
    )
}

/// Zeabur's write target for the object `name` of `resource` in `namespace`.
#[must_use]
pub fn target(resource: &ApiResource, namespace: Option<&str>, name: &str) -> ObjectTarget {
    resource_ref(resource).target(namespace.unwrap_or_default(), name)
}

/// The engine's error for a call that Zeabur's client failed.
#[must_use]
pub fn from_zeabur(error: zeabur_kube::ClusterError) -> ClusterError {
    match error {
        zeabur_kube::ClusterError::Status(status) => ClusterError::from(kube_status(status)),
        zeabur_kube::ClusterError::Transport(e) => ClusterError::Transport(e),
        zeabur_kube::ClusterError::Decode(e) => ClusterError::Decode(e),
        zeabur_kube::ClusterError::InvalidName(name) => {
            ClusterError::from(kube_status(status_not_found(&name)))
        }
    }
}

/// Zeabur's error for a call of the engine that failed.
#[must_use]
pub fn to_zeabur(error: ClusterError) -> zeabur_kube::ClusterError {
    match error {
        ClusterError::Status(status) => zeabur_kube::ClusterError::Status(zeabur_status(*status)),
        ClusterError::Transport(e) => zeabur_kube::ClusterError::Transport(e),
        ClusterError::Decode(e) => zeabur_kube::ClusterError::Decode(e),
        other => zeabur_kube::ClusterError::Decode(other.to_string()),
    }
}

fn status_not_found(name: &str) -> Status {
    Status::new(404, "NotFound", format!("no such object: {name}"))
}

fn kube_status(status: Status) -> KubeStatus {
    let details = status.details.map(|d| StatusDetails {
        name: d.name,
        group: d.group,
        kind: d.kind,
        uid: String::new(),
        causes: d
            .causes
            .into_iter()
            .map(|c| StatusCause {
                reason: c.reason,
                message: c.message,
                field: c.field,
            })
            .collect(),
        retry_after_seconds: d.retry_after_seconds.unwrap_or_default(),
    });
    KubeStatus {
        status: Some(StatusSummary::Failure),
        code: status.code,
        message: status.message,
        reason: status.reason,
        details,
        metadata: None,
    }
}

fn zeabur_status(status: KubeStatus) -> Status {
    let mut zeabur = Status::new(status.code, status.reason, status.message);
    zeabur.details = status.details.map(|d| {
        Box::new(status::StatusDetails {
            name: d.name,
            group: d.group,
            kind: d.kind,
            causes: d
                .causes
                .into_iter()
                .map(|c| status::StatusCause {
                    reason: c.reason,
                    message: c.message,
                    field: c.field,
                })
                .collect(),
            retry_after_seconds: (d.retry_after_seconds != 0).then_some(d.retry_after_seconds),
        })
    });
    zeabur
}

/// The catalog engine's facts of a cluster, from those Zeabur's client read.
#[must_use]
pub fn cluster_facts(facts: &zeabur_kube::ClusterFacts) -> ClusterFacts {
    let mut engine = ClusterFacts::default();
    engine.version.clone_from(&facts.version);
    engine.nodes = facts.nodes;
    engine.crds.clone_from(&facts.crds);
    engine.api_services.clone_from(&facts.api_services);
    engine
        .ingress_controllers
        .clone_from(&facts.ingress_controllers);
    engine
        .gateway_controllers
        .clone_from(&facts.gateway_controllers);
    engine.helm_releases.clone_from(&facts.helm_releases);
    engine.k3s_helm_charts.clone_from(&facts.k3s_helm_charts);
    engine
        .k3s_helm_chart_versions
        .clone_from(&facts.k3s_helm_chart_versions);
    engine
        .k3s_helm_chart_labels
        .clone_from(&facts.k3s_helm_chart_labels);
    engine
        .rke2_packaged_charts
        .clone_from(&facts.rke2_packaged_charts);
    engine.workload_labels.clone_from(&facts.workload_labels);
    engine.unreadable = facts
        .unreadable
        .iter()
        .map(|u| Unreadable {
            resource: u.resource.clone(),
            status: kube_status(u.status.clone()),
        })
        .collect();
    engine
}
