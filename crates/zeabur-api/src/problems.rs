//! What is wrong ([`zeabur_gaps::problems`]) in one project or in the whole cluster.
//!
//! Each cause is told once, ranked, with the services, nodes and domains it reaches. Every page
//! that lists problems shows one of these two answers, so they agree on what is wrong and how bad
//! it is.
//!
//! The lists are their own read, not part of the polled project document: they need cluster-wide
//! lists (Deployments, `DaemonSets`, Nodes, `IngressClasses`), the certificates of each project and
//! a lookup of each domain, which a document should not pay for every few seconds. Each list the
//! person may not read is named in `errors`, and the problems it would have shown are missing; an
//! empty list with no error means nothing is wrong.
//!
//! What only calls for maintenance, such as a Kubernetes version near its end of support, is not
//! here: nothing is broken by it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::State;
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Denied, Kind, Status, StatusDetails};
use zeabur_gaps::{Component, Reach, Resolved};
use zeabur_kube::k8s_openapi::Metadata;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Node};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_model::{
    AffectedNode, Diagnosis, DiagnosisKind, DiagnosisSeverity, DnsRecord, ListedProblem, Service,
};

use crate::cluster::node_health::{NodeIssueGroup, NodeIssueKind, percent};
use crate::error::{ApiError, Problems, list_of, list_read};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::ProjectRead;
use crate::services::trace::{self, Entrances, Issued};
use crate::views::ProjectExtensions;

/// What is wrong, and what could not be checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProblemList {
    /// Each problem once: what stops a service first, then what reaches the most services.
    pub items: Vec<ListedProblem>,
    /// Reads that failed or were refused; the problems they would have shown are missing.
    pub errors: Vec<Status>,
    /// The projects that were not checked in full: a read of them failed or was refused, or the
    /// lookup of a domain did not answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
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
) -> Result<(Vec<Component>, bool), ApiError> {
    let (deployments, daemon_sets) = futures_util::join!(
        cluster.list_all_reduced(|d: Deployment| Component::of_deployment(&d)),
        cluster.list_all_reduced(|d: DaemonSet| Component::of_daemon_set(&d)),
    );
    let refused = deployments.is_err();
    let deployments = allowed(deployments, list_of::<Deployment>(None), unreadable)?;
    let daemon_sets = allowed(daemon_sets, list_of::<DaemonSet>(None), unreadable)?;
    let found = deployments.into_iter().chain(daemon_sets);
    Ok((found.flatten().collect(), !refused))
}

/// What keeps the addresses of one project's services from working.
#[derive(Default)]
struct Addresses {
    /// By the service's id.
    found: BTreeMap<String, Vec<Diagnosis>>,
    /// The certificates that could not be read.
    errors: Vec<Status>,
    /// The lookup of a domain did not answer.
    unanswered: bool,
}

/// Checks the addresses of every service in `projects` the way its own page does. The domains of
/// all of them are looked up together.
async fn addresses(
    state: &AppState,
    cluster: &dyn Cluster,
    projects: &[Arc<ProjectRead>],
    entrances: &Entrances,
) -> Vec<Addresses> {
    let issued: Vec<(Issued, Vec<Status>)> = futures_util::stream::iter(projects.iter().cloned())
        .map(|read| async move {
            // Only an Ingress asks for a certificate.
            if read.snapshot.ingresses.is_empty() {
                return (Issued::NotInstalled, Vec::new());
            }
            let mut errors = Vec::new();
            let project = &read.document.project.namespace;
            let issued = Issued::read(cluster, project, &mut errors).await;
            let issued = issued.unwrap_or_else(|error| {
                errors.push(error.0.to_status());
                Issued::Refused
            });
            (issued, errors)
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    let none = BTreeMap::new();
    let names: Vec<BTreeSet<String>> = projects
        .iter()
        .zip(&issued)
        .map(|(read, (issued, _))| {
            let input = trace::input(read, entrances, issued, &none);
            listed(read)
                .flat_map(|service| zeabur_gaps::names_to_resolve(&input, service))
                .collect()
        })
        .collect();
    let every: BTreeSet<String> = names.iter().flatten().cloned().collect();
    let records: Vec<DnsRecord> = projects
        .iter()
        .flat_map(|read| zeabur_gaps::ingress_records(&read.snapshot, &entrances.records))
        .collect();
    let resolved = crate::resolve::all(
        state.resolver.as_ref(),
        every.into_iter().collect(),
        &records,
    )
    .await;
    projects
        .iter()
        .zip(issued)
        .zip(names)
        .map(|((read, (issued, errors)), names)| {
            let input = trace::input(read, entrances, &issued, &resolved);
            let found = listed(read)
                .map(|service| {
                    let traces = zeabur_gaps::trace(&input, service);
                    let found = zeabur_gaps::trace_diagnoses(&traces, service);
                    (service.id.clone(), found)
                })
                .filter(|(_, found)| !found.is_empty())
                .collect();
            Addresses {
                found,
                errors,
                unanswered: names
                    .iter()
                    .any(|name| matches!(resolved.get(name), Some(Resolved::Unknown))),
            }
        })
        .collect()
}

/// The services of `read` whose problems are listed.
fn listed(read: &ProjectRead) -> impl Iterator<Item = &Service> {
    let services = read.document.project.services.iter();
    services.filter(|service| zeabur_gaps::has_problems(service))
}

/// What is wrong with the services of `projects` and their addresses, and with the components and
/// nodes under them, as far as the person may list those. The second answer says for each project
/// what of its addresses was not checked.
async fn of_projects(
    state: &AppState,
    cluster: &dyn Cluster,
    projects: &[Arc<ProjectRead>],
    unreadable: &mut Vec<Status>,
) -> Result<(Vec<ListedProblem>, Vec<Addresses>), ApiError> {
    let mut unlisted = Vec::new();
    let (components, nodes) =
        futures_util::join!(components(cluster, unreadable), cluster.list::<Node>(None));
    let nodes = allowed(nodes, list_of::<Node>(None), &mut unlisted)?;
    let refused = unlisted.len();
    let classes = crate::gaps::ingress_class_facts(cluster, &mut unlisted).await?;
    let all_classes = unlisted.len() == refused;
    let (components, all_components) = components?;
    let (public, unread) = crate::settings::public_addresses::read(cluster, &state.settings).await;
    unlisted.extend(unread);
    unreadable.extend(unlisted);
    let entrances = Entrances {
        classes: all_classes.then(|| classes.clone()),
        components: all_components.then(|| components.clone()),
        records: public.records,
    };
    let addresses = addresses(state, cluster, projects, &entrances).await;
    let reach: Vec<Reach<'_>> = projects
        .iter()
        .zip(&addresses)
        .map(|(read, addresses)| Reach {
            project: &read.document.project,
            snapshot: &read.snapshot,
            addresses: &addresses.found,
        })
        .collect();
    let found = zeabur_gaps::problems(
        &components,
        &zeabur_gaps::node_states(&nodes),
        &classes,
        &reach,
    );
    Ok((found, addresses))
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
    let (mut items, addresses) =
        of_projects(&state, cluster.as_ref(), &[read], &mut errors).await?;
    items.retain(|p| !p.services.is_empty());
    zeabur_gaps::rank(&mut items);
    let unanswered = addresses.iter().any(|a| a.unanswered);
    errors.extend(addresses.into_iter().flat_map(|a| a.errors));
    Ok(Json(ProblemList {
        items,
        errors,
        unchecked: unanswered.then_some(project).into_iter().collect(),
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
        cluster.list::<Namespace>(None).await,
        list_read("", "namespaces", None),
        &mut errors,
    )?;
    let (reads, nodes) = futures_util::join!(
        read_projects(&state, &cluster, namespaces),
        crate::cluster::node_list(&state, cluster.as_ref()),
    );
    let Reads {
        read,
        mut unchecked,
        ..
    } = reads;
    let (mut items, addresses) = of_projects(&state, cluster.as_ref(), &read, &mut errors).await?;
    for (read, addresses) in read.iter().zip(addresses) {
        let name = &read.document.project.namespace;
        if (addresses.unanswered || !addresses.errors.is_empty()) && !unchecked.contains(name) {
            unchecked.push(name.clone());
        }
    }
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
    /// Why the projects that are not in `read` were not read.
    pub(crate) errors: Vec<Status>,
}

fn without_managers<K: Metadata<Ty = ObjectMeta>>(objects: &mut [K]) {
    for object in objects {
        object.metadata_mut().managed_fields = None;
    }
}

/// `read` without what nobody reads of many projects at once. A read that another request also
/// waits for stays whole.
fn reduced(read: Arc<ProjectRead>) -> Arc<ProjectRead> {
    let mut read = match Arc::try_unwrap(read) {
        Ok(read) => read,
        Err(shared) => return shared,
    };
    let snapshot = &mut read.snapshot;
    snapshot.replica_sets = Vec::new();
    snapshot.config_maps = Vec::new();
    snapshot.persistent_volume_claims = Vec::new();
    snapshot.others = Vec::new();
    snapshot.declared = Vec::new();
    snapshot.owners = Vec::new();
    without_managers(&mut snapshot.deployments);
    without_managers(&mut snapshot.stateful_sets);
    without_managers(&mut snapshot.daemon_sets);
    without_managers(&mut snapshot.jobs);
    without_managers(&mut snapshot.cron_jobs);
    without_managers(&mut snapshot.services);
    without_managers(&mut snapshot.ingresses);
    without_managers(&mut snapshot.secrets);
    read.events = Vec::new();
    read.document.extensions = ProjectExtensions::default();
    Arc::new(read)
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
                (name, read.map(reduced))
            })
            .buffered(CONCURRENCY)
            .collect()
            .await;
    let mut out = Reads {
        read: Vec::new(),
        unchecked: Vec::new(),
        errors: Vec::new(),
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
            Err(error) => {
                out.errors
                    .push(error.0.to_status().with_details(StatusDetails {
                        kind: "namespaces".to_owned(),
                        name: name.clone(),
                        ..StatusDetails::default()
                    }));
                out.unchecked.push(name);
            }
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
