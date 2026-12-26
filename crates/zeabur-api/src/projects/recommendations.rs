//! What the Vertical Pod Autoscaler's recommender suggests for a project's services.
//!
//! One read of the `VerticalPodAutoscaler` objects in the namespace, as the person (see
//! `zeabur_modules::vertical_pod_autoscaler`).
//!
//! A service created while the component is installed gets its autoscaler with the plan that
//! creates it. A service made before has none; the answer gives the autoscaler it would get, which
//! the service's Settings plan as a `create` when the person asks for suggestions.

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::apps::v1::{Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterExt as _, Listed};
use zeabur_model::{ObjectReference, WorkloadKind, WorkloadRef};
use zeabur_modules::vertical_pod_autoscaler::crd::VerticalPodAutoscaler;
use zeabur_modules::vertical_pod_autoscaler::{self as vpa, AUTOSCALERS};
use zeabur_modules::{NotReadable, Reading, try_parsed};

use crate::cluster::modules;
use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::Person;

#[expect(
    clippy::disallowed_types,
    reason = "the object a create change carries, as JSON"
)]
type RawObject = serde_json::Value;

/// The requests the recommender suggests for one container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SuggestedRequests)]
pub struct SuggestedRequests {
    /// The container.
    pub container: String,
    /// The CPU request, in whole millicores (`25m`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<String>,
    /// The memory request, in whole mebibytes (`64Mi`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
}

/// One workload that an autoscaler measures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MeasuredWorkload {
    /// The workload.
    pub workload: WorkloadRef,
    /// Its autoscaler.
    pub origin: ObjectReference,
    /// The suggestion for each container; empty until the recommender has measured the pods.
    pub containers: Vec<SuggestedRequests>,
}

/// A workload with no autoscaler yet, and the one Zeabur would create for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnmeasuredWorkload {
    /// The workload.
    pub workload: WorkloadRef,
    /// The `VerticalPodAutoscaler` to create, for a `create` change.
    #[schema(value_type = zeabur_model::object_schema::KubeObject)]
    pub autoscaler: RawObject,
}

/// What the recommender suggests for a project's workloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRecommendations {
    /// `projects/{project}/recommendations`.
    pub id: String,
    /// Why the autoscalers could not be read: `404 NotFound` when the cluster does not serve
    /// `VerticalPodAutoscaler`, the refusal when the person may not read them. Absent when they
    /// were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The workloads an autoscaler measures.
    pub measured: Vec<MeasuredWorkload>,
    /// The Deployments and StatefulSets no autoscaler measures, which no controller owns.
    pub unmeasured: Vec<UnmeasuredWorkload>,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// What the Vertical Pod Autoscaler's recommender suggests for each workload of a project, from
/// the `VerticalPodAutoscaler` objects in its namespace, and the autoscaler each workload without
/// one would get. Always `200`: `state` says when the cluster does not serve the kind or the
/// person may not read it (`unreadable` names the refusal).
#[utoipa::path(get, path = "/api/v1/projects/{project}/recommendations", tag = "projects",
    operation_id = "getProjectRecommendations",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectRecommendations),
              Problems<401>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectRecommendations>, ApiError> {
    let mut out = ProjectRecommendations {
        id: format!("projects/{project}/recommendations"),
        error: None,
        measured: Vec::new(),
        unmeasured: Vec::new(),
        errors: Vec::new(),
    };
    let read = modules::read_in(cluster.as_ref(), &AUTOSCALERS, Some(&project))
        .await
        .map_err(|e| ApiError::from(e.into_problem("the VerticalPodAutoscalers")))?;
    let objects = match read {
        Reading::Objects(objects) => objects,
        Reading::NotInstalled(absent) => {
            out.error = Some(absent);
            return Ok(Json(out));
        }
        Reading::Refused(refusal) => {
            out.error = Some(refusal.clone());
            out.errors.push(refusal);
            return Ok(Json(out));
        }
    };
    let (autoscalers, unread) = objects
        .iter()
        .map(try_parsed::<VerticalPodAutoscaler>)
        .collect::<Listed<_, _>>()
        .partial();
    out.errors.extend(unread.iter().map(NotReadable::status));
    out.measured = autoscalers
        .into_iter()
        .filter_map(|autoscaler| {
            Some(MeasuredWorkload {
                workload: vpa::target(&autoscaler)?,
                containers: vpa::suggestions(&autoscaler)
                    .into_iter()
                    .map(|s| SuggestedRequests {
                        container: s.container,
                        cpu: s.cpu,
                        memory: s.memory,
                    })
                    .collect(),
                origin: ObjectReference::complete(
                    "autoscaling.k8s.io/v1",
                    AUTOSCALERS.kind,
                    Some(&project),
                    autoscaler.metadata.name.as_deref().unwrap_or_default(),
                ),
            })
        })
        .collect();
    out.measured.sort_by(|a, b| a.workload.cmp(&b.workload));
    let names = objects
        .iter()
        .filter_map(|o| o.metadata.name.as_deref())
        .collect::<Vec<_>>();
    for workload in workloads(cluster.as_ref(), &project, &mut out.errors).await? {
        let measured = out.measured.iter().any(|m| m.workload == workload);
        if measured || names.contains(&workload.name.as_str()) {
            continue;
        }
        let autoscaler = serde_json::to_value(vpa::for_workload(&workload)).map_err(|e| {
            ApiError::from(Problem::new(
                Kind::Internal,
                format!("Zeabur could not write the VerticalPodAutoscaler: {e}"),
            ))
        })?;
        out.unmeasured.push(UnmeasuredWorkload {
            workload,
            autoscaler,
        });
    }
    Ok(Json(out))
}

/// The project's Deployments and StatefulSets that no controller owns, by kind and name. A list
/// the person may not read is named in `unreadable`.
async fn workloads(
    cluster: &dyn Cluster,
    project: &str,
    unreadable: &mut Vec<Status>,
) -> Result<Vec<WorkloadRef>, ApiError> {
    let mut out = Vec::new();
    let deployments = cluster.list::<Deployment>(Some(project)).await;
    out.extend(listed(
        deployments.map(|l| l.into_iter().map(|d| d.metadata).collect()),
        WorkloadKind::Deployment,
        list_of::<Deployment>(Some(project)),
        unreadable,
    )?);
    let stateful_sets = cluster.list::<StatefulSet>(Some(project)).await;
    out.extend(listed(
        stateful_sets.map(|l| l.into_iter().map(|s| s.metadata).collect()),
        WorkloadKind::StatefulSet,
        list_of::<StatefulSet>(Some(project)),
        unreadable,
    )?);
    out.sort();
    Ok(out)
}

fn listed(
    read: Result<Vec<ObjectMeta>, zeabur_kube::ClusterError>,
    kind: WorkloadKind,
    request: Denied,
    unreadable: &mut Vec<Status>,
) -> Result<Vec<WorkloadRef>, ApiError> {
    let metas = match read {
        Ok(metas) => metas,
        Err(error) => {
            let what = request.resource.clone();
            let refusal = error
                .into_unreadable(request)
                .map_err(|e| ApiError::from(e.into_problem(&what)))?;
            unreadable.push(refusal.into());
            return Ok(Vec::new());
        }
    };
    Ok(metas
        .into_iter()
        .filter(|meta| zeabur_graph::controller_of(meta).is_none())
        .filter_map(|meta| {
            Some(WorkloadRef {
                kind,
                name: meta.name?,
            })
        })
        .collect())
}
