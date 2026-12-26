//! How a project's services scale automatically.
//!
//! One read of the `ScaledObject`s and one of the autoscalers in the namespace, as the person.
//! While a rule scales on a queue, the workloads of such rules are listed too, for the work that
//! waits. A rule is changed with the plan's `create`, `edit` and `delete`.

use std::collections::BTreeMap;

use serde::Serialize;
use serde::de::DeserializeOwned;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Status};
use zeabur_kube::k8s_openapi::api::apps::v1::{Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use zeabur_kube::{Cluster, ClusterExt as _, ResourceRef, k8s_openapi};
use zeabur_model::{AccessReview, WorkloadKind, WorkloadRef};
use zeabur_modules::Reading;
use zeabur_modules::keda::crd::ScaledObject;
use zeabur_modules::keda::{self, Rule, SCALED_OBJECTS};

use crate::cluster::modules;
use crate::error::{ApiError, Problems, list_of};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::views::unread;

/// How a project's services scale automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectScaling {
    /// `projects/{project}/scaling`.
    pub id: String,
    /// Why the `ScaledObject`s could not be read: `404 NotFound` when the cluster does not serve
    /// them, the refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Whether the person may create a `ScaledObject` in the project.
    pub can_create: AccessReview,
    /// The rules, by workload.
    pub items: Vec<Rule>,
    /// Workloads scaled by a `HorizontalPodAutoscaler`.
    pub horizontal: Vec<WorkloadRef>,
    /// The objects that do not read, so their rules are not known.
    pub errors: Vec<Status>,
}

/// KEDA rules and workloads with horizontal autoscaling. `error` says when KEDA is unavailable.
/// `errors` lists unreadable rules and failures to list horizontal autoscalers.
#[utoipa::path(get, path = "/api/v1/projects/{project}/scaling", tag = "projects",
    operation_id = "getProjectScaling",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectScaling), Problems<401>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectScaling>, ApiError> {
    let create = Denied::new(
        "create",
        SCALED_OBJECTS.group,
        SCALED_OBJECTS.resource,
        Some(&project),
        None,
    );
    let (read, can_create, horizontal) = tokio::join!(
        modules::read_in(cluster.as_ref(), &SCALED_OBJECTS, Some(&project)),
        cluster.review_access(&create),
        cluster.list::<HorizontalPodAutoscaler>(Some(&project)),
    );
    let mut out = ProjectScaling {
        id: format!("projects/{project}/scaling"),
        error: None,
        can_create: AccessReview::from(can_create),
        items: Vec::new(),
        horizontal: Vec::new(),
        errors: Vec::new(),
    };
    match read.map_err(|e| ApiError::from(e.into_problem("the ScaledObjects")))? {
        Reading::Objects(objects) => {
            let mut rules = Vec::new();
            for object in &objects {
                match zeabur_modules::try_parsed::<ScaledObject>(object) {
                    Ok(scaled) => rules.extend(keda::rule(&scaled).map(|rule| (scaled, rule))),
                    Err(error) => out.errors.push(error.status()),
                }
            }
            let autoscalers = horizontal.as_deref().unwrap_or_default();
            count_waiting(cluster.as_ref(), &project, autoscalers, &mut rules).await;
            out.items.extend(rules.into_iter().map(|(_, rule)| rule));
        }
        Reading::NotInstalled(error) | Reading::Refused(error) => out.error = Some(error),
    }
    match horizontal {
        Ok(rules) => {
            for target in rules
                .into_iter()
                .filter_map(|h| Some(h.spec?.scale_target_ref))
            {
                if target
                    .api_version
                    .as_deref()
                    .is_some_and(|v| !v.starts_with("apps/"))
                {
                    continue;
                }
                if let Some(kind) = [WorkloadKind::Deployment, WorkloadKind::StatefulSet]
                    .into_iter()
                    .find(|kind| kind.as_str() == target.kind)
                {
                    out.horizontal.push(WorkloadRef {
                        kind,
                        name: target.name,
                    });
                }
            }
            out.horizontal.sort();
            out.horizontal.dedup();
        }
        Err(error) => out.errors.push(unread(
            list_of::<HorizontalPodAutoscaler>(Some(&project)),
            error,
        )),
    }
    out.items.sort_by(|a, b| a.workload.cmp(&b.workload));
    Ok(Json(out))
}

/// Sets the work that waits on each of `rules` that scales on a queue. It is absent when the person
/// may not read what it is counted from.
async fn count_waiting(
    cluster: &dyn Cluster,
    project: &str,
    autoscalers: &[HorizontalPodAutoscaler],
    rules: &mut [(ScaledObject, Rule)],
) {
    let scales = |kind| {
        rules
            .iter()
            .any(|(_, rule)| rule.queue && rule.workload.kind == kind)
    };
    let (deployments, stateful_sets) = (
        scales(WorkloadKind::Deployment),
        scales(WorkloadKind::StatefulSet),
    );
    if !deployments && !stateful_sets {
        return;
    }
    let (deployments, stateful_sets) = tokio::join!(
        listed::<Deployment>(cluster, project, deployments),
        listed::<StatefulSet>(cluster, project, stateful_sets),
    );
    // As the API server defaults it, when `spec` has none.
    let wanted = |replicas: Option<i32>| replicas.unwrap_or(1);
    let replicas: BTreeMap<WorkloadRef, (i32, i32)> = deployments
        .into_iter()
        .filter_map(|d| {
            let replicas = (wanted(d.spec?.replicas), d.status?.replicas.unwrap_or(0));
            Some((WorkloadKind::Deployment, d.metadata.name?, replicas))
        })
        .chain(stateful_sets.into_iter().filter_map(|s| {
            let replicas = (wanted(s.spec?.replicas), s.status?.replicas);
            Some((WorkloadKind::StatefulSet, s.metadata.name?, replicas))
        }))
        .map(|(kind, name, replicas)| (WorkloadRef { kind, name }, replicas))
        .collect();
    for (object, rule) in rules.iter_mut().filter(|(_, rule)| rule.queue) {
        let autoscaler = autoscalers.iter().find(|a| is_controlled_by(a, object));
        rule.waiting = autoscaler.zip(replicas.get(&rule.workload)).and_then(
            |(autoscaler, &(wanted, running))| keda::waiting(object, autoscaler, wanted, running),
        );
    }
}

/// The project's objects of kind `K` when they are `needed`; none when they could not be read.
async fn listed<K>(cluster: &dyn Cluster, project: &str, needed: bool) -> Vec<K>
where
    K: k8s_openapi::Resource + kube::Resource + DeserializeOwned,
{
    if !needed {
        return Vec::new();
    }
    let resource = ResourceRef::new(K::GROUP, K::VERSION, K::URL_PATH_SEGMENT, K::KIND);
    let objects = cluster.list_objects(&resource, Some(project)).await;
    objects
        .ok()
        .flatten()
        .iter()
        .flatten()
        .filter_map(|object| zeabur_modules::try_parsed(object).ok())
        .collect()
}

/// Whether KEDA wrote `autoscaler` for `object`.
fn is_controlled_by(autoscaler: &HorizontalPodAutoscaler, object: &ScaledObject) -> bool {
    zeabur_graph::controller_of(&autoscaler.metadata)
        .is_some_and(|owner| Some(&owner.uid) == object.metadata.uid.as_ref())
}
