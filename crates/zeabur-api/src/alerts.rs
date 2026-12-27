//! Runtime alerts: what Falco flagged, from the policy reports falcosidekick writes (see
//! `zeabur_modules::falco`).
//!
//! `GET /projects/{p}/alerts` reads the project namespace's reports, `GET /cluster/alerts` the
//! cluster-wide reports, which hold the alerts without a namespace (a node's own processes).
//! Both read as the person. Alerts carry command lines and file paths, so the Falco component of
//! the catalogue lets a namespace's admins read its report (a ClusterRole aggregated to `admin`)
//! and nobody else unless an admin binds that role; `list policyreports.wgpolicyk8s.io` in the
//! namespace is the permission. The service of an alert's pod is told by the pod's controller, and
//! by the pod's name once it is gone, which starts with the name of its ReplicaSet, Job or other
//! maker. The metadata is read only when there are alerts, and that of the ReplicaSets only when a
//! pod is gone. A refusal is `state: refused` with the rule in `unreadable`, an API that is not
//! served is `state: not-installed`; neither is an error.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ResourceRef};
use zeabur_model::{WorkloadKind, WorkloadRef};
use zeabur_modules::Reading;
use zeabur_modules::falco::{self, Alert, Maker, MakerKind};
use zeabur_modules::trivy_operator::REPLICA_SETS;

use crate::AppState;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// Falco's recent alerts in one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeAlerts {
    /// Why the reports could not be read: `404 NotFound` when Falco's reports are not served, the
    /// refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Newest first, each once. A report keeps its newest alerts only (100 when Zeabur Catalog
    /// installs Falco), so older ones may be gone.
    pub items: Vec<Alert>,
    /// The report holds as many alerts as it keeps, so older ones can be gone.
    pub full: bool,
    /// What could not be read: a refusal, or a report that does not read as its kind, so its
    /// alerts are not known.
    pub errors: Vec<Status>,
}

#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
pub(crate) async fn read(
    cluster: &dyn Cluster,
    what: &zeabur_modules::Read,
    namespace: Option<&str>,
    alerts: fn(&[zeabur_kube::DynamicObject]) -> falco::Alerts,
    now: Timestamp,
) -> Result<RuntimeAlerts, ApiError> {
    let reading = crate::cluster::modules::read_in(cluster, what, namespace)
        .await
        .map_err(|e| ApiError::from(e.into_problem("runtime alerts")))?;
    Ok(match reading {
        Reading::Objects(objects) => {
            let mut found = alerts(&objects);
            found.items.iter_mut().for_each(|alert| alert.judge(now));
            RuntimeAlerts {
                error: None,
                items: found.items,
                full: found.full,
                errors: found.errors,
            }
        }
        Reading::NotInstalled(absent) => RuntimeAlerts {
            error: Some(absent),
            items: Vec::new(),
            full: false,
            errors: Vec::new(),
        },
        Reading::Refused(refusal) => RuntimeAlerts {
            error: Some(refusal.clone()),
            items: Vec::new(),
            full: false,
            errors: vec![refusal],
        },
    })
}

/// What makes pods in a namespace, to tell whose a pod is.
#[derive(Default)]
struct Services {
    makers: Vec<Maker>,
    /// The controller of each pod that is there; `None` for a pod without one.
    pods: BTreeMap<String, Option<WorkloadRef>>,
}

impl Services {
    /// The service of `pod`: by its controller, or by its name when it is gone.
    fn of(&self, pod: &str) -> Option<&WorkloadRef> {
        let Some(controller) = self.pods.get(pod) else {
            return falco::service_of(pod, &self.makers);
        };
        let controller = controller.as_ref()?;
        self.makers
            .iter()
            .find(|maker| {
                maker.kind == MakerKind::Workload(controller.kind) && maker.name == controller.name
            })
            .map(|maker| &maker.service)
    }
}

/// The workload that controls the object of `meta`. A `ReplicaSet` stands for its Deployment, whose
/// name it has before the hash of the pod template [deployment].
///
/// [deployment]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#pod-template-hash-label
fn controller(meta: &ObjectMeta) -> Option<WorkloadRef> {
    let owner = zeabur_graph::controller_of(meta)?;
    if owner.kind == "ReplicaSet" {
        let hash = meta.labels.as_ref()?.get("pod-template-hash")?;
        let name = owner.name.strip_suffix(hash)?.strip_suffix('-')?.to_owned();
        let kind = WorkloadKind::Deployment;
        return Some(WorkloadRef { kind, name });
    }
    Some(WorkloadRef {
        kind: WorkloadKind::parse(&owner.kind)?,
        name: owner.name.clone(),
    })
}

/// The metadata of the objects of each of `resources`, in `namespace` or in every one. One that
/// could not be read is added to `errors`.
async fn listed<K>(
    cluster: &dyn Cluster,
    namespace: Option<&str>,
    resources: impl IntoIterator<Item = (K, ResourceRef)>,
    errors: &mut Vec<Status>,
) -> Result<Vec<(K, Vec<ObjectMeta>)>, ApiError> {
    let read = async |(key, resource): (K, ResourceRef)| {
        let listed = cluster.list_metadata(&resource, namespace).await;
        (key, resource, listed)
    };
    let mut out = Vec::new();
    for (key, resource, listed) in
        futures_util::future::join_all(resources.into_iter().map(read)).await
    {
        match listed {
            Ok(found) => out.push((key, found.unwrap_or_default())),
            Err(error) => {
                let refused = error
                    .into_unreadable(resource.listed_in(namespace))
                    .map_err(|e| ApiError::from(e.into_problem("services")))?;
                errors.push(refused.into());
            }
        }
    }
    Ok(out)
}

/// Names the service of each alert's pod, in `namespace` or in every one. A kind that could not be
/// read is added to `errors`.
pub(crate) async fn name_services(
    cluster: &dyn Cluster,
    namespace: Option<&str>,
    alerts: &mut RuntimeAlerts,
) -> Result<(), ApiError> {
    if alerts.items.iter().all(|alert| alert.pod.is_none()) {
        return Ok(());
    }
    let workloads = WorkloadKind::ALL.map(|kind| {
        let (group, version) = kind.api_version().split_once('/').unwrap_or_default();
        let plural = format!("{}s", kind.segment());
        let resource = ResourceRef::new(group, version, &plural, kind.as_str());
        (Some(kind), resource)
    });
    let pods = (None, ResourceRef::new("", "v1", "pods", "Pod"));
    let kinds = std::iter::once(pods).chain(workloads);
    let mut services: BTreeMap<String, Services> = BTreeMap::new();
    for (kind, found) in listed(cluster, namespace, kinds, &mut alerts.errors).await? {
        for meta in found {
            let controller = controller(&meta);
            let (Some(namespace), Some(name)) = (meta.namespace, meta.name) else {
                continue;
            };
            let known = services.entry(namespace).or_default();
            if let Some(kind) = kind {
                known.makers.push(Maker {
                    kind: MakerKind::Workload(kind),
                    service: controller.unwrap_or_else(|| WorkloadRef {
                        kind,
                        name: name.clone(),
                    }),
                    name,
                });
            } else {
                known.pods.insert(name, controller);
            }
        }
    }

    // A pod that is gone has the name of its ReplicaSet, which is there for longer.
    let gone = alerts.items.iter().any(|alert| {
        let known = alert.origin.namespace.as_ref();
        let known = known.and_then(|namespace| services.get(namespace));
        alert
            .pod
            .as_ref()
            .is_some_and(|pod| known.is_some_and(|known| !known.pods.contains_key(pod)))
    });
    let replica_sets = gone.then(|| ((), REPLICA_SETS.resource()));
    for ((), found) in listed(cluster, namespace, replica_sets, &mut alerts.errors).await? {
        for meta in found {
            let service = controller(&meta);
            if let (Some(namespace), Some(name), Some(service)) =
                (meta.namespace, meta.name, service)
            {
                services.entry(namespace).or_default().makers.push(Maker {
                    kind: MakerKind::ReplicaSet,
                    name,
                    service,
                });
            }
        }
    }

    for alert in &mut alerts.items {
        let known = alert.origin.namespace.as_ref();
        let known = known.and_then(|namespace| services.get(namespace));
        alert.workload = known
            .zip(alert.pod.as_deref())
            .and_then(|(known, pod)| known.of(pod))
            .cloned();
    }
    Ok(())
}

/// Falco's recent alerts about a project's pods, newest first, read as the person.
#[utoipa::path(get, path = "/api/v1/projects/{project}/alerts", tag = "projects",
    operation_id = "getProjectAlerts",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = RuntimeAlerts), Problems<401>))]
pub(crate) async fn project(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<RuntimeAlerts>, ApiError> {
    let cluster = cluster.as_ref();
    let namespace = Some(project.as_str());
    let mut alerts = read(
        cluster,
        &falco::POLICY_REPORTS,
        namespace,
        falco::alerts,
        (state.clock)(),
    )
    .await?;
    name_services(cluster, namespace, &mut alerts).await?;
    Ok(Json(alerts))
}

/// Falco's recent alerts that concern no namespace (a node's own processes), newest first, read
/// as the person.
#[utoipa::path(get, path = "/api/v1/cluster/alerts", tag = "cluster",
    operation_id = "getClusterAlerts",
    responses((status = 200, body = RuntimeAlerts), Problems<401>))]
pub(crate) async fn cluster(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<RuntimeAlerts>, ApiError> {
    read(
        cluster.as_ref(),
        &falco::CLUSTER_POLICY_REPORTS,
        None,
        falco::cluster_alerts,
        (state.clock)(),
    )
    .await
    .map(Json)
}
