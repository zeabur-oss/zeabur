//! Projects (namespaces) and what is in them: the projection, read fresh as the person.
//!
//! # The project document is the unit
//!
//! One read of a namespace (one LIST per kind, fifteen in all) gives the whole projection, and
//! `get` returns it as one document. The service and resource endpoints are cuts of that same read,
//! for deep links and scripts; the web interface derives its service, variables and objects views
//! from the cached document instead of reading the namespace again for each, so the parts of one
//! screen cannot contradict each other. `get` adds the project's databases: one more LIST per
//! database operator, at the same time, with their pods and claims from the read above.
//!
//! # Consistency
//!
//! A project is read with one consistent LIST per kind, issued concurrently while the request
//! is handled. The kinds are not read at one shared `resourceVersion`, which Kubernetes does not
//! offer across kinds: resource versions "can be compared" only within one resource type
//! [k8s-concepts]. A response can therefore briefly show, for example, a pod that a
//! just-deleted workload owned; the next read corrects it. Zeabur promises freshness (nothing
//! older than the request), not a single-revision snapshot.
//!
//! # Diagnoses
//!
//! The document also reads the namespace's events (one more LIST, alongside the others) and gives
//! each service its diagnoses ([`zeabur_gaps::diagnose`]): what is going wrong right now, in
//! sentence keys the client translates, with the status fields and events as evidence. When the
//! person may not list events, the diagnoses rest on the pods' status alone and the refusal is
//! named in `unreadable`.
//!
//! # Health in the list
//!
//! `list` gives each adopted project the counts of its healthy, rolling-out, warning and
//! failing services ([`zeabur_graph::status`]), and each service's health, replicas, restarts
//! and failing reason, read from its workloads, ReplicaSets and pods only (seven LISTs per
//! project, at most eight projects at a time), so a navigation list or a home page can say which
//! service fails in which project without fetching every project's document, environment variables
//! included. Two more LISTs per project, its Ingresses and `HTTPRoute`s, give the domains, and the
//! objects already read say when it last changed. Namespaces that are not adopted get neither:
//! there may be hundreds. A project whose workloads kube-apiserver refuses (`403`) is marked `read:
//! refused`, from the same read, so the interface can leave it out; any other failure is `read:
//! failed`, without counts.
//!
//! [k8s-concepts]: https://kubernetes.io/docs/reference/using-api/api-concepts/

pub mod attacks;
pub mod backups;
pub mod batch;
pub mod bucket_files;
pub mod builds;
pub mod compose;
pub mod database_changes;
pub mod database_export;
pub mod database_restores;
pub mod databases;
pub mod deploy_keys;
pub mod disks;
pub(crate) mod events;
pub mod gateways;
pub mod image_service;
mod members;
pub mod namespace;
pub mod namespace_access;
pub mod network_policy;
pub mod object_storage;
pub mod object_storage_changes;
mod owners;
pub mod placement;
pub mod private_address;
pub mod project_isolation;
mod public_domains;
pub(crate) mod readers;
pub mod recommendations;
pub mod scaling;
pub mod servers;
pub mod source_upload;
pub mod storage;
pub(crate) mod templates;
pub mod uptime;
pub mod usage;
pub mod volume_backups;
pub mod volume_restores;
pub mod writes;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::State;
use futures_util::StreamExt as _;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_graph::Snapshot;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet};
use zeabur_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use zeabur_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use zeabur_kube::k8s_openapi::api::core::v1::{
    ConfigMap, Namespace, Node, PersistentVolumeClaim, Pod, Secret, Service,
};
use zeabur_kube::k8s_openapi::api::events::v1::Event;
use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_kube::k8s_openapi::api::policy::v1::PodDisruptionBudget;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, NamespaceObjects, ResourceRef};
use zeabur_model::{
    AccessReview, Health, ObjectReference, PodSummary, Project, ProjectDetails, ProjectHealth,
    StatusWord, WorkloadKind, id,
};

use self::databases::DatabaseList;
use self::disks::Disk;
use self::object_storage::ProjectObjectStorage;
use self::readers::{Root, Users};
use crate::error::{ApiError, Problems, get_read, list_of, list_read, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::views::{
    ProjectDocument, ProjectExtensions, ProjectList, ProjectSummary, ProjectWorkloads,
    ServiceSummary,
};

/// How many projects are read at the same time: adopted ones for their health, the others for
/// whether the person may read them.
const HEALTH_CONCURRENCY: usize = 8;

/// Names and details for the project picker, without reading workloads or checking roles.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ProjectNames {
    /// Adopted projects first, then other namespaces.
    pub items: Vec<ProjectSummary>,
}

#[utoipa::path(get, path = "/api/v1/project-names", tag = "projects",
    operation_id = "listProjectNames",
    responses((status = 200, body = ProjectNames), Problems<403>))]
pub(crate) async fn names(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ProjectNames>, ApiError> {
    let namespaces = namespaces_of(cluster.as_ref()).await?;
    Ok(Json(ProjectNames {
        items: summaries(&state, namespaces),
    }))
}

async fn namespaces_of(cluster: &dyn Cluster) -> Result<Vec<Namespace>, ApiError> {
    cluster.namespaces().await.map_err(|e| {
        let mut problem = e.into_problem("the list of namespaces");
        if problem.kind == Kind::Forbidden {
            problem.deny(list_read("", "namespaces", None));
            // Many people may use some namespaces without listing all of them: say how to go on.
            "You don't have permission to list the cluster's namespaces, so Zeabur can't show your projects."
                .clone_into(&mut problem.detail);
            problem.fix_for_occasion(
                "Ask a cluster administrator for `list` on `namespaces`, for example with a \
                 ClusterRole granting it and a ClusterRoleBinding to you.",
                zeabur_core::message::Message::new("problem.forbidden.fix.askForRule")
                    .with("rule", "`list` on `namespaces`"),
            );
        }
        ApiError::from(problem)
    })
}

fn summaries(state: &AppState, namespaces: Vec<Namespace>) -> Vec<ProjectSummary> {
    let mut items: Vec<ProjectSummary> = namespaces
        .into_iter()
        .filter_map(|namespace| {
            let metadata = namespace.metadata;
            let name = metadata.name.clone()?;
            let deleting = metadata.deletion_timestamp.is_some();
            let adopted = metadata
                .labels
                .as_ref()
                .is_some_and(|labels| labels.contains_key(LABEL_PROJECT));
            Some(ProjectSummary {
                id: id::project(&name),
                origin: ObjectReference::complete("v1", "Namespace", None, &name),
                system: namespace::holds_components(&state.settings, &metadata),
                details: ProjectDetails::from_annotations(metadata.annotations.as_ref()),
                name,
                adopted,
                workloads: None,
                deleting,
                can_read: None,
            })
        })
        .collect();
    items.sort_by(|a, b| b.adopted.cmp(&a.adopted).then_with(|| a.name.cmp(&b.name)));
    items
}

/// The projects you may see, with the health of the adopted ones.
#[utoipa::path(get, path = "/api/v1/projects", tag = "projects",
    operation_id = "listProjects",
    responses((status = 200, body = ProjectList), Problems<403>))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ProjectList>, ApiError> {
    let now = (state.clock)();
    let namespaces = namespaces_of(cluster.as_ref()).await?;
    let mut created: BTreeMap<String, Timestamp> = namespaces
        .iter()
        .filter_map(|n| {
            Some((
                n.metadata.name.clone()?,
                n.metadata.creation_timestamp.as_ref()?.0,
            ))
        })
        .collect();
    let mut items = summaries(&state, namespaces);
    let adopted: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .filter(|(_, p)| p.adopted)
        .map(|(i, p)| (i, p.name.clone()))
        .collect();
    let read: Vec<(usize, _)> = futures_util::stream::iter(adopted)
        .map(|(i, name)| {
            let cluster = Arc::clone(&cluster);
            let created = created.remove(&name);
            let read = workloads_of(cluster, name, created, now);
            let reads = &state.project_reads;
            async move { (i, reads.in_turn(read).await) }
        })
        .buffered(HEALTH_CONCURRENCY)
        .collect()
        .await;
    for (i, workloads) in read {
        if let Some(item) = items.get_mut(i) {
            item.workloads = Some(workloads.into());
        }
    }
    let ((), can_create) = futures_util::join!(
        review_reading(&cluster, &mut items),
        can_create(cluster.as_ref()),
    );
    Ok(Json(ProjectList { items, can_create }))
}

/// Sets whether the person may read each Namespace that is not a project.
async fn review_reading(cluster: &Arc<dyn Cluster>, items: &mut [ProjectSummary]) {
    // A right to every Namespace is one to each of them.
    let everywhere = can_list_pods(cluster.as_ref(), None).await;
    let others: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.adopted)
        .map(|(i, p)| (i, p.name.clone()))
        .collect();
    let rights: Vec<(usize, _)> = futures_util::stream::iter(others)
        .map(|(i, name)| {
            let (cluster, everywhere) = (Arc::clone(cluster), everywhere.clone());
            async move {
                if everywhere.allowed {
                    return (i, everywhere);
                }
                (i, can_list_pods(cluster.as_ref(), Some(&name)).await)
            }
        })
        .buffered(HEALTH_CONCURRENCY)
        .collect()
        .await;
    for (i, can_read) in rights {
        if let Some(item) = items.get_mut(i) {
            item.can_read = Some(can_read);
        }
    }
}

async fn can_list_pods(cluster: &dyn Cluster, namespace: Option<&str>) -> AccessReview {
    let request = zeabur_core::problem::Denied::new("list", "", "pods", namespace, None);
    AccessReview::from(cluster.review_access(&request).await)
}

/// Whether the person may create a Namespace, from one `SelfSubjectAccessReview`.
async fn can_create(cluster: &dyn Cluster) -> AccessReview {
    let request = zeabur_core::problem::Denied::new("create", "", "namespaces", None, None);
    AccessReview::from(cluster.review_access(&request).await)
}

/// The health counts of `project`'s services and databases, each service's health, and when one
/// last changed, from its workloads, pods, builds and database objects; and its domains. `created`
/// is when the project was.
///
/// # Errors
///
/// Why none of its workloads could be read.
async fn workloads_of(
    cluster: Arc<dyn Cluster>,
    project: String,
    created: Option<Timestamp>,
    now: Timestamp,
) -> Result<ProjectWorkloads, Status> {
    let (objects, databases, domains) = futures_util::join!(
        cluster.namespace_workloads(&project),
        databases::list(cluster.as_ref(), &project),
        public_domains::read(cluster.as_ref(), &project),
    );
    let objects = objects.map_err(crate::views::status_of)?;
    let (snapshot, mut errors) = snapshot(objects, now);
    // What a controller made changes with the object that controls it.
    let changed = zeabur_graph::workloads(&snapshot)
        .into_iter()
        .map(zeabur_graph::Workload::meta)
        .filter(|meta| !controlled(meta))
        .filter_map(zeabur_timeline::last_change)
        .chain(created)
        .max();
    let mut projection = zeabur_graph::project(&snapshot);
    if !projection.services.is_empty() {
        errors.extend(
            builds::apply_build_status(cluster.as_ref(), &snapshot, &mut projection.services, now)
                .await
                .error,
        );
    }
    let databases = databases.found(&[], &project, &snapshot.jobs);
    errors.extend(databases.errors);
    let (databases, database_changed) = (databases.items, databases.changed_at);
    let domains = domains.map(|found| {
        errors.extend(found.unread);
        found.items
    });
    let services = projection
        .services
        .iter()
        .filter(|s| !zeabur_graph::OwnerGraph::is_owned_job(&s.workload));
    let health = ProjectHealth::count(
        services
            .clone()
            .filter(|s| !part_of_database(s, &databases))
            .map(|s| s.status.health)
            .chain(databases.iter().map(|d| d.state.health())),
    );
    let paused = health.services > 0
        && services.clone().all(at_rest)
        && databases
            .iter()
            .all(|d| d.state == zeabur_modules::databases::State::Paused);
    Ok(ProjectWorkloads {
        health,
        paused,
        services: services.map(service_summary).collect(),
        domains: domains.into(),
        changed_at: changed.max(database_changed),
        errors,
    })
}

/// Whether nothing of it is meant to run: a suspended task, or a service scaled to zero. A
/// Deployment whose rollout is paused keeps its replicas.
fn at_rest(service: &zeabur_model::Service) -> bool {
    match service.workload.kind {
        WorkloadKind::CronJob | WorkloadKind::Job => service.status.word == StatusWord::Paused,
        WorkloadKind::DaemonSet | WorkloadKind::Deployment | WorkloadKind::StatefulSet => {
            service.workload.replicas.is_some_and(|r| r.desired == 0)
        }
    }
}

/// Whether another object controls it.
fn controlled(meta: &ObjectMeta) -> bool {
    zeabur_graph::OwnerGraph::references(meta)
        .iter()
        .any(|owner| owner.controller == Some(true))
}

/// Whether a database controls the service's workload.
fn part_of_database(
    service: &zeabur_model::Service,
    databases: &[zeabur_modules::databases::Database],
) -> bool {
    zeabur_graph::OwnerGraph::workload_controller(&service.workload).is_some_and(|r| {
        databases.iter().any(|d| {
            d.kind == r.kind
                && d.name == r.name
                && d.api_group == zeabur_model::adapters::api_group(&r.api_version)
        })
    })
}

/// A service as the project list shows it.
fn service_summary(service: &zeabur_model::Service) -> ServiceSummary {
    let workload = &service.workload;
    ServiceSummary {
        id: service.id.clone(),
        kind: workload.kind,
        name: workload.name.clone(),
        display_name: service.display_name.clone(),
        app_name: service.app_name.clone(),
        health: service.status.health,
        ready: workload.replicas.map(|r| r.ready),
        desired: workload.replicas.map(|r| r.desired),
        restarts: service
            .pods
            .iter()
            .fold(0_i32, |sum, pod| sum.saturating_add(pod.restarts)),
        reason: service.status.reason.clone(),
    }
}

/// Builds the projection's input from what the cluster returned, as of `now` (the server's
/// clock). Secrets arrive without values; only their key counts travel on.
pub fn snapshot(objects: NamespaceObjects, now: Timestamp) -> (Snapshot, Vec<Status>) {
    let mut secret_key_counts = BTreeMap::new();
    let secrets = objects
        .secrets
        .into_iter()
        .map(|summary| {
            if let Some(name) = summary.secret.metadata.name.clone() {
                secret_key_counts.insert(name, summary.key_count);
            }
            summary.secret
        })
        .collect();
    let snapshot = Snapshot {
        namespace: objects.namespace,
        deployments: objects.deployments,
        stateful_sets: objects.stateful_sets,
        daemon_sets: objects.daemon_sets,
        jobs: objects.jobs,
        cron_jobs: objects.cron_jobs,
        pods: objects.pods,
        replica_sets: objects.replica_sets,
        services: objects.services,
        config_maps: objects.config_maps,
        secrets,
        secret_key_counts,
        persistent_volume_claims: objects.persistent_volume_claims,
        ingresses: objects.ingresses,
        horizontal_pod_autoscalers: objects.horizontal_pod_autoscalers,
        pod_disruption_budgets: objects.pod_disruption_budgets,
        others: Vec::new(),
        declared: Vec::new(),
        owners: Vec::new(),
        now: Some(now),
    };
    let unreadable = objects
        .unreadable
        .into_iter()
        .map(zeabur_kube::Unreadable::into_status)
        .collect();
    (snapshot, unreadable)
}

/// A project's document with its databases and object stores: the one answer that the pages which
/// list them show.
///
/// They are types of their own: a service is built on a workload, and what can be done with
/// one, such as deploying it again, does not apply to a database that an operator runs.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectWithStores {
    /// The services, the resources they use and how they relate.
    #[serde(flatten)]
    pub document: ProjectDocument,
    /// The databases that operators run.
    pub databases: DatabaseList,
    /// Each disk and what uses it. `errors` names the claims when they could not be listed: only
    /// the ones that services name are here then.
    pub disks: Vec<Disk>,
    /// The object stores that an operator runs.
    pub object_storage: ProjectObjectStorage,
}

/// One read of a project: the document and what it was made from.
pub(crate) struct ProjectRead {
    pub(crate) document: ProjectDocument,
    pub(crate) snapshot: Snapshot,
    pub(crate) http_routes: Vec<zeabur_model::http_route::HttpRoute>,
    pub(crate) events: Vec<zeabur_gaps::Event>,
}

/// Whether `unreadable` names the pods or a kind of workload, so some of them are not known.
pub(crate) fn workloads_unread(unreadable: &[Status]) -> bool {
    unreadable.iter().any(|u| {
        matches!(
            u.resource().split('.').next(),
            Some("pods" | "deployments" | "statefulsets" | "daemonsets" | "jobs" | "cronjobs")
        )
    })
}

/// What the controllers of the failed Jobs record in `status.conditions`, from the owners
/// [`owners::read`] found. A controller that is gone, not served or not readable says nothing;
/// the Job's own conditions still do.
fn job_owners(snapshot: &Snapshot) -> Vec<zeabur_gaps::Owner> {
    zeabur_gaps::failed_job_owners(snapshot)
        .into_iter()
        .filter_map(|owner| {
            let group = zeabur_model::adapters::api_group(&owner.api_version);
            let found = snapshot.owners.iter().find(|o| {
                zeabur_model::adapters::api_group(&o.api_version) == group
                    && o.kind == owner.kind
                    && o.metadata.name.as_deref() == Some(owner.name.as_str())
                    && o.metadata.uid.as_deref() == Some(owner.uid.as_str())
            })?;
            Some(zeabur_gaps::Owner {
                group: group.to_owned(),
                kind: owner.kind.clone(),
                name: owner.name.clone(),
                uid: owner.uid.clone(),
                status: found.status.clone()?,
            })
        })
        .collect()
}

pub(crate) async fn read(
    cluster: &dyn Cluster,
    project: &str,
    now: Timestamp,
) -> Result<ProjectRead, ApiError> {
    let (objects, events) = futures_util::future::join(cluster.namespace_objects(project), async {
        let events = cluster.list::<Event>(Some(project)).await?;
        Ok(events.iter().map(zeabur_gaps::Event::from_kube).collect())
    })
    .await;
    let objects = objects
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(project)))?;
    let http_routes = objects.http_routes.clone();
    let (mut snapshot, mut unreadable) = snapshot(objects, now);
    snapshot.owners = owners::read(cluster, &snapshot).await;
    let mut projection = zeabur_graph::project(&snapshot);
    if projection.services.is_empty() {
        exists(cluster, project).await?;
    }
    zeabur_graph::with_http_routes(&mut projection, &http_routes, &snapshot.services);
    for owner in &mut projection.owners {
        if zeabur_modules::backups::is_backup_kind(
            zeabur_model::adapters::api_group(&owner.api_version),
            &owner.kind,
        ) {
            owner.capability = Some(zeabur_model::placement::Capability::Backups);
        }
    }
    // Diagnoses read the namespace's events too. Without them (refused, or the read failed) the
    // pods' status still tells most of it, so the document is served and names what was not read.
    let events: Vec<zeabur_gaps::Event> = match events {
        Ok(events) => events,
        Err(error) => {
            unreadable.push(crate::views::unread(
                list_read("events.k8s.io", "events", Some(project)),
                error,
            ));
            Vec::new()
        }
    };
    // A refused list leaves `snapshot.services` empty; it says nothing about which exist.
    let services_readable = !unreadable.iter().any(|u| u.resource() == "services");
    let owners = job_owners(&snapshot);
    let namespace = zeabur_gaps::Namespace::new(&snapshot, &events, &http_routes)
        .services_readable(services_readable)
        .workloads_readable(!workloads_unread(&unreadable))
        .owners(&owners);
    for service in &mut projection.services {
        service.diagnoses = namespace.diagnose(service);
    }
    let mut policy_unreadable = Vec::new();
    let (nodes_unreadable, builds, network_policy) = futures_util::join!(
        node_addresses(cluster, &snapshot, &mut projection.endpoints),
        builds::apply_build_status(cluster, &snapshot, &mut projection.services, now),
        network_policy::extension(
            cluster,
            &snapshot,
            &projection.connections,
            &mut policy_unreadable
        ),
    );
    unreadable.extend(nodes_unreadable);
    unreadable.extend(builds.error);
    unreadable.extend(policy_unreadable);
    let extensions = ProjectExtensions {
        network_policy: network_policy?,
    };
    Ok(ProjectRead {
        document: ProjectDocument {
            id: id::project(project),
            in_progress: builds.moving
                || projection
                    .services
                    .iter()
                    .any(|s| moves(s.status.health, &s.pods)),
            project: projection,
            errors: unreadable,
            extensions,
        },
        snapshot,
        http_routes,
        events,
    })
}

/// Whether a service or database is on its way: it rolls out, or a replica that should run is not
/// up. Outside a rollout that is a replica that starts again or on another node, and one that
/// Kubernetes keeps trying to start.
fn moves(health: Health, pods: &[PodSummary]) -> bool {
    health == Health::Progress
        || pods.iter().any(|pod| {
            !pod.terminating
                && pod.phase != "Failed"
                && matches!(pod.health, Health::Fail | Health::Warn)
        })
}

/// Refuses a project whose Namespace does not exist: a `list` in it answers with no items, as in
/// an empty one. A Namespace that cannot be read for another reason passes, as its lists did.
async fn exists(cluster: &dyn Cluster, project: &str) -> Result<(), ApiError> {
    let namespaces = ResourceRef::new("", "v1", "namespaces", "Namespace");
    match cluster.get_object(&namespaces, None, project).await {
        Err(error) if error.is_not_found() => Err(read_problem(
            error,
            &format!("project {project}"),
            get_read("", "namespaces", None, project),
        )),
        _ => Ok(()),
    }
}

/// Adds the node addresses of every node port, read with the person's own credential. Members may
/// list nodes (`zeabur-member`), so this asks for no new right. Without a node port nothing is
/// read. A refused list is returned, and the node ports stay without addresses.
async fn node_addresses(
    cluster: &dyn Cluster,
    snapshot: &Snapshot,
    endpoints: &mut [zeabur_model::Endpoint],
) -> Option<Status> {
    let has_node_port = endpoints
        .iter()
        .flat_map(|e| &e.ports)
        .any(|p| p.node_port.is_some());
    if !has_node_port {
        return None;
    }
    match cluster.list::<Node>(None).await {
        Ok(nodes) => {
            zeabur_graph::with_node_addresses(endpoints, &nodes, snapshot);
            None
        }
        Err(zeabur_kube::ClusterError::Status(status)) => {
            Some(crate::views::refused(list_read("", "nodes", None), status))
        }
        Err(_) => None,
    }
}

/// A project's services, databases and object stores, the resources they use, and how they relate:
/// the project document.
#[utoipa::path(get, path = "/api/v1/projects/{project}", tag = "projects",
    operation_id = "getProject",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectWithStores), Problems<403>, Problems<404>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectWithStores>, ApiError> {
    let (read, listed, stores, catalog) = futures_util::join!(
        state.project_reads.get(&cluster, &project, state.clock),
        databases::list(cluster.as_ref(), &project),
        object_storage::list(cluster.as_ref(), &project),
        async {
            // Before the first snapshot, the catalog can take a minute.
            let catalog =
                tokio::time::timeout(databases::WITHIN, crate::cluster::catalog::current(&state));
            catalog.await.unwrap_or_default()
        },
    );
    let jobs = read.as_ref().map_or(&[][..], |read| &read.snapshot.jobs);
    let databases = listed.found(&catalog.components, &project, jobs);
    let with_stores = |document: ProjectDocument, snapshot: &Snapshot| {
        let disks = disks::of_project(snapshot, &document, &databases);
        let databases = DatabaseList::new(databases, snapshot);
        let stores = ProjectObjectStorage::new(stores, &catalog, &project, snapshot);
        ProjectWithStores::new(document, databases, disks, stores, snapshot)
    };
    let document = match read {
        Ok(read) => match Arc::try_unwrap(read) {
            Ok(read) => with_stores(read.document, &read.snapshot),
            Err(shared) => with_stores(shared.document.clone(), &shared.snapshot),
        },
        Err(problem) if problem.0.kind == Kind::Forbidden => {
            let document = with_stores(all_refused(&project, &problem), &Snapshot::default());
            if document.databases.items.is_empty() && document.object_storage.items.is_empty() {
                return Err(problem);
            }
            document
        }
        Err(problem) => return Err(problem),
    };
    Ok(Json(document))
}

impl ProjectWithStores {
    /// The document with the `databases` and object `stores` that were read beside it, and the
    /// services that use each.
    fn new(
        mut document: ProjectDocument,
        mut databases: DatabaseList,
        disks: Vec<Disk>,
        mut stores: ProjectObjectStorage,
        snapshot: &Snapshot,
    ) -> Self {
        let roots: Vec<Root<'_>> = databases
            .items
            .iter()
            .map(Root::from)
            .chain(stores.items.iter().map(Root::from))
            .collect();
        let users = Users::new(snapshot, &document.project.services).of_each(&roots);
        let slots = databases.items.iter_mut().map(|d| &mut d.readers);
        let slots = slots.chain(stores.items.iter_mut().map(|s| &mut s.readers));
        for (slot, users) in slots.zip(users) {
            *slot = users;
        }
        let databases_move = databases
            .items
            .iter()
            .any(|d| moves(d.status.health, &d.pods));
        let stores_move = stores
            .items
            .iter()
            .any(|s| moves(s.state.status().health, &s.pods));
        document.in_progress |= databases_move || stores_move;
        Self {
            document,
            databases,
            disks,
            object_storage: stores,
        }
    }
}

/// The document of a project whose databases or object stores the person may read and nothing else:
/// empty, with the refusal of each kind.
fn all_refused(project: &str, problem: &ApiError) -> ProjectDocument {
    let status = problem
        .0
        .kubernetes
        .clone()
        .unwrap_or_else(|| Status::from_code(403, problem.0.detail.clone()));
    let namespace = Some(project);
    let reads = [
        list_of::<Deployment>(namespace),
        list_of::<StatefulSet>(namespace),
        list_of::<DaemonSet>(namespace),
        list_of::<Job>(namespace),
        list_of::<CronJob>(namespace),
        list_of::<Pod>(namespace),
        list_of::<ReplicaSet>(namespace),
        list_of::<Service>(namespace),
        list_of::<ConfigMap>(namespace),
        list_of::<Secret>(namespace),
        list_of::<PersistentVolumeClaim>(namespace),
        list_of::<Ingress>(namespace),
        list_of::<HorizontalPodAutoscaler>(namespace),
        list_of::<PodDisruptionBudget>(namespace),
        list_read("gateway.networking.k8s.io", "httproutes", namespace),
    ];
    ProjectDocument {
        id: id::project(project),
        project: Project {
            namespace: project.to_owned(),
            services: Vec::new(),
            endpoints: Vec::new(),
            routes: Vec::new(),
            resources: Vec::new(),
            connections: Vec::new(),
            page_server: None,
            owners: Vec::new(),
        },
        in_progress: false,
        errors: reads
            .into_iter()
            .map(|read| {
                // The answer names the first kind.
                let status = Status {
                    details: None,
                    ..status.clone()
                };
                crate::views::refused(read, status)
            })
            .collect(),
        extensions: ProjectExtensions::default(),
    }
}

/// The `404` for a service or resource the project document does not have.
pub(crate) fn not_found(project: &str, kind: &str, name: &str) -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        format!("Project {project} has no {kind} named {name}, or you cannot see it."),
    ))
}

#[cfg(test)]
mod tests {
    use zeabur_graph::OwnerObject;
    use zeabur_kube::k8s_openapi::api::batch::v1::{Job, JobCondition, JobStatus};
    use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
    use zeabur_model::readiness::{Condition, GenericStatus};

    use super::*;

    fn failed_job(name: &str, backup: &str) -> Job {
        Job {
            metadata: ObjectMeta {
                name: Some(name.to_owned()),
                owner_references: Some(vec![OwnerReference {
                    api_version: "k8up.io/v1".to_owned(),
                    kind: "Backup".to_owned(),
                    name: backup.to_owned(),
                    uid: format!("{backup}-uid"),
                    controller: Some(true),
                    ..OwnerReference::default()
                }]),
                ..ObjectMeta::default()
            },
            status: Some(JobStatus {
                conditions: Some(vec![JobCondition {
                    type_: "Failed".to_owned(),
                    status: "True".to_owned(),
                    ..JobCondition::default()
                }]),
                ..JobStatus::default()
            }),
            ..Job::default()
        }
    }

    fn backup(name: &str, status: Option<GenericStatus>) -> OwnerObject {
        OwnerObject {
            api_version: "k8up.io/v1".to_owned(),
            kind: "Backup".to_owned(),
            resource: "backups".to_owned(),
            metadata: ObjectMeta {
                name: Some(name.to_owned()),
                uid: Some(format!("{name}-uid")),
                ..ObjectMeta::default()
            },
            status,
        }
    }

    #[test]
    fn a_failed_job_gets_its_controllers_status_from_the_owners_read() {
        let says = GenericStatus {
            conditions: vec![Condition {
                type_: "Completed".to_owned(),
                status: "False".to_owned(),
                reason: Some("Failed".to_owned()),
                message: Some("repository is locked".to_owned()),
                ..Condition::default()
            }],
            ..GenericStatus::default()
        };
        let snapshot = Snapshot {
            jobs: vec![
                failed_job("nightly-1", "nightly"),
                failed_job("hourly-1", "hourly"),
            ],
            owners: vec![
                backup("nightly", Some(says.clone())),
                backup("hourly", None),
            ],
            ..Snapshot::default()
        };

        let owners = job_owners(&snapshot);

        let read: Vec<(&str, &GenericStatus)> = owners
            .iter()
            .map(|o| (o.name.as_str(), &o.status))
            .collect();
        assert_eq!(
            read,
            [("nightly", &says)],
            "an unreadable owner says nothing"
        );
        assert_eq!(
            (owners[0].group.as_str(), owners[0].kind.as_str()),
            ("k8up.io", "Backup")
        );
    }
}
