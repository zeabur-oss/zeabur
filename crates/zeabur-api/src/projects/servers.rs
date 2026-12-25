//! The nodes a service may use, and what a person needs to know of each to choose
//! (see [`zeabur_plan::servers`]). A choice is changed with the plan's `servers`.
//!
//! Nodes are cluster-scoped and read as the person: without the right to list them there is nothing
//! to choose from, and the answer is the refusal.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_graph::controller_of;
use zeabur_kube::k8s_openapi::api::apps::v1::{Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::CronJob;
use zeabur_kube::k8s_openapi::api::core::v1::{Node, PodSpec};
use zeabur_kube::{Cluster, ClusterExt as _, ClusterPod, ResourceRef};
use zeabur_model::WorkloadKind;
use zeabur_model::node_match::selector_matches;
use zeabur_modules::{cloudnative_pg, dragonfly, mariadb_operator, moco};
use zeabur_plan::json::read_at;
use zeabur_plan::servers::{Server, ServerChoice, choice_of, goes_everywhere};

use super::storage::persistent_volume;
use crate::cluster::capacity::{Amount, bytes, pod_amounts};
use crate::cluster::{WIDE_LIMIT, node_view};
use crate::error::{ApiError, Problems, get_read, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::Person;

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
    /// The one node that has its data, so it cannot run on another. Absent when the data can move,
    /// is on several nodes, or could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_on: Option<String>,
    /// The nodes, by name.
    pub servers: Vec<ServiceServer>,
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
    /// The memory that no pod reserves, in bytes; absent when pods cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_memory: Option<u64>,
    /// Whether another replica fits in what no pod reserves; never when that is nothing. Absent
    /// when `freeMemory` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<bool>,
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

/// The nodes a service may use, with the free memory of each and where its data is.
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
    let own: Vec<&ClusterPod> = pods.iter().flatten().filter(|p| runs.pod(p)).collect();
    let need = own.iter().map(|p| pod_amounts(p).0.memory).max();
    let mut claims: Vec<Vec<String>> = own.iter().map(|p| p.claims.clone()).collect();
    if claims.is_empty() {
        claims.push(claims_of(&object, &kind.kind));
    }
    let data_on = data_on(cluster, &project, &claims, &nodes).await?;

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
            let free = pods.as_ref().map(|pods| {
                let here = pods
                    .iter()
                    .filter(|p| p.node_name.as_deref() == Some(server.name.as_str()));
                let reserved: Amount = here.map(|p| pod_amounts(p).0).sum();
                let all = view.allocatable.0.get("memory").and_then(|q| bytes(q));
                all.unwrap_or_default().saturating_sub(reserved.memory)
            });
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
                free_memory: free,
                room: free.map(|free| free > 0 && need.is_none_or(|need| need <= free)),
                here: own
                    .iter()
                    .any(|p| p.node_name.as_deref() == Some(server.name.as_str())),
            }
        })
        .collect();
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
    }))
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

/// The claims the pod template of `object` mounts by name.
#[expect(
    clippy::disallowed_types,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
fn claims_of(object: &serde_json::Value, kind: &str) -> Vec<String> {
    let spec: Option<PodSpec> = WorkloadKind::parse(kind).and_then(|kind| {
        let template = kind.pod_template_path().join("/");
        read_at(object, &format!("/{template}/spec")).ok()?
    });
    spec.into_iter()
        .flat_map(|s| s.volumes.unwrap_or_default())
        .filter_map(|v| Some(v.persistent_volume_claim?.claim_name))
        .collect()
}

/// The only node that every volume of one of the replicas can be used on, when there is one.
async fn data_on(
    cluster: &dyn Cluster,
    project: &str,
    replicas: &[Vec<String>],
    nodes: &[Node],
) -> Result<Option<String>, ApiError> {
    use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolume, PersistentVolumeClaim};

    let wanted: BTreeSet<&String> = replicas.iter().flatten().collect();
    if wanted.is_empty() {
        return Ok(None);
    }
    let claims = match cluster.list::<PersistentVolumeClaim>(Some(project)).await {
        Ok(claims) => claims,
        Err(error) if error.is_refused() => return Ok(None),
        Err(error) => return Err(ApiError::from(error.into_problem("the project's claims"))),
    };
    let mut volumes: BTreeMap<String, PersistentVolume> = BTreeMap::new();
    for claim in claims {
        let Some(name) = claim.metadata.name.filter(|name| wanted.contains(name)) else {
            continue;
        };
        let Some(volume) = claim.spec.and_then(|s| s.volume_name) else {
            continue;
        };
        match persistent_volume(cluster, &volume).await {
            Ok(Some(volume)) => {
                volumes.insert(name, volume);
            }
            Ok(None) => {}
            Err(error) if error.is_refused() => return Ok(None),
            Err(error) => return Err(ApiError::from(error.into_problem("a PersistentVolume"))),
        }
    }
    let empty = BTreeMap::new();
    let fits = |volume: &PersistentVolume, node: &Node| {
        let required = volume
            .spec
            .as_ref()
            .and_then(|s| s.node_affinity.as_ref()?.required.as_ref());
        required.is_none_or(|selector| {
            let labels = node.metadata.labels.as_ref().unwrap_or(&empty);
            let name = node.metadata.name.as_deref().unwrap_or_default();
            selector_matches(selector, labels, name)
        })
    };
    let mut with_data = nodes.iter().filter(|node| {
        replicas.iter().any(|claims| {
            let mut volumes = claims.iter().filter_map(|c| volumes.get(c));
            volumes.all(|volume| fits(volume, node))
        })
    });
    let only = with_data.next().filter(|_| nodes.len() > 1);
    Ok(with_data
        .next()
        .is_none()
        .then(|| only?.metadata.name.clone())
        .flatten())
}
