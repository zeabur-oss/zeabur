//! What is wrong ([`zeabur_gaps::Causes`], [`zeabur_gaps::service_problems`]) in one project or in
//! the whole cluster.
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

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::State;
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use utoipa::ToSchema;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Denied, Kind, Status, StatusDetails};
use zeabur_gaps::{
    Causes, Component, Explained, IngressClassFact, NodeState, Resolved, Unresolved,
};
use zeabur_kube::k8s_openapi::Metadata;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Node};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_model::{
    AffectedNode, DiagnosisKind, DiagnosisSeverity, DnsRecord, ListedProblem, Service,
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

/// The cluster around the projects, as far as the person may list it.
struct Surroundings {
    components: Vec<Component>,
    nodes: Vec<NodeState>,
    classes: Vec<IngressClassFact>,
    entrances: Entrances,
}

impl Surroundings {
    async fn read(
        state: &AppState,
        cluster: &dyn Cluster,
        unreadable: &mut Vec<Status>,
    ) -> Result<Self, ApiError> {
        let mut unlisted = Vec::new();
        let (components, nodes) =
            futures_util::join!(components(cluster, unreadable), cluster.list::<Node>(None));
        let nodes = allowed(nodes, list_of::<Node>(None), &mut unlisted)?;
        let refused = unlisted.len();
        let classes = crate::gaps::ingress_class_facts(cluster, &mut unlisted).await?;
        let all_classes = unlisted.len() == refused;
        let (components, all_components) = components?;
        let (public, unread) =
            crate::settings::public_addresses::read(cluster, &state.settings).await;
        unlisted.extend(unread);
        unreadable.extend(unlisted);
        Ok(Self {
            entrances: Entrances {
                classes: all_classes.then(|| classes.clone()),
                components: all_components.then(|| components.clone()),
                records: public.records,
            },
            nodes: zeabur_gaps::node_states(&nodes),
            components,
            classes,
        })
    }

    fn causes(&self) -> Causes<'_> {
        Causes::new(&self.components, &self.nodes, &self.classes)
    }
}

/// What cert-manager says of the certificates of `read`, and what of it could not be read.
async fn issued(cluster: &dyn Cluster, read: &ProjectRead) -> (Issued, Vec<Status>) {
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
}

/// A project that is checked but for its domains, which are still to be looked up. A lookup can
/// take seconds, so it keeps nothing of the project's objects.
struct Checked {
    project: String,
    /// The services whose problems are listed.
    services: Vec<(Service, Unresolved)>,
    explained: Explained,
    names: BTreeSet<String>,
    records: Vec<DnsRecord>,
}

impl Checked {
    fn of(
        read: &ProjectRead,
        issued: &Issued,
        entrances: &Entrances,
        causes: &mut Causes<'_>,
    ) -> Self {
        let input = trace::input(read, entrances, issued);
        let project = &read.document.project;
        let services = project.services.iter();
        let services: Vec<_> = services
            .filter(|service| zeabur_gaps::has_problems(service))
            .map(|service| (service.clone(), zeabur_gaps::trace(&input, service)))
            .collect();
        Self {
            project: project.namespace.clone(),
            explained: causes.add(project, &read.snapshot),
            names: services
                .iter()
                .flat_map(|(service, _)| zeabur_gaps::names_to_resolve(&input, service))
                .collect(),
            records: zeabur_gaps::ingress_records(&read.snapshot, &entrances.records),
            services,
        }
    }

    /// What is wrong with its services and their addresses, checked the way the service's own page
    /// does, and whether every lookup answered.
    async fn resolve(self, state: &AppState, turns: &Semaphore) -> (Vec<ListedProblem>, bool) {
        let names = self.names.into_iter().collect();
        let resolved =
            crate::resolve::in_turn(state.resolver.as_ref(), names, &self.records, turns).await;
        let services: Vec<_> = self
            .services
            .into_iter()
            .map(|(service, ways)| {
                let ways = ways.conclude(&service, &resolved);
                let addresses = zeabur_gaps::trace_diagnoses(&ways, &service);
                (service, addresses)
            })
            .collect();
        let found = zeabur_gaps::service_problems(&self.project, &services, &self.explained);
        let mut answers = resolved.values();
        let answered = answers.all(|answer| !matches!(answer, Resolved::Unknown));
        (found, answered)
    }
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
    let around = Surroundings::read(&state, cluster.as_ref(), &mut errors).await?;
    let (issued, unread) = issued(cluster.as_ref(), &read).await;
    let mut causes = around.causes();
    let checked = Checked::of(&read, &issued, &around.entrances, &mut causes);
    drop(read);
    let (own, answered) = checked.resolve(&state, &crate::resolve::turns()).await;
    let mut items = causes.finish();
    items.retain(|p| !p.services.is_empty());
    items.extend(own);
    zeabur_gaps::rank(&mut items);
    errors.extend(unread);
    Ok(Json(ProblemList {
        items,
        errors,
        unchecked: (!answered).then_some(project).into_iter().collect(),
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
    let (found, nodes) = futures_util::join!(
        of_everything(&state, &cluster, namespaces, &mut errors),
        crate::cluster::node_list(&state, cluster.as_ref()),
    );
    let (mut items, unchecked) = found?;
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
        // `Surroundings` already named the refusal to list nodes.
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

/// What is wrong with the components, the nodes and the services of every project among
/// `namespaces`, and the projects that were not checked in full. The objects of a
/// project are dropped as soon as they are checked, before its domains are looked up.
async fn of_everything(
    state: &AppState,
    cluster: &Arc<dyn Cluster>,
    namespaces: Vec<Namespace>,
    unreadable: &mut Vec<Status>,
) -> Result<(Vec<ListedProblem>, Vec<String>), ApiError> {
    let around = Surroundings::read(state, cluster.as_ref(), unreadable).await?;
    let mut causes = around.causes();
    let names: Vec<String> = project_names(namespaces).collect();
    let (mut unread, mut partly) = (BTreeSet::new(), BTreeSet::new());
    let turns = &crate::resolve::turns();
    let reads = futures_util::stream::iter(names.clone())
        .map(|name| async move {
            let read: Result<_, ApiError> = async {
                let read = state.project_reads.get(cluster, &name, state.clock);
                let read = read.await?;
                let issued = issued(cluster.as_ref(), &read).await;
                Ok((read, issued))
            }
            .await;
            (name, read)
        })
        .buffer_unordered(CONCURRENCY);
    let checked = reads.filter_map(|(name, read)| {
        std::future::ready(match read {
            Ok((read, (issued, errors))) => {
                if hiding(&read).next().is_some() {
                    unread.insert(name.clone());
                }
                let checked = Checked::of(&read, &issued, &around.entrances, &mut causes);
                Some((name, checked, errors.is_empty()))
            }
            Err(error) => {
                if error.0.kind != Kind::Forbidden {
                    unread.insert(name);
                }
                None
            }
        })
    });
    let mut found = Vec::new();
    {
        // A domain without an answer holds up no other project.
        let mut resolved = std::pin::pin!(
            checked
                .map(|(name, checked, certain)| async move {
                    let (found, answered) = checked.resolve(state, turns).await;
                    (name, found, certain && answered)
                })
                .buffer_unordered(usize::MAX)
        );
        while let Some((name, problems, certain)) = resolved.next().await {
            found.extend(problems);
            if !certain {
                partly.insert(name);
            }
        }
    }
    found.extend(causes.finish());
    partly.retain(|name| !unread.contains(name));
    let of = |set: BTreeSet<String>| names.iter().filter(move |n| set.contains(*n)).cloned();
    Ok((found, of(unread).chain(of(partly)).collect()))
}

pub(crate) struct Reads {
    pub(crate) read: Vec<Arc<ProjectRead>>,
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

fn project_names(namespaces: Vec<Namespace>) -> impl Iterator<Item = String> {
    namespaces
        .into_iter()
        .filter(|n| {
            n.metadata
                .labels
                .as_ref()
                .is_some_and(|labels| labels.contains_key(LABEL_PROJECT))
        })
        .filter_map(|n| n.metadata.name)
}

/// Reads every project among `namespaces`. One the person has no right to is left out.
pub(crate) async fn read_projects(
    state: &AppState,
    cluster: &Arc<dyn Cluster>,
    namespaces: Vec<Namespace>,
) -> Reads {
    let answers: Vec<(String, Result<Arc<ProjectRead>, ApiError>)> =
        futures_util::stream::iter(project_names(namespaces))
            .map(|name| async move {
                let read = state.project_reads.get(cluster, &name, state.clock).await;
                (name, read.map(reduced))
            })
            .buffered(CONCURRENCY)
            .collect()
            .await;
    let mut out = Reads {
        read: Vec::new(),
        errors: Vec::new(),
    };
    for (name, answer) in answers {
        match answer {
            Ok(read) => out.read.push(read),
            Err(error) if error.0.kind == Kind::Forbidden => {}
            Err(error) => {
                out.errors
                    .push(error.0.to_status().with_details(StatusDetails {
                        kind: "namespaces".to_owned(),
                        name,
                        ..StatusDetails::default()
                    }));
            }
        }
    }
    out
}

/// The problem `group` is, when it takes services down or is about to: the worst thing wrong with
/// its nodes, and in `also` what else is, so one server is one problem. A node that is not ready is
/// told with the services on it, by [`zeabur_gaps::Causes`].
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
