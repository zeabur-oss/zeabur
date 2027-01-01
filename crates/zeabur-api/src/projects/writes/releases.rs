//! What a plan reads before it rolls a service back: its releases.

use std::collections::BTreeMap;

use zeabur_graph::Workload;
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_model::WorkloadRef;
use zeabur_plan::{Change, PlanRequest, Release};

use crate::error::{ApiError, read_problem};
use crate::timeline::read_history;

/// The releases of the workloads `request` rolls back.
pub(super) async fn releases_to_roll_back(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    snapshot: &zeabur_graph::Snapshot,
) -> Result<BTreeMap<WorkloadRef, Vec<Release>>, ApiError> {
    let wanted: Vec<&WorkloadRef> = request
        .changes
        .iter()
        .filter_map(|c| {
            if let Change::Rollback { workload, .. } = c {
                Some(workload)
            } else {
                None
            }
        })
        .collect();
    let mut out = BTreeMap::new();
    for workload in wanted {
        if let Some(found) = zeabur_graph::workloads(snapshot)
            .into_iter()
            .find(|w| w.kind() == workload.kind && w.name() == workload.name)
        {
            let releases = releases_of(cluster, project, found, &snapshot.pods).await?;
            out.insert(workload.clone(), releases);
        }
    }
    Ok(out)
}

/// The releases of `workload`, newest first; refused when the person may not read them.
pub(crate) async fn releases_of(
    cluster: &dyn Cluster,
    project: &str,
    workload: Workload<'_>,
    pods: &[Pod],
) -> Result<Vec<Release>, ApiError> {
    let history = read_history(cluster, project, workload)
        .await
        .map_err(|unread| {
            let (error, kind) = *unread;
            let what = format!("the {}s", kind.kind);
            read_problem(error, &what, kind.listed_in(Some(project)))
        })?;
    Ok(history.of(workload, pods)?)
}
