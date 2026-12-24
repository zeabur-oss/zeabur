//! What is wrong ([`zeabur_gaps::problems`]) in one project or in the whole cluster.
//!
//! Each cause is told once, ranked, with the services, nodes and domains it reaches. Every page
//! that lists problems shows one of these two answers, so they agree on what is wrong and how bad
//! it is.
//!
//! The lists are their own read, not part of the polled project document: they need cluster-wide
//! lists (Deployments, `DaemonSets`, Nodes, `IngressClasses`) a document should not pay for every
//! few seconds. Each list the person may not read is named in `errors`, and the problems it would
//! have shown are missing; an empty list with no error means nothing is wrong.
//!
//! What only calls for maintenance, such as a Kubernetes version near its end of support, is not
//! here: nothing is broken by it.

use std::sync::Arc;

use axum::extract::State;
use futures_util::StreamExt as _;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Denied, Kind, Status};
use zeabur_gaps::Reach;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Node};
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_model::{AffectedNode, DiagnosisKind, DiagnosisSeverity, ListedProblem};

use crate::cluster::node_health::{NodeIssueGroup, NodeIssueKind, percent};
use crate::error::{ApiError, Problems, list_of, list_read};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::ProjectRead;

/// What is wrong, and what could not be checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProblemList {
    /// Each problem once: what stops a service first, then what reaches the most services.
    pub items: Vec<ListedProblem>,
    /// Reads that failed or were refused; the problems they would have shown are missing.
    pub errors: Vec<Status>,
    /// The projects that could not be read, or not all of them. Only in the cluster's list.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unchecked: Vec<String>,
}

/// How many projects are read at the same time.
pub(crate) const CONCURRENCY: usize = 8;

/// Kinds of a project that say nothing about a problem, so a person who may not list them misses
/// none.
const NEVER_A_PROBLEM: [&str; 5] = [
    "secrets",
    "configmaps",
    "horizontalpodautoscalers",
    "poddisruptionbudgets",
    "networkpolicies",
];

pub(crate) fn allowed<T>(
    result: Result<T, ClusterError>,
    request: Denied,
    unreadable: &mut Vec<Status>,
) -> Result<T, ApiError>
where
    T: Default,
{
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            let what = request.resource.clone();
            let refusal = error
                .into_unreadable(request)
                .map_err(|other| ApiError::from(other.into_problem(&what)))?;
            unreadable.push(refusal.into());
            Ok(T::default())
        }
    }
}

/// The cluster's components among the workloads the person may list, and whether that is all of
/// the Deployments.
pub(crate) async fn components(
    cluster: &dyn Cluster,
    unreadable: &mut Vec<Status>,
) -> Result<(Vec<zeabur_gaps::Component>, bool), ApiError> {
    let (deployments, daemon_sets) = futures_util::join!(
        cluster.list::<Deployment>(None),
        cluster.list::<DaemonSet>(None),
    );
    let refused = deployments.is_err();
    let deployments = allowed(deployments, list_of::<Deployment>(None), unreadable)?;
    let daemon_sets = allowed(daemon_sets, list_of::<DaemonSet>(None), unreadable)?;
    Ok((
        zeabur_gaps::components(&deployments, &daemon_sets),
        !refused,
    ))
}

/// What is wrong with the services of `projects`, and with the components and nodes under them,
/// as far as the person may list those.
async fn of_projects(
    cluster: &dyn Cluster,
    projects: &[Arc<ProjectRead>],
    unreadable: &mut Vec<Status>,
) -> Result<Vec<ListedProblem>, ApiError> {
    let mut unlisted = Vec::new();
    let (components, nodes) =
        futures_util::join!(components(cluster, unreadable), cluster.list::<Node>(None));
    let nodes = allowed(nodes, list_of::<Node>(None), &mut unlisted)?;
    let classes = crate::gaps::ingress_class_facts(cluster, &mut unlisted).await?;
    unreadable.extend(unlisted);
    let reach: Vec<Reach<'_>> = projects
        .iter()
        .map(|read| Reach {
            project: &read.document.project,
            snapshot: &read.snapshot,
        })
        .collect();
    let (components, _) = components?;
    Ok(zeabur_gaps::problems(
        &components,
        &zeabur_gaps::node_states(&nodes),
        &classes,
        &reach,
    ))
}

/// The refusals of `read` that may hide a problem.
fn hiding(read: &ProjectRead) -> impl Iterator<Item = &Status> {
    read.document.errors.iter().filter(|e| {
        e.details
            .as_ref()
            .is_none_or(|d| !NEVER_A_PROBLEM.contains(&d.kind.as_str()))
    })
}

/// What is wrong in this project: with its services, and with the parts of the cluster that
/// reach them. Services that fail the same way are one problem.
#[utoipa::path(get, path = "/api/v1/projects/{project}/problems", tag = "projects",
    operation_id = "listProjectProblems",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProblemList), Problems<403>))]
pub(crate) async fn project(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProblemList>, ApiError> {
    let read = state
        .project_reads
        .get(&cluster, &project, state.clock)
        .await?;
    let mut errors: Vec<Status> = hiding(&read).cloned().collect();
    let mut items = of_projects(cluster.as_ref(), &[read], &mut errors).await?;
    items.retain(|p| !p.services.is_empty());
    zeabur_gaps::rank(&mut items);
    Ok(Json(ProblemList {
        items,
        errors,
        unchecked: Vec::new(),
    }))
}

/// What is wrong in the whole cluster: with its components and nodes, and with the services of
/// every project the person may read.
#[utoipa::path(get, path = "/api/v1/cluster/problems", tag = "cluster",
    operation_id = "listClusterProblems",
    responses((status = 200, body = ProblemList), Problems<401>))]
pub(crate) async fn cluster(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ProblemList>, ApiError> {
    let mut errors = Vec::new();
    let namespaces = allowed(
        cluster.namespaces().await,
        list_read("", "namespaces", None),
        &mut errors,
    )?;
    let (reads, nodes) = futures_util::join!(
        read_projects(&state, &cluster, namespaces),
        crate::cluster::node_list(&state, cluster.as_ref()),
    );
    let Reads { read, unchecked } = reads;
    let mut items = of_projects(cluster.as_ref(), &read, &mut errors).await?;
    match nodes {
        Ok(nodes) => {
            items.extend(nodes.attention.iter().filter_map(on_nodes));
            // How full a node is stays unknown without them. Not installed, they have nothing to
            // say.
            errors.extend(
                [nodes.usage_error, nodes.disk_error]
                    .into_iter()
                    .flatten()
                    .filter(|error| !error.is_not_found()),
            );
        }
        // `of_projects` already named the refusal to list nodes.
        Err(error) if error.0.kind == Kind::Forbidden => {}
        Err(error) => errors.push(error.0.to_status()),
    }
    zeabur_gaps::rank(&mut items);
    Ok(Json(ProblemList {
        items,
        errors,
        unchecked,
    }))
}

pub(crate) struct Reads {
    pub(crate) read: Vec<Arc<ProjectRead>>,
    /// The projects not read, or not all of them.
    unchecked: Vec<String>,
}

/// Reads every project among `namespaces`. One the person has no right to is left out.
pub(crate) async fn read_projects(
    state: &AppState,
    cluster: &Arc<dyn Cluster>,
    namespaces: Vec<Namespace>,
) -> Reads {
    let names = namespaces
        .into_iter()
        .filter(|n| {
            n.metadata
                .labels
                .as_ref()
                .is_some_and(|labels| labels.contains_key(LABEL_PROJECT))
        })
        .filter_map(|n| n.metadata.name);
    let answers: Vec<(String, Result<Arc<ProjectRead>, ApiError>)> =
        futures_util::stream::iter(names)
            .map(|name| async move {
                let read = state.project_reads.get(cluster, &name, state.clock).await;
                (name, read)
            })
            .buffered(CONCURRENCY)
            .collect()
            .await;
    let mut out = Reads {
        read: Vec::new(),
        unchecked: Vec::new(),
    };
    for (name, answer) in answers {
        match answer {
            Ok(read) => {
                if hiding(&read).next().is_some() {
                    out.unchecked.push(name);
                }
                out.read.push(read);
            }
            Err(error) if error.0.kind == Kind::Forbidden => {}
            Err(_) => out.unchecked.push(name),
        }
    }
    out
}

/// The problem `group` is, when it takes services down or is about to: the worst thing wrong with
/// its nodes, and in `also` what else is, so one server is one problem. A node that is not ready is
/// told with the services on it, by [`zeabur_gaps::problems`].
fn on_nodes(group: &NodeIssueGroup) -> Option<ListedProblem> {
    let (kind, name) = match group.kind {
        NodeIssueKind::MemoryPressure => (DiagnosisKind::NodeMemoryPressure, "nodeMemoryPressure"),
        NodeIssueKind::DiskPressure => (DiagnosisKind::NodeDiskPressure, "nodeDiskPressure"),
        NodeIssueKind::NetworkUnavailable => (
            DiagnosisKind::NodeNetworkUnavailable,
            "nodeNetworkUnavailable",
        ),
        NodeIssueKind::MemoryFull => (DiagnosisKind::NodeMemoryFull, "nodeMemoryFull"),
        NodeIssueKind::DiskFull => (DiagnosisKind::NodeDiskFull, "nodeDiskFull"),
        NodeIssueKind::PidPressure => (DiagnosisKind::NodePidPressure, "nodePidPressure"),
        NodeIssueKind::NotReady
        | NodeIssueKind::Cordoned
        | NodeIssueKind::Draining
        | NodeIssueKind::Maintenance
        | NodeIssueKind::ReservedMemory
        | NodeIssueKind::ReservedCpu => return None,
    };
    let nodes = group
        .nodes
        .iter()
        .map(|at| AffectedNode {
            name: at.node.clone(),
            percent: at
                .issues
                .iter()
                .find(|issue| issue.kind == group.kind)
                .and_then(|issue| issue.share)
                .map(percent),
            since: None,
        })
        .collect();
    let mut problem = zeabur_gaps::node_problem(
        kind,
        name,
        DiagnosisSeverity::of(group.health),
        nodes,
        Vec::new(),
    )?;
    // Two groups can have the same worst thing wrong, never the same node.
    let node = group.nodes.iter().map(|at| at.node.as_str()).min()?;
    problem.id = format!("{}/{node}", problem.id);
    problem.also = group.says.iter().skip(1).cloned().collect();
    Some(problem)
}

#[cfg(test)]
mod tests {
    use zeabur_core::message::Message;
    use zeabur_model::Health;

    use super::*;
    use crate::cluster::node_health::{NodeIssue, NodeIssuesAt};

    #[test]
    fn each_nodes_percentage_is_of_the_problem_and_not_of_its_own_worst_issue() {
        let issue = |kind, health, share| NodeIssue {
            kind,
            health,
            share: Some(share),
        };
        let memory = |health, share| issue(NodeIssueKind::MemoryFull, health, share);
        let disk = |health, share| issue(NodeIssueKind::DiskFull, health, share);
        let group = NodeIssueGroup {
            kind: NodeIssueKind::MemoryFull,
            health: Health::Fail,
            problem: true,
            says: vec![Message::new("nodeIssue.memoryFull")],
            nodes: vec![
                NodeIssuesAt {
                    node: "vps-1".to_owned(),
                    issues: vec![memory(Health::Fail, 0.95), disk(Health::Warn, 0.85)],
                },
                NodeIssuesAt {
                    node: "vps-2".to_owned(),
                    issues: vec![disk(Health::Fail, 0.99), memory(Health::Warn, 0.94)],
                },
            ],
        };
        let shares: Vec<_> = on_nodes(&group)
            .unwrap()
            .nodes
            .into_iter()
            .map(|n| (n.name, n.percent))
            .collect();
        assert_eq!(
            shares,
            [
                ("vps-1".to_owned(), Some(95)),
                ("vps-2".to_owned(), Some(94))
            ]
        );
    }
}
