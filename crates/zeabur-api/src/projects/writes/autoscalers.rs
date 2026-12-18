//! The `VerticalPodAutoscaler` of each service, where the cluster serves the kind (see
//! `zeabur_modules::vertical_pod_autoscaler`): a plan that creates a service also creates its
//! autoscaler, and a plan that deletes a service with what it made also deletes the autoscaler
//! that measures it. Both are changes of the plan, so the person sees them before the apply.

use std::borrow::Cow;
use std::collections::BTreeMap;

use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_graph::controller_of;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::adapters::provenance::detect_tool;
use zeabur_model::{WorkloadKind, WorkloadRef};
use zeabur_modules::Reading;
use zeabur_modules::vertical_pod_autoscaler::crd::VerticalPodAutoscaler;
use zeabur_modules::vertical_pod_autoscaler::{AUTOSCALERS, SERVICE_LABEL, for_workload, target};
use zeabur_plan::{Change, PlanRequest, ResourceRef, ServedKind};

use crate::cluster::modules;
use crate::error::ApiError;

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
    if !served || !may(cluster, "create", project).await {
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
        });
    }
    Ok(out)
}

/// Whether kube-apiserver lets the person `verb` autoscalers in `project`. The autoscaler is
/// optional, so a person who may not create or delete one still creates or deletes the service,
/// without it; an unanswered review counts as no.
async fn may(cluster: &dyn Cluster, verb: &str, project: &str) -> bool {
    let right = Denied::new(
        verb,
        AUTOSCALERS.group,
        AUTOSCALERS.resource,
        Some(project),
        None,
    );
    matches!(cluster.review_access(&right).await, Ok(true))
}

/// A `delete` of each autoscaler Zeabur made for a service that `request` deletes with what it
/// made. Nothing when the cluster does not serve the kind or the person may not list or delete
/// it; an autoscaler left behind measures nothing.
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
    if workloads.is_empty() || !may(cluster, "delete", project).await {
        return Ok(Vec::new());
    }
    let objects = match modules::read_in(cluster, &AUTOSCALERS, Some(project)).await {
        Ok(Reading::Objects(objects)) => objects,
        Ok(Reading::NotInstalled(_) | Reading::Refused(_)) => return Ok(Vec::new()),
        Err(error) => {
            return Err(ApiError::from(
                error.into_problem("the VerticalPodAutoscalers"),
            ));
        }
    };
    let resource = ResourceRef {
        group: AUTOSCALERS.group.to_owned(),
        version: AUTOSCALERS.version.to_owned(),
        resource: AUTOSCALERS.resource.to_owned(),
    };
    Ok(objects
        .iter()
        .filter_map(|object| zeabur_modules::try_parsed::<VerticalPodAutoscaler>(object).ok())
        // An autoscaler Helm, Argo CD or Flux manages, or another controller owns, is theirs to
        // delete, as `zeabur_plan::owned` leaves such objects; it stays, and the service goes.
        .filter(|autoscaler| {
            detect_tool(&autoscaler.metadata).is_none()
                && controller_of(&autoscaler.metadata).is_none()
        })
        // Hand-written YAML writes the service label too: only an autoscaler whose label Zeabur
        // wrote goes.
        .filter(|autoscaler| {
            target(autoscaler).is_some_and(|workload| {
                workloads.contains(&workload)
                    && autoscaler
                        .metadata
                        .labels
                        .as_ref()
                        .and_then(|labels| labels.get(SERVICE_LABEL))
                        .is_some_and(|service| *service == workload.name)
                    && zeabur_plan::zeabur_wrote_label(&autoscaler.metadata, SERVICE_LABEL)
            })
        })
        .filter_map(|autoscaler| autoscaler.metadata.name)
        .map(|name| Change::Delete {
            resource: resource.clone(),
            name,
            resource_version: None,
            owned: false,
            with: None,
        })
        .collect())
}
