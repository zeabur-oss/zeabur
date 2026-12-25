//! Runtime alerts: what Falco flagged, from the policy reports falcosidekick writes (see
//! `zeabur_modules::falco`).
//!
//! `GET /projects/{p}/alerts` reads the project namespace's reports, `GET /cluster/alerts` the
//! cluster-wide reports, which hold the alerts without a namespace (a node's own processes).
//! Both read as the person. Alerts carry command lines and file paths, so the Falco component of
//! the catalogue lets a namespace's admins read its report (a ClusterRole aggregated to `admin`)
//! and nobody else unless an admin binds that role; `list policyreports.wgpolicyk8s.io` in the
//! namespace is the permission. A refusal is `state: refused` with the rule in `unreadable`, an
//! API that is not served is `state: not-installed`; neither is an error.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::Cluster;
use zeabur_modules::Reading;
use zeabur_modules::falco::{self, Alert};
use zeabur_timeline::workload_of_pod;

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::timeline::history;

/// Falco's recent alerts in one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeAlerts {
    /// Why the reports could not be read: `404 NotFound` when Falco's reports are not served, the
    /// refusal when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Newest first. A report keeps its newest alerts only (100 when Zeabur Catalog installs
    /// Falco), so older ones may be gone.
    pub items: Vec<Alert>,
    /// What could not be read: a refusal, or a report that does not read as its kind, so its
    /// alerts are not known.
    pub errors: Vec<Status>,
}

#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
async fn read(
    cluster: &dyn Cluster,
    what: &zeabur_modules::Read,
    namespace: Option<&str>,
    alerts: fn(&[zeabur_kube::DynamicObject]) -> falco::Alerts,
) -> Result<RuntimeAlerts, ApiError> {
    let reading = crate::cluster::modules::read_in(cluster, what, namespace)
        .await
        .map_err(|e| ApiError::from(e.into_problem("runtime alerts")))?;
    Ok(match reading {
        Reading::Objects(objects) => {
            let found = alerts(&objects);
            RuntimeAlerts {
                error: None,
                items: found.items,
                errors: found.errors,
            }
        }
        Reading::NotInstalled(absent) => RuntimeAlerts {
            error: Some(absent),
            items: Vec::new(),
            errors: Vec::new(),
        },
        Reading::Refused(refusal) => RuntimeAlerts {
            error: Some(refusal.clone()),
            items: Vec::new(),
            errors: vec![refusal],
        },
    })
}

/// Falco's recent alerts about a project's pods, newest first, each with its service, read as the
/// person.
#[utoipa::path(get, path = "/api/v1/projects/{project}/alerts", tag = "projects",
    operation_id = "getProjectAlerts",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = RuntimeAlerts), Problems<401>))]
pub(crate) async fn project(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<RuntimeAlerts>, ApiError> {
    let mut found = read(
        cluster.as_ref(),
        &falco::POLICY_REPORTS,
        Some(&project),
        falco::alerts,
    )
    .await?;
    if found.items.iter().any(|alert| alert.pod.is_some()) {
        let read = state
            .project_reads
            .get(&cluster, &project, state.clock)
            .await?;
        // `errors` is about the alerts. Without the releases only the service of a pod that is
        // gone stays unknown.
        let history = history(cluster.as_ref(), &project, &mut Vec::new()).await?;
        for alert in &mut found.items {
            if let Some(pod) = &alert.pod {
                alert.service = workload_of_pod(&read.snapshot, &history, pod)?;
            }
        }
    }
    Ok(Json(found))
}

/// Falco's recent alerts that concern no namespace (a node's own processes), newest first, read
/// as the person.
#[utoipa::path(get, path = "/api/v1/cluster/alerts", tag = "cluster",
    operation_id = "getClusterAlerts",
    responses((status = 200, body = RuntimeAlerts), Problems<401>))]
pub(crate) async fn cluster(Person(cluster): Person) -> Result<Json<RuntimeAlerts>, ApiError> {
    read(
        cluster.as_ref(),
        &falco::CLUSTER_POLICY_REPORTS,
        None,
        falco::cluster_alerts,
    )
    .await
    .map(Json)
}
