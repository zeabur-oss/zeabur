//! Who can use a node: every service, or only chosen ones.
//!
//! Reserving a node is a taint on it and a toleration on each chosen service
//! ([`zeabur_plan::reservation`]). The plan reads the workloads of every project and answers each
//! write, and what restarts, leaves or stops. Tolerations are written before the taint, so a
//! chosen service does not leave the node in between. When the others leave at once
//! (`NoExecute`), the running pods of the chosen services get the toleration first: Kubernetes
//! lets a running pod gain tolerations [pod-update], and their new pods come later.
//!
//! Opening the node to every service removes only that taint. The tolerations stay, since without
//! the taint they do nothing and removing them would restart each service.
//!
//! The taints of other tools stay in both cases, so a node Zeabur did not reserve can still be
//! limited.
//!
//! Everything is read and written as the person.
//!
//! [pod-update]: https://kubernetes.io/docs/concepts/workloads/pods/#pod-update-and-replacement

use std::collections::{BTreeMap, BTreeSet};
use std::slice;

use axum::extract::State;
use futures_util::{StreamExt as _, TryStreamExt as _};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Kind, Problem};
use zeabur_graph::controller_of;
use zeabur_kube::k8s_openapi::Resource;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use zeabur_kube::k8s_openapi::api::core::v1::{
    Node, PersistentVolume, Pod, Taint as NodeTaint, Toleration,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{
    Cluster, ClusterExt as _, ClusterPod, ClusterWorkload, DynamicObject, ResourceRef,
};
use zeabur_model::WorkloadKind;
use zeabur_model::kernel::tool::Tool;
use zeabur_model::tolerations::{goes_everywhere, restricts, tolerated};
use zeabur_modules::{
    cloudnative_pg, dragonfly, mariadb_operator, moco, percona_mongodb, seaweedfs,
};
use zeabur_plan::Write;
use zeabur_plan::edit::guarded_edit;
use zeabur_plan::json::read_at;
use zeabur_plan::reservation::{
    adjusted, admitted, database_stops, keeps_running_pods, own_taint, reserves, taint_node,
    with_reservation, with_tolerations,
};

use super::WIDE_LIMIT;
use super::maintenance::places::{Places, volumes_of};
use super::maintenance::{find_node, typed};
use super::node_services::{NodeWorkload, elsewhere};
use crate::error::{ApiError, Problems, list_of, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::problems::CONCURRENCY;
use crate::projects::writes::preview::strategy;
use crate::views::Taint;
use crate::writes::{self, ClusterWrite, WriteTarget};

/// The effect that keeps new pods off.
const STAY: &str = "NoSchedule";
/// The effect that also evicts the running ones.
const LEAVE: &str = "NoExecute";

/// The kinds a person can choose: the workloads of Kubernetes, and the databases of the operators
/// whose pods take tolerations from a field of the database.
fn kinds() -> Vec<ResourceRef> {
    [
        ResourceRef::of::<Deployment>(),
        ResourceRef::of::<StatefulSet>(),
        ResourceRef::of::<DaemonSet>(),
        ResourceRef::of::<CronJob>(),
    ]
    .into_iter()
    .chain(
        [
            cloudnative_pg::CLUSTERS,
            mariadb_operator::SERVERS,
            dragonfly::STORES,
            moco::CLUSTERS,
            percona_mongodb::CLUSTERS,
            seaweedfs::SEAWEEDS,
        ]
        .iter()
        .map(zeabur_modules::Read::resource),
    )
    .collect()
}

/// Who can use a node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Reservation {
    /// `cluster/nodes/<node>/reservation`.
    pub id: String,
    /// Only the services that are `allowed` may use the node.
    pub reserved: bool,
    /// The reservation also evicts running pods of the other services.
    pub now: bool,
    /// The taints someone else set. A plan keeps them.
    pub others: Vec<Taint>,
    /// One of `others` keeps off the services that do not tolerate it, reserved or not.
    pub limited: bool,
    /// The services of every project, those on the node first.
    pub services: Vec<ReservationService>,
}

/// A service a person can choose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReservationService {
    /// The service.
    pub workload: NodeWorkload,
    /// It has a replica on the node.
    pub here: bool,
    /// It may use the node while the node is reserved.
    pub allowed: bool,
    /// Why Zeabur cannot change `allowed`; absent when it can.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed: Option<ReservationFixed>,
}

/// Why Zeabur does not change the tolerations of a service. An open set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ReservationFixed {
    /// A deployment tool writes the service, and would write it back.
    #[serde(rename_all = "camelCase")]
    Tool {
        /// The tool.
        tool: Tool,
    },
    /// The controller of another resource writes it, and would write it back.
    #[serde(rename_all = "camelCase")]
    Owner {
        /// The kind of that resource.
        kind: String,
        /// Its name.
        name: String,
    },
    /// It tolerates every taint.
    Everywhere,
}

/// Who may use the node from now on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ReservationRequest {
    /// Every service.
    All,
    /// Only the chosen services.
    #[serde(rename_all = "camelCase")]
    Chosen {
        /// The services.
        services: Vec<NodeWorkload>,
        /// The replicas of the others leave at once; else they stay until they are replaced.
        #[serde(default)]
        now: bool,
    },
}

/// What a plan writes, and what happens to the services.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReservationPlan {
    /// The writes, in order; empty when the node already is as asked.
    pub writes: Vec<ClusterWrite>,
    /// The services whose replicas are replaced.
    pub replaced: Vec<ReservationEffect>,
    /// The services whose replicas on the node leave at once.
    pub leaving: Vec<ReservationEffect>,
    /// The pods on the node that go at once and that nothing starts again.
    pub lost: Vec<NodeWorkload>,
    /// The services not chosen that may still use the node, because of their own tolerations.
    pub still_allowed: Vec<NodeWorkload>,
    /// The services that lose the node but whose running pods stay on it until they end, such as
    /// those of a `CronJob`: Kubernetes takes no toleration from a running pod, and the new
    /// template replaces none.
    pub staying: Vec<NodeWorkload>,
    /// The services that lose the node while a replica on it cannot start on another one: its
    /// volume is only here, or no other node takes it now. With `stops` that replica goes at once,
    /// else it runs until it ends; a service without a replica on another node stops with it. In
    /// none of the lists above.
    pub stuck: Vec<ReservationEffect>,
    /// What runs on the node outside the projects and does not tolerate the taint: it leaves at
    /// once with `now`, else it does not start here again.
    pub system: Vec<NodeWorkload>,
    /// Zeabur is one of `system`.
    pub zeabur: bool,
}

/// What happens to a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReservationEffect {
    /// The service.
    pub workload: NodeWorkload,
    /// A replica goes before a new one is ready.
    pub stops: bool,
}

/// The request of a plan, and its writes.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ReservationApply {
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// A service as it was read.
struct Found {
    resource: ResourceRef,
    fixed: Option<ReservationFixed>,
    tolerations: Vec<Vec<Toleration>>,
}

/// The node, what runs on it, and the services of every project.
#[expect(
    clippy::disallowed_types,
    reason = "a plan writes the node as kube-apiserver answered it"
)]
struct Now {
    node: DynamicObject,
    taints: Vec<NodeTaint>,
    own: NodeTaint,
    services: BTreeMap<NodeWorkload, Found>,
    /// The service each workload that is not one of its own belongs to: the database of an
    /// operator's workload, the `CronJob` of a Job.
    parents: BTreeMap<NodeWorkload, NodeWorkload>,
    projects: BTreeSet<String>,
    pods: Vec<Pod>,
}

impl Now {
    async fn read(cluster: &dyn Cluster, name: &str) -> Result<Self, ApiError> {
        let node = find_node(cluster, name).await?;
        let (namespaces, pods, workloads) = futures_util::join!(
            cluster.namespaces(),
            cluster.node_pods(name),
            read_workloads(cluster),
        );
        let namespaces = namespaces.map_err(|e| {
            let read = list_read("", "namespaces", None);
            read_problem(e, "the cluster's namespaces", read)
        })?;
        let pods = pods.map_err(|e| read_problem(e, "the node's pods", list_of::<Pod>(None)))?;
        let projects: BTreeSet<String> = namespaces
            .into_iter()
            .filter(|n| {
                let labels = n.metadata.labels.as_ref();
                labels.is_some_and(|l| l.contains_key(LABEL_PROJECT))
            })
            .filter_map(|n| n.metadata.name)
            .collect();
        let (services, mut parents) = sorted(workloads?, &projects);
        let pods: Vec<Pod> = pods
            .into_iter()
            .filter(|p| runs(p) && !is_mirror(p))
            .collect();
        parents.extend(cron_jobs(cluster, &pods, &services).await?);
        let uid = node.metadata.uid.as_deref().unwrap_or_default();
        Ok(Self {
            taints: taints_of(&node),
            own: own_taint(name, uid),
            node,
            services,
            parents,
            projects,
            pods,
        })
    }

    /// The service `pod` runs for.
    fn service_of(&self, pod: &Pod) -> Result<NodeWorkload, ApiError> {
        let pod = ClusterPod::of(pod).map_err(|e| e.into_problem("the node's pods"))?;
        let workload = NodeWorkload::of(&pod);
        Ok(self.parents.get(&workload).cloned().unwrap_or(workload))
    }
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan writes the node as kube-apiserver answered it"
)]
fn taints_of(node: &DynamicObject) -> Vec<NodeTaint> {
    node.data
        .pointer("/spec/taints")
        .and_then(|taints| Vec::deserialize(taints).ok())
        .unwrap_or_default()
}

/// Whether the containers of `pod` have not all ended for good.
fn runs(pod: &Pod) -> bool {
    let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
    !matches!(phase, Some("Succeeded" | "Failed"))
}

/// A static pod's mirror. The kubelet runs it whatever the taints of its node.
fn is_mirror(pod: &Pod) -> bool {
    pod.metadata
        .annotations
        .as_ref()
        .is_some_and(|a| a.contains_key("kubernetes.io/config.mirror"))
}

/// The `CronJob` of each Job with a pod in `pods`. A Job has no service of its own to choose.
async fn cron_jobs(
    cluster: &dyn Cluster,
    pods: &[Pod],
    services: &BTreeMap<NodeWorkload, Found>,
) -> Result<Vec<(NodeWorkload, NodeWorkload)>, ApiError> {
    let jobs: BTreeSet<NodeWorkload> = pods
        .iter()
        .filter_map(|pod| owned_by::<Job>(&pod.metadata))
        .collect();
    let found: Vec<Option<_>> = futures_util::stream::iter(jobs)
        .map(|job| async move {
            let resource = ResourceRef::of::<Job>();
            let read = cluster
                .find_object(&resource, Some(&job.namespace), &job.name)
                .await
                .map_err(|e| {
                    let denied = resource.got(Some(&job.namespace), &job.name);
                    read_problem(e, &format!("Job {}", job.name), denied)
                })?;
            let cron_job = read.and_then(|job| owned_by::<CronJob>(&job.metadata));
            Ok::<_, ApiError>(cron_job.map(|cron_job| (job, cron_job)))
        })
        .buffered(CONCURRENCY)
        .try_collect()
        .await?;
    Ok(found
        .into_iter()
        .flatten()
        .filter(|(_, cron_job)| services.contains_key(cron_job))
        .collect())
}

/// The controller of the object with `meta`, when it is a `K`.
fn owned_by<K: Resource>(meta: &ObjectMeta) -> Option<NodeWorkload> {
    let owner = controller_of(meta).filter(|o| o.kind == K::KIND)?;
    Some(NodeWorkload {
        namespace: meta.namespace.clone()?,
        kind: owner.kind.clone(),
        name: owner.name.clone(),
    })
}

async fn read_workloads(
    cluster: &dyn Cluster,
) -> Result<Vec<(ResourceRef, ClusterWorkload)>, ApiError> {
    let read: Vec<Vec<_>> = futures_util::stream::iter(kinds())
        .map(|resource| async move {
            let what = format!("the {} of the cluster", resource.resource);
            let read = cluster
                .cluster_workloads(&resource, WIDE_LIMIT)
                .await
                .map_err(|e| read_problem(e, &what, resource.listed_in(None)))?
                .unwrap_or_default();
            if read.truncated {
                return Err(ApiError::from(Problem::new(
                    Kind::BadRequest,
                    format!(
                        "The cluster has more than {WIDE_LIMIT} {}, too many to choose from here.",
                        resource.resource
                    ),
                )));
            }
            let named = move |workload| (resource.clone(), workload);
            Ok(read.workloads.into_iter().map(named).collect())
        })
        .buffered(CONCURRENCY)
        .try_collect()
        .await?;
    Ok(read.into_iter().flatten().collect())
}

/// The services of `projects`, and the service each workload of an operator belongs to.
fn sorted(
    workloads: Vec<(ResourceRef, ClusterWorkload)>,
    projects: &BTreeSet<String>,
) -> (
    BTreeMap<NodeWorkload, Found>,
    BTreeMap<NodeWorkload, NodeWorkload>,
) {
    let named = |kind: &str, workload: &ClusterWorkload, name: &str| NodeWorkload {
        namespace: workload.namespace.clone(),
        kind: kind.to_owned(),
        name: name.to_owned(),
    };
    let known: BTreeSet<NodeWorkload> = workloads
        .iter()
        .map(|(resource, w)| named(&resource.kind, w, &w.name))
        .collect();
    let mut services = BTreeMap::new();
    let mut parents = BTreeMap::new();
    for (resource, workload) in workloads {
        if !projects.contains(&workload.namespace) {
            continue;
        }
        let this = named(&resource.kind, &workload, &workload.name);
        if let Some((kind, name)) = &workload.owner {
            let owner = named(kind, &workload, name);
            if known.contains(&owner) {
                parents.insert(this, owner);
                continue;
            }
        }
        let everywhere = !workload.tolerations.is_empty()
            && workload
                .tolerations
                .iter()
                .all(|list| goes_everywhere(list));
        let fixed = if everywhere {
            Some(ReservationFixed::Everywhere)
        } else if let Some((kind, name)) = workload.owner {
            Some(ReservationFixed::Owner { kind, name })
        } else {
            workload.tool.map(|tool| ReservationFixed::Tool { tool })
        };
        services.insert(
            this,
            Found {
                resource,
                fixed,
                tolerations: workload.tolerations,
            },
        );
    }
    (services, parents)
}

/// Who can use the node, and the services a person can choose for it.
///
/// Reads the workloads of every project, up to 5,000 of each kind, with only what says where their
/// pods may run.
#[utoipa::path(get, path = "/api/v1/cluster/nodes/{node}/reservation", tag = "cluster",
    operation_id = "getNodeReservation",
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = Reservation),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<Json<Reservation>, ApiError> {
    let now = Now::read(cluster.as_ref(), &name).await?;
    let here: BTreeSet<NodeWorkload> = now
        .pods
        .iter()
        .map(|pod| now.service_of(pod))
        .collect::<Result<_, _>>()?;
    let current = now.taints.iter().find(|t| reserves(t, &now.own));
    let effect = current.map_or(STAY, |taint| &taint.effect);
    let reserved = with_reservation(&now.taints, &now.own, Some(effect));
    let others: Vec<&NodeTaint> = now
        .taints
        .iter()
        .filter(|t| !reserves(t, &now.own) && !t.key.starts_with("node.kubernetes.io/"))
        .collect();
    let mut services: Vec<ReservationService> = now
        .services
        .iter()
        .map(|(workload, found)| ReservationService {
            workload: workload.clone(),
            here: here.contains(workload),
            allowed: admitted(&found.tolerations, &reserved),
            fixed: found.fixed.clone(),
        })
        .collect();
    services.sort_by_key(|service| !service.here);
    Ok(Json(Reservation {
        id: format!("cluster/nodes/{name}/reservation"),
        reserved: current.is_some(),
        now: current.is_some() && effect == LEAVE,
        limited: others.iter().any(|t| restricts(t)),
        others: others.into_iter().map(Taint::from).collect(),
        services,
    }))
}

/// Refuses a node that has another `dedicated` taint with `effect`: a node has one taint of a key
/// and effect, and this one is not Zeabur's to replace.
fn check_free(now: &Now, effect: &str) -> Result<(), ApiError> {
    let clash = now
        .taints
        .iter()
        .find(|t| t.key == now.own.key && t.effect == effect && !reserves(t, &now.own));
    let Some(NodeTaint { key, value, .. }) = clash else {
        return Ok(());
    };
    let value = value.as_deref().unwrap_or_default();
    Err(ApiError::from(Problem::new(
        Kind::BadRequest,
        format!(
            "The node is already reserved with {key}={value}:{effect}, which Zeabur did not set. \
             Remove that taint first, then reserve the node here."
        ),
    )))
}

/// Works out the writes that reserve the node for the chosen services or open it to all, and what
/// they do to the services; writes nothing.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/reservation/plan", tag = "cluster",
    operation_id = "planNodeReservation", request_body = ReservationRequest,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = ReservationPlan),
              Problems<400>,
              Problems<403>,
              Problems<404>))]
pub(crate) async fn plan(
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(request): Json<ReservationRequest>,
) -> Result<Json<ReservationPlan>, ApiError> {
    let cluster = cluster.as_ref();
    let now = Now::read(cluster, &name).await?;
    let (services, evict) = match request {
        ReservationRequest::All => {
            let taints = with_reservation(&now.taints, &now.own, None);
            return Ok(Json(ReservationPlan {
                writes: node_write(&name, &now.node, &taints).into_iter().collect(),
                replaced: Vec::new(),
                leaving: Vec::new(),
                lost: Vec::new(),
                still_allowed: Vec::new(),
                staying: Vec::new(),
                stuck: Vec::new(),
                system: Vec::new(),
                zeabur: false,
            }));
        }
        ReservationRequest::Chosen { services, now } => (services, now),
    };
    let chosen: BTreeSet<NodeWorkload> = services.into_iter().collect();
    let effect = if evict { LEAVE } else { STAY };
    check_free(&now, effect)?;
    let taints = with_reservation(&now.taints, &now.own, Some(effect));
    let changes = changes(&now, &chosen, &taints)?;

    let edited = edit(cluster, changes.edits).await?;
    let restarts: BTreeMap<&NodeWorkload, bool> = edited
        .iter()
        .filter_map(|(workload, _, stops)| Some((workload, (*stops)?)))
        .collect();
    let taint = NodeTaint {
        effect: effect.to_owned(),
        ..now.own.clone()
    };
    let keeps = |service: &NodeWorkload, pod: &Pod| {
        chosen.contains(service)
            || changes.still_allowed.contains(service)
            || evict && !restarts.contains_key(service) && pod_tolerates(pod, &taint)
    };
    let mut stuck: BTreeMap<NodeWorkload, bool> = BTreeMap::new();
    for (service, pod) in stuck_pods(cluster, &now, keeps).await? {
        // A rolling update that keeps every replica until a new one is ready waits instead.
        let goes = evict && !pod_tolerates(&pod, &taint) || restarts.get(&service) == Some(&true);
        *stuck.entry(service).or_default() |= goes;
    }
    let mut edits = Vec::new();
    let mut replaced = Vec::new();
    for (workload, write, stops) in edited {
        edits.extend(write);
        if !stuck.contains_key(&workload) {
            replaced.extend(stops.map(|stops| ReservationEffect { workload, stops }));
        }
    }
    let told: BTreeSet<&NodeWorkload> = chosen
        .iter()
        .chain(&changes.still_allowed)
        .chain(stuck.keys())
        .chain(replaced.iter().map(|effect| &effect.workload))
        .collect();
    let mut on_node = On::the_node(cluster, &name, &now, &chosen, &told, effect).await?;
    on_node.leaving.retain(|e| !stuck.contains_key(&e.workload));
    let mut writes = on_node.pods;
    writes.extend(edits);
    writes.extend(node_write(&name, &now.node, &taints));
    Ok(Json(ReservationPlan {
        writes,
        replaced,
        leaving: on_node.leaving,
        lost: on_node.lost,
        still_allowed: changes.still_allowed,
        staying: on_node.staying,
        stuck: stuck
            .into_iter()
            .map(|(workload, stops)| ReservationEffect { workload, stops })
            .collect(),
        system: on_node.system,
        zeabur: on_node.zeabur,
    }))
}

/// A service whose tolerations change: without those made for `drop`, and with what `add` needs.
struct Edit {
    workload: NodeWorkload,
    resource: ResourceRef,
    drop: Vec<NodeTaint>,
    add: Vec<NodeTaint>,
}

struct Changes {
    edits: Vec<Edit>,
    still_allowed: Vec<NodeWorkload>,
}

/// Which services change, from what was read of them.
fn changes(
    now: &Now,
    chosen: &BTreeSet<NodeWorkload>,
    taints: &[NodeTaint],
) -> Result<Changes, ApiError> {
    if let Some(unknown) = chosen.iter().find(|w| !now.services.contains_key(w)) {
        return Err(refused(unknown, "is not a service of a project"));
    }
    let mut out = Changes {
        edits: Vec::new(),
        still_allowed: Vec::new(),
    };
    for (workload, found) in &now.services {
        let chosen = chosen.contains(workload);
        let drop = if chosen {
            &[][..]
        } else {
            slice::from_ref(&now.own)
        };
        let add = if chosen { taints } else { &[] };
        let after: Vec<Vec<Toleration>> = found
            .tolerations
            .iter()
            .map(|list| adjusted(list, drop, add))
            .collect();
        let kept = if found.fixed.is_some() {
            &found.tolerations
        } else {
            &after
        };
        let allowed = admitted(kept, taints);
        if chosen && !allowed {
            return Err(refused(workload, "is written by another tool"));
        }
        if !chosen && allowed {
            out.still_allowed.push(workload.clone());
        }
        if found.fixed.is_none() && after != found.tolerations {
            out.edits.push(Edit {
                workload: workload.clone(),
                resource: found.resource.clone(),
                drop: drop.to_vec(),
                add: add.to_vec(),
            });
        }
    }
    Ok(out)
}

fn refused(workload: &NodeWorkload, why: &str) -> ApiError {
    ApiError::from(Problem::new(
        Kind::BadRequest,
        format!(
            "{} {} in {} {why}, so it cannot be chosen.",
            workload.kind, workload.name, workload.namespace
        ),
    ))
}

type Edited = (NodeWorkload, Option<ClusterWrite>, Option<bool>);

/// Reads each service again, whole, and works out its write and whether it stops.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
async fn edit(cluster: &dyn Cluster, edits: Vec<Edit>) -> Result<Vec<Edited>, ApiError> {
    futures_util::stream::iter(edits)
        .map(|edit| async move {
            let NodeWorkload {
                namespace,
                kind,
                name,
            } = &edit.workload;
            let read = cluster
                .find_object(&edit.resource, Some(namespace), name)
                .await
                .map_err(|e| {
                    let denied = edit.resource.got(Some(namespace), name);
                    read_problem(e, &format!("{kind} {name}"), denied)
                })?;
            let Some(read) = read else {
                return Err(refused(&edit.workload, "was removed"));
            };
            let object: Value = json!(read);
            let api_version = edit.resource.api_version();
            let after = with_tolerations(&object, &api_version, kind, &edit.drop, &edit.add);
            let write = guarded_edit(&object, &after).map(|operations| {
                ClusterWrite::new(
                    WriteTarget::of(&edit.resource, namespace, name),
                    Write::patch(read.metadata.uid.as_deref(), operations),
                    Some(&object),
                    Some(&after),
                )
            });
            let stops = if write.is_some() {
                stops_when_replaced(kind, &object)?
            } else {
                None
            };
            Ok((edit.workload, write, stops))
        })
        .buffered(CONCURRENCY)
        .try_collect()
        .await
}

/// Whether the service stops for a short time when a new template replaces its pods. `None` when
/// it does not replace them all: a `CronJob`, or a workload that [`keeps_running_pods`].
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn stops_when_replaced(kind: &str, object: &Value) -> Result<Option<bool>, ApiError> {
    if keeps_running_pods(object) {
        return Ok(None);
    }
    let Some(kind) = WorkloadKind::parse(kind) else {
        return Ok(database_stops(object));
    };
    let (_, stops) = strategy(kind, object)?;
    let runs: Option<i32> = read_at(object, "/spec/replicas")?;
    let replaces = !matches!(kind, WorkloadKind::Job | WorkloadKind::CronJob) && runs != Some(0);
    Ok(replaces.then_some(stops))
}

/// The pods of projects on the node that cannot start on another one, each with its service, but
/// for those `keeps` leaves on the node. A DaemonSet runs a pod for each node, so none of its pods
/// moves.
async fn stuck_pods(
    cluster: &dyn Cluster,
    now: &Now,
    keeps: impl Fn(&NodeWorkload, &Pod) -> bool,
) -> Result<Vec<(NodeWorkload, Pod)>, ApiError> {
    let mut leaving = Vec::new();
    for pod in &now.pods {
        let service = now.service_of(pod)?;
        let moves = !matches!(service.kind.as_str(), "Pod" | "DaemonSet");
        if moves && now.projects.contains(&service.namespace) && !keeps(&service, pod) {
            leaving.push((service, pod.clone()));
        }
    }
    if leaving.is_empty() {
        return Ok(Vec::new());
    }
    let (services, pods): (Vec<_>, Vec<_>) = leaving.into_iter().unzip();
    let (nodes, volumes) =
        futures_util::join!(cluster.list::<Node>(None), volumes_of(cluster, &pods));
    let nodes = nodes.map_err(|e| read_problem(e, "the cluster's nodes", list_of::<Node>(None)))?;
    let volumes = volumes.map_err(|e| {
        let read = list_of::<PersistentVolume>(None);
        read_problem(e, "the PersistentVolumes", read)
    })?;
    let places = Places::of(&typed(now.node.clone())?, Some(nodes), Some(volumes));
    Ok(services
        .into_iter()
        .zip(pods)
        .filter(|(_, pod)| places.stuck(pod).is_some())
        .collect())
}

fn pod_tolerates(pod: &Pod, taint: &NodeTaint) -> bool {
    let tolerations = pod.spec.as_ref().and_then(|s| s.tolerations.as_deref());
    tolerated(tolerations.unwrap_or_default(), taint)
}

/// What the taint does to the pods on the node.
struct On {
    /// The tolerations the running pods of the chosen services get before the taint.
    pods: Vec<ClusterWrite>,
    leaving: Vec<ReservationEffect>,
    lost: Vec<NodeWorkload>,
    staying: Vec<NodeWorkload>,
    system: Vec<NodeWorkload>,
    zeabur: bool,
}

impl On {
    /// `told` are the services the plan says something else about.
    async fn the_node(
        cluster: &dyn Cluster,
        name: &str,
        now: &Now,
        chosen: &BTreeSet<NodeWorkload>,
        told: &BTreeSet<&NodeWorkload>,
        effect: &str,
    ) -> Result<Self, ApiError> {
        let evicts = effect == LEAVE;
        let target = &NodeTaint {
            effect: effect.to_owned(),
            ..now.own.clone()
        };
        let mut pods = Vec::new();
        let mut leaving = BTreeSet::new();
        let mut lost = Vec::new();
        let mut staying = BTreeSet::new();
        let mut system = BTreeSet::new();
        let mut zeabur = false;
        for pod in &now.pods {
            let stays = pod_tolerates(pod, target);
            let service = now.service_of(pod)?;
            if stays {
                let ours = now.projects.contains(&service.namespace);
                if evicts && ours && !told.contains(&service) {
                    staying.insert(service);
                }
                continue;
            }
            if !now.projects.contains(&service.namespace) {
                system.insert(service);
                zeabur |= is_zeabur(pod);
            } else if evicts && chosen.contains(&service) {
                pods.push(tolerating(pod, target));
            } else if evicts && service.kind == "Pod" {
                lost.push(service);
            } else if evicts {
                leaving.insert(service);
            }
        }
        let others = if leaving.is_empty() {
            BTreeMap::new()
        } else {
            let read = cluster
                .cluster_pods(WIDE_LIMIT)
                .await
                .map_err(|e| read_problem(e, "the pods of the cluster", list_of::<Pod>(None)))?;
            elsewhere(name, &read.pods)
                .into_iter()
                .map(|(workload, ready)| {
                    let service = now.parents.get(&workload).cloned().unwrap_or(workload);
                    (service, ready)
                })
                .collect()
        };
        Ok(Self {
            pods,
            leaving: leaving
                .into_iter()
                .map(|workload| ReservationEffect {
                    stops: !others.contains_key(&workload),
                    workload,
                })
                .collect(),
            lost,
            staying: staying.into_iter().collect(),
            system: system.into_iter().collect(),
            zeabur,
        })
    }
}

/// Whether the pod runs Zeabur itself, by the name its chart gives (`deploy/chart/zeabur`).
fn is_zeabur(pod: &Pod) -> bool {
    let labels = pod.metadata.labels.as_ref();
    labels.is_some_and(|l| {
        l.get("app.kubernetes.io/name")
            .is_some_and(|n| n == "zeabur")
    })
}

/// The write that puts the toleration of `taint` first in those of the running pod `pod`.
#[expect(
    clippy::disallowed_types,
    reason = "JSON Patch operations are raw JSON"
)]
fn tolerating(pod: &Pod, taint: &NodeTaint) -> ClusterWrite {
    let toleration = zeabur_model::tolerations::toleration_of(taint);
    let has = pod.spec.as_ref().is_some_and(|s| s.tolerations.is_some());
    let add = if has {
        json!({"op": "add", "path": "/spec/tolerations/0", "value": toleration})
    } else {
        json!({"op": "add", "path": "/spec/tolerations", "value": [toleration]})
    };
    let operations: Vec<Value> = vec![add];
    let before = json!(pod);
    let after = zeabur_plan::json::apply_patch(&before, &operations).ok();
    let meta = &pod.metadata;
    ClusterWrite::new(
        WriteTarget::of(
            &ResourceRef::of::<Pod>(),
            meta.namespace.as_deref().unwrap_or_default(),
            meta.name.as_deref().unwrap_or_default(),
        ),
        Write::patch(meta.uid.as_deref(), operations),
        Some(&before),
        after.as_ref(),
    )
}

/// The write that gives the node `taints`; `None` when it has them.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn node_write(name: &str, node: &DynamicObject, taints: &[NodeTaint]) -> Option<ClusterWrite> {
    let before: Value = json!(node);
    let operations = taint_node(&before, taints)?;
    let after = zeabur_plan::json::apply_patch(&before, &operations).ok();
    Some(ClusterWrite::new(
        super::maintenance::node_target(name),
        Write::patch(node.metadata.uid.as_deref(), operations),
        Some(&before),
        after.as_ref(),
    ))
}

/// Why `write` is not one a reservation of the node `name` makes.
fn out_of_scope(name: &str, write: &ClusterWrite) -> Option<&'static str> {
    let target = &write.target;
    if !matches!(write.write, Write::Patch { .. }) {
        return Some("a reservation only patches");
    }
    let made = (target.is("", "nodes") && target.name == name)
        || target.is("", "pods")
        || kinds()
            .iter()
            .any(|kind| target.is(&kind.group, &kind.resource));
    (!made).then_some("a reservation writes the node, its pods and services")
}

/// Sends the writes of a plan in order. When one fails, the ones before it stay: the tolerations
/// come first, and without the taint they change nothing about where pods run.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/reservation/apply", tag = "cluster",
    operation_id = "applyNodeReservation", request_body = ReservationApply,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 204, description = "The writes were made."),
              Problems<400>,
              Problems<403>,
              Problems<409>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(apply): Json<ReservationApply>,
) -> Result<axum::http::StatusCode, ApiError> {
    writes::in_scope(&apply.writes, |w| out_of_scope(&name, w))?;
    writes::apply(&state, &cluster, apply.writes).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
