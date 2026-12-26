//! Runtime alerts: what Falco flagged, from the policy reports falcosidekick writes (see
//! `zeabur_modules::falco`).
//!
//! `GET /projects/{p}/alerts` reads the project namespace's reports, `GET /cluster/alerts` the
//! cluster-wide reports, which hold the alerts without a namespace (a node's own processes).
//! Both read as the person. Alerts carry command lines and file paths, so the Falco component of
//! the catalogue lets a namespace's admins read its report (a ClusterRole aggregated to `admin`)
//! and nobody else unless an admin binds that role; `list policyreports.wgpolicyk8s.io` in the
//! namespace is the permission. The service of an alert's pod is told by the names of the
//! namespace's workloads, which are read only when there are alerts. A refusal is `state: refused`
//! with the rule in `unreadable`, an API that is not served is `state: not-installed`; neither is
//! an error.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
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

/// Names the service of each alert's pod, by the names of the workloads in `namespace`, or in every
/// one. A kind of workload that could not be read is added to `errors`.
pub(crate) async fn name_services(
    cluster: &dyn Cluster,
    namespace: Option<&str>,
    alerts: &mut RuntimeAlerts,
) -> Result<(), ApiError> {
    if alerts.items.iter().all(|alert| alert.pod.is_none()) {
        return Ok(());
    }
    let read = async |kind: WorkloadKind| {
        let (group, version) = kind.api_version().split_once('/').unwrap_or_default();
        let plural = format!("{}s", kind.segment());
        let resource = ResourceRef::new(group, version, &plural, kind.as_str());
        let listed = cluster.list_metadata(&resource, namespace).await;
        (kind, resource, listed)
    };
    let kinds = futures_util::future::join_all(WorkloadKind::ALL.map(read)).await;
    let mut workloads: BTreeMap<String, Vec<WorkloadRef>> = BTreeMap::new();
    for (kind, resource, listed) in kinds {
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
            // A Job of a CronJob: the service is the CronJob.
            let controlled = zeabur_graph::controller_of(&meta)
                .is_some_and(|owner| WorkloadKind::parse(&owner.kind).is_some());
            if let (false, Some(namespace), Some(name)) = (controlled, meta.namespace, meta.name) {
                let named = workloads.entry(namespace).or_default();
                named.push(WorkloadRef { kind, name });
            }
        }
    }
    for alert in &mut alerts.items {
        let named = alert.origin.namespace.as_ref();
        let named = named.and_then(|namespace| workloads.get(namespace));
        alert.workload = alert
            .pod
            .as_deref()
            .zip(named)
            .and_then(|(pod, named)| falco::workload_of(pod, named))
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
