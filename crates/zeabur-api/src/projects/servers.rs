//! The nodes a service may use, and what a person needs to know of each to choose
//! (see [`zeabur_plan::servers`]). A choice is changed with the plan's `servers`.
//!
//! Nodes are cluster-scoped and read as the person: without the right to list them there is nothing
//! to choose from, and the answer is the refusal.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_graph::{controller_of, created_by_claim_template};
use zeabur_kube::k8s_openapi::api::apps::v1::{Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::CronJob;
use zeabur_kube::k8s_openapi::api::core::v1::{
    Node, PersistentVolume, PersistentVolumeClaim, Pod, PodSpec,
};
use zeabur_kube::{Cluster, ClusterExt as _, ClusterPod, ResourceRef};
use zeabur_model::WorkloadKind;
use zeabur_model::node_match::{only_host, usable_on};
use zeabur_modules::{cloudnative_pg, dragonfly, mariadb_operator, moco};
use zeabur_plan::json::read_at;
use zeabur_plan::reservation::is_for_builds;
use zeabur_plan::servers::{Server, ServerChoice, choice_of, goes_everywhere};

use super::storage::persistent_volume;
use crate::cluster::capacity::{Amount, pod_amounts};
use crate::cluster::{WIDE_LIMIT, node_view};
use crate::error::{ApiError, Problems, get_read, list_of, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::views::{NodeView, unread};

/// The nodes a service may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceServers {
    /// `projects/{project}/servers/{resource}/{name}`.
    pub id: String,
    /// The kind of the service, for the plan's `servers`.
    pub resource: zeabur_plan::ResourceRef,
    /// The choice it makes now. Absent when its rules say more than a choice can: they are changed
    /// in its YAML.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<ServerChoice>,
    /// Its replicas tolerate every taint, so it may use every reserved node whatever the choice.
    pub everywhere: bool,
    /// The one node that has its data, so it cannot run on another. It is not in `servers` when it
    /// left the cluster. Absent when the data can move or is on several nodes, and when `errors`
    /// says that it is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_on: Option<String>,
    /// The nodes, by name. One that takes only builds is left out, unless the service runs there
    /// or its choice names it.
    pub servers: Vec<ServiceServer>,
    /// What could not be read: its replicas, or the volumes that tell where its data is.
    pub errors: Vec<Status>,
}

/// A node a service may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct ServiceServer {
    /// Its name.
    pub name: String,
    /// The labels people gave it, and those the service's choice names.
    pub labels: BTreeMap<String, String>,
    /// It takes only services that tolerate a taint someone set.
    pub reserved: bool,
    /// Its kubelet reports that it can run pods.
    pub ready: bool,
    /// It takes no new pods (`spec.unschedulable`).
    pub cordoned: bool,
    /// The CPU that no pod reserves, in millicores; absent when pods cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_cpu: Option<u64>,
    /// The memory that no pod reserves, in bytes; absent when `freeCpu` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_memory: Option<u64>,
    /// A replica runs here now.
    pub here: bool,
}

/// The kinds whose nodes a person can choose.
fn kinds() -> impl Iterator<Item = ResourceRef> {
    let databases = [
        cloudnative_pg::CLUSTERS,
        mariadb_operator::SERVERS,
        dragonfly::STORES,
        moco::CLUSTERS,
    ];
    [
        ResourceRef::of::<Deployment>(),
        ResourceRef::of::<StatefulSet>(),
        ResourceRef::of::<CronJob>(),
    ]
    .into_iter()
    .chain(databases.map(|read| read.resource()))
}

/// The nodes of the cluster, as a choice reads them.
pub(super) async fn read(cluster: &dyn Cluster) -> Result<Vec<Server>, ApiError> {
    Ok(nodes(cluster).await?.iter().map(server).collect())
}

async fn nodes(cluster: &dyn Cluster) -> Result<Vec<Node>, ApiError> {
    cluster
        .list::<Node>(None)
        .await
        .map_err(|e| read_problem(e, "the cluster's nodes", list_read("", "nodes", None)))
}

fn server(node: &Node) -> Server {
    Server {
        name: node.metadata.name.clone().unwrap_or_default(),
        labels: node.metadata.labels.clone().unwrap_or_default(),
        taints: node
            .spec
            .as_ref()
            .and_then(|s| s.taints.clone())
            .unwrap_or_default(),
    }
}

/// The nodes a service may use, with the free CPU and memory of each and where its data is.
#[utoipa::path(get, path = "/api/v1/projects/{project}/servers/{resource}/{name}", tag = "projects",
    operation_id = "getServiceServers",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("resource" = String, Path, description = "The kind, as `deployments.apps`"),
           ("name" = String, Path, description = "The service's name")),
    responses((status = 200, body = ServiceServers),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path((project, resource, name)): Path<(String, String, String)>,
) -> Result<Json<ServiceServers>, ApiError> {
    let cluster = cluster.as_ref();
    let kind = kinds()
        .find(|k| format!("{}.{}", k.resource, k.group) == resource)
        .ok_or_else(|| {
            let detail = format!("The nodes of {resource} cannot be chosen here.");
            ApiError::from(Problem::new(Kind::NotFound, detail))
        })?;
    let what = format!("{resource} {name}");
    let (object, nodes, pods) = futures_util::join!(
        cluster.get_object(&kind, Some(&project), &name),
        nodes(cluster),
        cluster.cluster_pods(WIDE_LIMIT),
    );
    let nodes = nodes?;
    let object = object.map_err(|e| {
        let read = get_read(&kind.group, &kind.resource, Some(&project), &name);
        read_problem(e, &what, read)
    })?;
    let object = serde_json::to_value(object)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
    // Without the whole list, what a node still has is not known.
    let pods = match pods {
        Ok(read) => (!read.truncated).then_some(read.pods),
        Err(error) if error.is_refused() => None,
        Err(error) => return Err(ApiError::from(error.into_problem("the cluster's pods"))),
    };
    let api_version = kind.api_version();
    let runs = Runs::read(cluster, &project, &kind, &name).await?;
    let mut errors = Vec::new();
    let listed = match &pods {
        Some(_) => Vec::new(),
        None => project_pods(cluster, &project, &mut errors).await,
    };
    let own: Vec<&ClusterPod> = pods
        .iter()
        .flatten()
        .chain(&listed)
        .filter(|p| runs.pod(p))
        .collect();
    let claims = if own.is_empty() {
        Claims::Declared(declared_claims(&object, &kind.kind))
    } else {
        Claims::Mounted(own.iter().map(|p| p.claims.clone()).collect())
    };
    let data_on = data_on(cluster, &project, &name, claims, &nodes)
        .await
        .unwrap_or_else(|error| {
            errors.push(error);
            None
        });

    let known: Vec<Server> = nodes.iter().map(server).collect();
    let choice = choice_of(&object, &api_version, &kind.kind, &known);
    let named = |label: &String| match &choice {
        Some(ServerChoice::Labels { labels, .. }) => labels.contains_key(label),
        _ => false,
    };
    let mut servers: Vec<ServiceServer> = nodes
        .iter()
        .zip(&known)
        .map(|(node, server)| {
            let view = node_view(node);
            let free = pods.as_ref().map(|pods| free(&view, pods));
            ServiceServer {
                name: view.name,
                labels: server
                    .labels
                    .iter()
                    .filter(|(label, _)| named(label) || view.labels.contains_key(*label))
                    .map(|(label, value)| (label.clone(), value.clone()))
                    .collect(),
                reserved: server.reserved(),
                ready: view
                    .conditions
                    .iter()
                    .any(|c| c.type_ == "Ready" && c.status == "True"),
                cordoned: view.cordoned,
                free_cpu: free.map(|free| free.cpu),
                free_memory: free.map(|free| free.memory),
                here: own
                    .iter()
                    .any(|p| p.node_name.as_deref() == Some(server.name.as_str())),
            }
        })
        .collect();
    leave_out_build_servers(&mut servers, &known, choice.as_ref());
    servers.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(ServiceServers {
        id: format!("projects/{project}/servers/{resource}/{name}"),
        choice,
        everywhere: goes_everywhere(&object, &api_version, &kind.kind),
        resource: zeabur_plan::ResourceRef {
            group: kind.group.clone(),
            version: kind.version.clone(),
            resource: kind.resource.clone(),
        },
        data_on,
        servers,
        errors,
    }))
}

/// Leaves out the nodes that take only builds, except where the service runs or its choice names.
fn leave_out_build_servers(
    servers: &mut Vec<ServiceServer>,
    known: &[Server],
    choice: Option<&ServerChoice>,
) {
    let chosen = |name: &String| match choice {
        Some(ServerChoice::All { reserved }) => reserved.contains(name),
        Some(ServerChoice::Servers { servers, .. }) => servers.contains(name),
        Some(ServerChoice::Labels { .. }) | None => false,
    };
    let for_builds: BTreeSet<&str> = known
        .iter()
        .filter(|s| is_for_builds(&s.taints))
        .map(|s| s.name.as_str())
        .collect();
    servers.retain(|s| s.here || chosen(&s.name) || !for_builds.contains(s.name.as_str()));
}

/// The workloads whose pods run a service: itself, and those an operator made for a database.
struct Runs {
    project: String,
    workloads: BTreeSet<(String, String)>,
}

impl Runs {
    async fn read(
        cluster: &dyn Cluster,
        project: &str,
        kind: &ResourceRef,
        name: &str,
    ) -> Result<Self, ApiError> {
        let mut workloads = BTreeSet::from([(kind.kind.clone(), name.to_owned())]);
        if kind.group != "apps" && kind.group != "batch" {
            let sets = cluster
                .list::<StatefulSet>(Some(project))
                .await
                .map_err(|e| {
                    let read = list_read("apps", "statefulsets", Some(project));
                    read_problem(e, "the project's StatefulSets", read)
                })?;
            workloads.extend(sets.into_iter().filter_map(|set| {
                let owner = controller_of(&set.metadata)?;
                (owner.kind == kind.kind && owner.name == name).then(|| {
                    (
                        "StatefulSet".to_owned(),
                        set.metadata.name.unwrap_or_default(),
                    )
                })
            }));
        }
        Ok(Self {
            project: project.to_owned(),
            workloads,
        })
    }

    fn pod(&self, pod: &ClusterPod) -> bool {
        pod.namespace == self.project
            && pod.workload.as_ref().is_some_and(|w| {
                self.workloads
                    .iter()
                    .any(|(kind, name)| w.kind == *kind && w.name == *name)
            })
    }
}

/// What `pods`, those of the whole cluster, leave free of the node of `view`.
fn free(view: &NodeView, pods: &[ClusterPod]) -> Amount {
    let here = pods
        .iter()
        .filter(|p| p.node_name.as_deref() == Some(view.name.as_str()));
    let reserved: Amount = here.map(|p| pod_amounts(p).0).sum();
    let all = Amount::of(&view.allocatable.0);
    Amount {
        cpu: all.cpu.saturating_sub(reserved.cpu),
        memory: all.memory.saturating_sub(reserved.memory),
    }
}

/// The pods of `project`; `errors` gets why they could not be read.
async fn project_pods(
    cluster: &dyn Cluster,
    project: &str,
    errors: &mut Vec<Status>,
) -> Vec<ClusterPod> {
    let pods = cluster.list::<Pod>(Some(project)).await;
    pods.and_then(|pods| pods.iter().map(ClusterPod::of).collect())
        .unwrap_or_else(|error| {
            errors.push(unread(list_of::<Pod>(Some(project)), error));
            Vec::new()
        })
}

/// The claims of a service.
enum Claims {
    /// Those each of its replicas mounts.
    Mounted(Vec<Vec<String>>),
    /// Those it declares, when it has no replica to read them from.
    Declared(Declared),
}

/// The claims a workload declares.
struct Declared {
    /// Those its pod template mounts by name.
    named: Vec<String>,
    /// A StatefulSet's claim templates.
    templates: Vec<String>,
}

impl Declared {
    /// The claims of each replica the workload `name` had: a claim template leaves
    /// `<template>-<name>-<ordinal>` for each.
    fn of_replicas(self, name: &str, claims: &[PersistentVolumeClaim]) -> Vec<Vec<String>> {
        let mut replicas: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for claim in claims.iter().filter_map(|c| c.metadata.name.as_deref()) {
            if self
                .templates
                .iter()
                .any(|template| created_by_claim_template(claim, template, name))
                && let Some((_, ordinal)) = claim.rsplit_once('-')
            {
                replicas
                    .entry(ordinal)
                    .or_insert_with(|| self.named.clone())
                    .push(claim.to_owned());
            }
        }
        if replicas.is_empty() {
            return vec![self.named];
        }
        replicas.into_values().collect()
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
fn declared_claims(object: &serde_json::Value, kind: &str) -> Declared {
    let spec: Option<PodSpec> = WorkloadKind::parse(kind).and_then(|kind| {
        let template = kind.pod_template_path().join("/");
        read_at(object, &format!("/{template}/spec")).ok()?
    });
    let templates: Option<Vec<PersistentVolumeClaim>> = (kind == "StatefulSet")
        .then(|| read_at(object, "/spec/volumeClaimTemplates").ok()?)
        .flatten();
    Declared {
        named: spec
            .into_iter()
            .flat_map(|s| s.volumes.unwrap_or_default())
            .filter_map(|v| Some(v.persistent_volume_claim?.claim_name))
            .collect(),
        templates: templates
            .into_iter()
            .flatten()
            .filter_map(|t| t.metadata.name)
            .collect(),
    }
}

/// The only node that every volume of one of the replicas can be used on, when there is one. When
/// no node can use them, the host they name.
///
/// # Errors
///
/// Why the claims or a volume could not be read.
async fn data_on(
    cluster: &dyn Cluster,
    project: &str,
    name: &str,
    claims: Claims,
    nodes: &[Node],
) -> Result<Option<String>, Status> {
    let none = match &claims {
        Claims::Mounted(replicas) => replicas.iter().all(Vec::is_empty),
        Claims::Declared(declared) => declared.named.is_empty() && declared.templates.is_empty(),
    };
    if none {
        return Ok(None);
    }
    let found = cluster
        .list::<PersistentVolumeClaim>(Some(project))
        .await
        .map_err(|error| unread(list_of::<PersistentVolumeClaim>(Some(project)), error))?;
    let replicas = match claims {
        Claims::Mounted(replicas) => replicas,
        Claims::Declared(declared) => declared.of_replicas(name, &found),
    };
    let wanted: BTreeSet<&String> = replicas.iter().flatten().collect();
    let mut volumes: BTreeMap<String, PersistentVolume> = BTreeMap::new();
    for claim in found {
        let Some(name) = claim.metadata.name.filter(|name| wanted.contains(name)) else {
            continue;
        };
        let Some(volume) = claim.spec.and_then(|s| s.volume_name) else {
            continue;
        };
        let read = persistent_volume(cluster, &volume)
            .await
            .map_err(|error| unread(get_read("", "persistentvolumes", None, &volume), error))?;
        if let Some(volume) = read {
            volumes.insert(name, volume);
        }
    }
    let mut with_data = nodes.iter().filter(|node| {
        replicas.iter().any(|claims| {
            let mut volumes = claims.iter().filter_map(|c| volumes.get(c));
            volumes.all(|volume| usable_on(volume, node))
        })
    });
    let Some(first) = with_data.next() else {
        let hosts: BTreeSet<&str> = volumes.values().filter_map(only_host).collect();
        let mut hosts = hosts.into_iter();
        return Ok(hosts
            .next()
            .filter(|_| hosts.next().is_none())
            .map(str::to_owned));
    };
    let one = nodes.len() > 1 && with_data.next().is_none();
    Ok(first.metadata.name.clone().filter(|_| one))
}
