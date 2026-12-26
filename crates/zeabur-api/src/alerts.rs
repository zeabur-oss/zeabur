//! Runtime alerts: what Falco flagged, from the policy reports falcosidekick writes (see
//! `zeabur_modules::falco`).
//!
//! `GET /projects/{p}/alerts` reads the project namespace's reports, `GET /cluster/alerts` the
//! cluster-wide reports, which hold the alerts without a namespace (a node's own processes).
//! Both read as the person. Alerts carry command lines and file paths, so the Falco component of
//! the catalogue lets a namespace's admins read its report (a ClusterRole aggregated to `admin`)
//! and nobody else unless an admin binds that role; `list policyreports.wgpolicyk8s.io` in the
//! namespace is the permission. The service of an alert's pod is told by the pod's controller, and
//! by the pod's name once it is gone; the metadata for both is read only when there are alerts. A
//! refusal is `state: refused` with the rule in `unreadable`, an API that is not served is `state:
//! not-installed`; neither is an error.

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
use zeabur_modules::falco::{self, Alert};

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

/// The services of a namespace, to tell whose a pod is.
#[derive(Default)]
struct Services {
    workloads: Vec<WorkloadRef>,
    /// The `CronJob` of each Job it made.
    runs: BTreeMap<WorkloadRef, WorkloadRef>,
    /// The controller of each pod that is there; `None` for a pod without one.
    pods: BTreeMap<String, Option<WorkloadRef>>,
}

impl Services {
    fn add(&mut self, kind: WorkloadKind, name: String, controller: Option<WorkloadRef>) {
        let workload = WorkloadRef { kind, name };
        if let Some(controller) = controller {
            self.runs.insert(workload.clone(), controller);
        }
        self.workloads.push(workload);
    }

    /// The service of `pod`: by its controller, or by its name when it is gone.
    fn of(&self, pod: &str) -> Option<WorkloadRef> {
        let made_by = match self.pods.get(pod) {
            Some(controller) => controller
                .as_ref()
                .filter(|controller| self.workloads.contains(controller))?,
            None => falco::workload_of(pod, &self.workloads)?,
        };
        Some(self.runs.get(made_by).unwrap_or(made_by).clone())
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
    let read = async |kind: Option<WorkloadKind>| {
        let resource = kind.map_or_else(
            || ResourceRef::new("", "v1", "pods", "Pod"),
            |kind| {
                let (group, version) = kind.api_version().split_once('/').unwrap_or_default();
                let plural = format!("{}s", kind.segment());
                ResourceRef::new(group, version, &plural, kind.as_str())
            },
        );
        let listed = cluster.list_metadata(&resource, namespace).await;
        (kind, resource, listed)
    };
    let kinds = std::iter::once(None).chain(WorkloadKind::ALL.map(Some));
    let mut services: BTreeMap<String, Services> = BTreeMap::new();
    for (kind, resource, listed) in futures_util::future::join_all(kinds.map(read)).await {
        let found = match listed {
            Ok(found) => found.unwrap_or_default(),
            Err(error) => {
                let refused = error
                    .into_unreadable(resource.listed_in(namespace))
                    .map_err(|e| ApiError::from(e.into_problem("services")))?;
                alerts.errors.push(refused.into());
                continue;
            }
        };
        for meta in found {
            let controller = controller(&meta);
            if let (Some(namespace), Some(name)) = (meta.namespace, meta.name) {
                let known = services.entry(namespace).or_default();
                match kind {
                    Some(kind) => known.add(kind, name, controller),
                    None => {
                        known.pods.insert(name, controller);
                    }
                }
            }
        }
    }
    for alert in &mut alerts.items {
        let known = alert.origin.namespace.as_ref();
        let known = known.and_then(|namespace| services.get(namespace));
        alert.workload = known
            .zip(alert.pod.as_deref())
            .and_then(|(known, pod)| known.of(pod));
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
