//! The `VerticalPodAutoscaler` of each service, where the cluster serves the kind (see
//! `zeabur_modules::vertical_pod_autoscaler`): a plan that creates a service also creates its
//! autoscaler, and a plan that deletes a service with what it made also deletes the autoscaler
//! that measures it and the `ScaledObject` that scales it (see `zeabur_modules::keda`). They are
//! changes of the plan, so the person sees them before the apply.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_graph::controller_of;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::adapters::provenance::detect_tool;
use zeabur_model::kernel::names::LABEL_SERVICE;
use zeabur_model::{WorkloadKind, WorkloadRef};
use zeabur_modules::keda::crd::ScaledObject;
use zeabur_modules::keda::{self, SCALED_OBJECTS};
use zeabur_modules::vertical_pod_autoscaler::crd::VerticalPodAutoscaler;
use zeabur_modules::vertical_pod_autoscaler::{AUTOSCALERS, for_workload, target};
use zeabur_modules::{Read, Reading};
use zeabur_plan::{Change, PlanRequest, ResourceRef, ServedKind};

use crate::cluster::modules;
use crate::error::ApiError;
use crate::projects::database_changes::unread;

/// `request` with the autoscaler changes of the services it creates and deletes; `request`
/// itself when it has none.
pub(super) async fn with_autoscalers<'a>(
    cluster: &dyn Cluster,
    project: &str,
    request: &'a PlanRequest,
    kinds: &[ServedKind],
) -> Result<Cow<'a, PlanRequest>, ApiError> {
    let mut added = created(cluster, project, request, kinds).await?;
    added.extend(deleted(cluster, project, request).await?);
    if added.is_empty() {
        return Ok(Cow::Borrowed(request));
    }
    let mut out = request.clone();
    out.changes.extend(added);
    Ok(Cow::Owned(out))
}

/// The workloads of the services `request` creates.
fn new_services(request: &PlanRequest) -> impl Iterator<Item = WorkloadRef> + '_ {
    request.changes.iter().filter_map(|change| {
        let name = if let Change::CreateImageService(service) = change {
            &service.name
        } else if let Change::CreateBuiltService(service) = change {
            &service.name
        } else {
            return None;
        };
        Some(WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: name.clone(),
        })
    })
}

/// A `create` of the autoscaler of each new service, when the cluster serves the kind. A service
/// whose name an autoscaler already has keeps that one: it measures the workload of that name.
async fn created(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    kinds: &[ServedKind],
) -> Result<Vec<Change>, ApiError> {
    let served = kinds
        .iter()
        .any(|k| k.group == AUTOSCALERS.group && k.kind == AUTOSCALERS.kind);
    if !served || !may(cluster, "create", &AUTOSCALERS, project).await {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for workload in new_services(request) {
        let found = cluster
            .find_object(&AUTOSCALERS.resource(), Some(project), &workload.name)
            .await;
        match found {
            Ok(Some(_)) => continue,
            Ok(None) => {}
            Err(error) if error.is_refused() => continue,
            Err(error) => {
                let what = format!("VerticalPodAutoscaler {}", workload.name);
                return Err(ApiError::from(error.into_problem(&what)));
            }
        }
        let object = serde_json::to_value(for_workload(&workload)).map_err(|e| {
            ApiError::from(Problem::new(
                Kind::Internal,
                format!("Zeabur could not write the VerticalPodAutoscaler: {e}"),
            ))
        })?;
        out.push(Change::Create {
            object,
            yaml: None,
            generate: BTreeMap::new(),
            copy_from: None,
        });
    }
    Ok(out)
}

/// Whether kube-apiserver lets the person `verb` the objects of `read` in `project`. They are
/// optional, so a person who may not create or delete one still creates or deletes the service,
/// without it; an unanswered review counts as no.
async fn may(cluster: &dyn Cluster, verb: &str, read: &Read, project: &str) -> bool {
    let right = Denied::new(verb, read.group, read.resource, Some(project), None);
    matches!(cluster.review_access(&right).await, Ok(true))
}

/// A `delete` of each autoscaler and `ScaledObject` Zeabur made for a service that `request`
/// deletes with what it made.
async fn deleted(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
) -> Result<Vec<Change>, ApiError> {
    let workloads: Vec<WorkloadRef> = request
        .changes
        .iter()
        .filter_map(|change| {
            let Change::Delete {
                resource,
                name,
                owned: true,
                ..
            } = change
            else {
                return None;
            };
            zeabur_plan::workload_of(resource, name)
        })
        .collect();
    if workloads.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = made_for::<VerticalPodAutoscaler>(
        cluster,
        project,
        request,
        &workloads,
        &AUTOSCALERS,
        target,
    )
    .await?;
    out.extend(
        made_for::<ScaledObject>(
            cluster,
            project,
            request,
            &workloads,
            &SCALED_OBJECTS,
            keda::target,
        )
        .await?,
    );
    Ok(out)
}

/// A `delete` of each object of `read` that Zeabur made for one of `workloads`; `target` tells
/// which one it is for. Nothing when the cluster does not serve the kind or the person may not
/// list or delete it. One with the label of a workload that does not read fails the plan, which
/// would leave it behind, unless `request` deletes it itself.
async fn made_for<T: kube::Resource + DeserializeOwned>(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    workloads: &[WorkloadRef],
    read: &Read,
    target: impl Fn(&T) -> Option<WorkloadRef>,
) -> Result<Vec<Change>, ApiError> {
    if !may(cluster, "delete", read, project).await {
        return Ok(Vec::new());
    }
    let objects = match modules::read_in(cluster, read, Some(project)).await {
        Ok(Reading::Objects(objects)) => objects,
        Ok(Reading::NotInstalled(_) | Reading::Refused(_)) => return Ok(Vec::new()),
        Err(error) => {
            return Err(ApiError::from(
                error.into_problem(&format!("the {}s", read.kind)),
            ));
        }
    };
    let resource = ResourceRef {
        group: read.group.to_owned(),
        version: read.version.to_owned(),
        resource: read.resource.to_owned(),
    };
    let deleted = |object: Option<&String>| {
        request.changes.iter().any(|change| {
            matches!(change, Change::Delete { resource: of, name, .. }
                if *of == resource && object == Some(name))
        })
    };
    let made = objects
        .iter()
        .filter(|object| !deleted(object.metadata.name.as_ref()))
        .filter(|object| workloads.iter().any(|w| is_ours(&object.metadata, w)))
        .map(zeabur_modules::try_parsed::<T>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| unread(e.status()))?;
    Ok(made
        .iter()
        .filter(|object| {
            target(object).is_some_and(|workload| {
                workloads.contains(&workload) && is_ours(object.meta(), &workload)
            })
        })
        .filter_map(|object| object.meta().name.clone())
        .map(|name| Change::Delete {
            resource: resource.clone(),
            name,
            resource_version: None,
            uid: None,
            owned: false,
            with: None,
        })
        .collect())
}

/// Whether Zeabur made the object for `workload`. One that Helm, Argo CD or Flux manages, or
/// another controller owns, is theirs to delete, as `zeabur_plan::owned` leaves such objects;
/// `app.kubernetes.io/name`, which other tools write too, does not tell.
fn is_ours(metadata: &ObjectMeta, workload: &WorkloadRef) -> bool {
    detect_tool(metadata).is_none()
        && controller_of(metadata).is_none()
        && metadata
            .labels
            .as_ref()
            .and_then(|labels| labels.get(LABEL_SERVICE))
            .is_some_and(|service| *service == workload.name)
}
