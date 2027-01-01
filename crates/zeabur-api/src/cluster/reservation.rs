//! Who can use a node: every service, only chosen ones, or only builds.
//!
//! Reserving a node is a taint on it and a toleration on each chosen service
//! ([`zeabur_plan::reservation`]). It decides only where new pods go: what already runs on the node
//! stays. Tolerations are written before the taint, so the new pods of a chosen service can start
//! on the node.
//!
//! Opening the node to every service removes only that taint, and reads only the node. The
//! tolerations stay, since without the taint they do nothing and removing them would restart each
//! service.
//!
//! The taints of other tools stay in both cases, so a node Zeabur did not reserve can still be
//! limited.
//!
//! A node for builds takes no service, and the settings of Zeabur Builder send every build to such
//! nodes ([`builds`]). The node is written first, and the settings are cleared before the last of
//! these nodes is opened, so a build never waits for a node that is not there.
//!
//! Everything is read and written as the person.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::slice;

use axum::extract::State;
use futures_util::{StreamExt as _, TryStreamExt as _};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Kind, Problem};
use zeabur_graph::{controller_of, created_by_claim_template};
use zeabur_kube::k8s_openapi::Resource;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use zeabur_kube::k8s_openapi::api::core::v1::{
    Namespace, Node, PersistentVolume, Pod, Taint as NodeTaint, Toleration,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{
    Cluster, ClusterExt as _, ClusterPod, ClusterWorkload, DynamicObject, ResourceRef,
};
use zeabur_model::kernel::object::owned_by;
use zeabur_model::kernel::tool::Tool;
use zeabur_model::node_match::usable_on;
use zeabur_model::tolerations::{goes_everywhere, restricts, tolerated};
use zeabur_model::{LocalObjectRef, WorkloadKind};
use zeabur_modules::{
    cloudnative_pg, dragonfly, mariadb_operator, moco, percona_mongodb, seaweedfs,
};
use zeabur_plan::Write;
use zeabur_plan::edit::guarded_edit;
use zeabur_plan::json::read_at;
use zeabur_plan::reservation::{
    Use, adjusted, admitted, builds_taint, change_node, database_stops, has_builds_label,
    is_for_builds, keeps_running_pods, own_taint, reserves, taints_for, with_tolerations,
};

use super::maintenance::drain::claims;
use super::maintenance::{bound_volumes, find_node};
use super::node_services::NodeWorkload;
use super::{WIDE_LIMIT, require_admin};
use crate::error::{ApiError, Problems, list_of, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::problems::CONCURRENCY;
use crate::projects::writes::preview::strategy;
use crate::views::Taint;
use crate::writes::{self, ClusterWrite};

pub mod builds;
use builds::{BuildServers, Builder, Installed};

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
    /// The taints someone else set. A plan keeps them.
    pub others: Vec<Taint>,
    /// One of `others` keeps off the services that do not tolerate it, reserved or not.
    pub limited: bool,
    /// The nodes for builds, when the node can become or stop being one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builds: Option<BuildServers>,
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
    },
    /// Only builds, and every build goes to such a node.
    Builds,
}

/// What a plan writes, and what happens to the services.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReservationPlan {
    /// The writes, in order; empty when the node already is as asked.
    pub writes: Vec<ClusterWrite>,
    /// The services whose replicas are replaced.
    pub replaced: Vec<ReplacedService>,
    /// The services that lose the node with this change and have a volume only there. One in
    /// `replaced` can't start again now, another after its next restart. `null` when the
    /// PersistentVolumes were not read.
    pub stranded: Option<Vec<NodeWorkload>>,
    /// The services not chosen that may still use the node, because of their own tolerations.
    pub still_allowed: Vec<NodeWorkload>,
    /// What runs on the node outside the projects and does not tolerate the taint. It keeps
    /// running, but does not start here again. Empty when the node was reserved already.
    pub system: Vec<NodeWorkload>,
    /// Builds go to other nodes than before: the next build of each project after its builder was
    /// idle starts without its cache.
    pub builds_move: bool,
}

/// A service whose replicas are replaced, because its settings change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReplacedService {
    /// The service.
    pub workload: NodeWorkload,
    /// It stops for a short time.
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

/// The node with its taints.
#[expect(
    clippy::disallowed_types,
    reason = "a plan writes the node as kube-apiserver answered it"
)]
struct Tainted {
    node: DynamicObject,
    taints: Vec<NodeTaint>,
    own: NodeTaint,
}

impl Tainted {
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan writes the node as kube-apiserver answered it"
    )]
    async fn read(cluster: &dyn Cluster, name: &str) -> Result<Self, ApiError> {
        let node = find_node(cluster, name).await?;
        let taints = node.data.pointer("/spec/taints");
        Ok(Self {
            taints: taints
                .and_then(|taints| Vec::deserialize(taints).ok())
                .unwrap_or_default(),
            own: own_taint(name, node.metadata.uid.as_deref().unwrap_or_default()),
            node,
        })
    }
}

/// What runs on the node, and the services of every project.
struct Now {
    services: BTreeMap<NodeWorkload, Found>,
    /// The service of a workload that is not one itself: the database of an operator's workload,
    /// the `CronJob` of a Job with a pod on the node.
    parents: BTreeMap<NodeWorkload, NodeWorkload>,
    /// The disks each service declares, whether it runs or not.
    disks: Vec<Disks>,
    projects: BTreeSet<String>,
    pods: Vec<Pod>,
}

/// The disks a workload declares for its replicas.
struct Disks {
    /// The service the workload is or belongs to.
    service: NodeWorkload,
    /// The workload.
    workload: String,
    /// The claims its pod template names.
    claims: Vec<String>,
    /// A StatefulSet's claim templates.
    templates: Vec<String>,
    /// The numbers of its replicas.
    ordinals: Range<u64>,
}

impl Disks {
    fn of(service: NodeWorkload, workload: &mut ClusterWorkload) -> Option<Self> {
        let claims = std::mem::take(&mut workload.claims);
        let templates = std::mem::take(&mut workload.claim_templates);
        let first = workload.first_ordinal;
        (!claims.is_empty() || !templates.is_empty()).then(|| Self {
            service,
            workload: workload.name.clone(),
            claims,
            templates,
            ordinals: first..first.saturating_add(workload.replicas.max(1)),
        })
    }

    /// Whether a replica mounts `claim`. A StatefulSet keeps the claims of the replicas it no
    /// longer has; a stopped one counts as one replica, since it starts with the first.
    fn has(&self, claim: &str) -> bool {
        let replica = || claim.rsplit_once('-')?.1.parse::<u64>().ok();
        self.claims.iter().any(|name| name == claim)
            || (replica().is_some_and(|ordinal| self.ordinals.contains(&ordinal))
                && self
                    .templates
                    .iter()
                    .any(|template| created_by_claim_template(claim, template, &self.workload)))
    }
}

/// Whether the node `name` can use `volume` and no other of `nodes` can.
fn only_on(volume: &PersistentVolume, name: &str, nodes: &[Node]) -> bool {
    let bound = volume
        .spec
        .as_ref()
        .and_then(|s| s.node_affinity.as_ref()?.required.as_ref());
    bound.is_some()
        && nodes
            .iter()
            .all(|node| usable_on(volume, node) == (node.metadata.name.as_deref() == Some(name)))
}

impl Now {
    async fn read(cluster: &dyn Cluster, name: &str) -> Result<Self, ApiError> {
        let (namespaces, pods, workloads) = futures_util::join!(
            cluster.list::<Namespace>(None),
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
        let pods: Vec<Pod> = pods
            .into_iter()
            .filter(|p| runs(p) && !is_mirror(p))
            .collect();
        let (services, mut parents, disks) = sorted(workloads?, &projects);
        parents.extend(cron_jobs(cluster, &pods, &services).await?);
        Ok(Self {
            services,
            parents,
            disks,
            projects,
            pods,
        })
    }

    /// The services with a pod on the node.
    fn here(&self) -> Result<BTreeSet<NodeWorkload>, ApiError> {
        self.pods.iter().map(|pod| self.service_of(pod)).collect()
    }

    /// The service that `pod` runs for.
    fn service_of(&self, pod: &Pod) -> Result<NodeWorkload, ApiError> {
        let workload = workload_of(pod)?;
        Ok(self.parents.get(&workload).cloned().unwrap_or(workload))
    }

    /// Those of `services` with a volume that the node `name` can use and no other node can. `None`
    /// when the person may not read the volumes.
    async fn stranded(
        &self,
        cluster: &dyn Cluster,
        services: &BTreeSet<&NodeWorkload>,
        name: &str,
    ) -> Result<Option<Vec<NodeWorkload>>, ApiError> {
        let mut mounted: BTreeSet<(String, NodeWorkload)> = BTreeSet::new();
        for pod in &self.pods {
            let service = self.service_of(pod)?;
            if services.contains(&service) {
                mounted.extend(claims(pod).map(|claim| (claim.to_owned(), service.clone())));
            }
        }
        let disks: Vec<&Disks> = self
            .disks
            .iter()
            .filter(|disks| services.contains(&disks.service))
            .collect();
        if mounted.is_empty() && disks.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let (volumes, nodes) =
            futures_util::join!(bound_volumes(cluster), cluster.list::<Node>(None));
        let volumes = match volumes {
            Ok(volumes) => volumes,
            Err(error) if error.is_refused() => return Ok(None),
            Err(error) => return Err(ApiError::from(error.into_problem("the PersistentVolumes"))),
        };
        let nodes = nodes
            .map_err(|e| read_problem(e, "the cluster's nodes", list_read("", "nodes", None)))?;
        let found: BTreeSet<&NodeWorkload> = volumes
            .iter()
            .filter(|(_, volume)| only_on(volume, name, &nodes))
            .filter_map(|(claim, _)| claim.split_once('/'))
            .flat_map(|(namespace, claim)| {
                let mounted = mounted
                    .iter()
                    .filter(move |(name, _)| name == claim)
                    .map(|(_, service)| service);
                let declared = disks
                    .iter()
                    .filter(move |disks| disks.has(claim))
                    .map(|disks| &disks.service);
                mounted
                    .chain(declared)
                    .filter(move |service| service.namespace == namespace)
            })
            .collect();
        Ok(Some(found.into_iter().cloned().collect()))
    }

    /// What runs on the node outside the projects and does not tolerate `taint`.
    fn system(&self, taint: &NodeTaint) -> Result<Vec<NodeWorkload>, ApiError> {
        let found: BTreeSet<NodeWorkload> = self
            .pods
            .iter()
            .filter(|pod| {
                let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
                let tolerations = pod.spec.as_ref().and_then(|s| s.tolerations.as_deref());
                !self.projects.contains(namespace)
                    && !tolerated(tolerations.unwrap_or_default(), taint)
            })
            .map(workload_of)
            .collect::<Result<_, _>>()?;
        Ok(found.into_iter().collect())
    }
}

fn workload_of(pod: &Pod) -> Result<NodeWorkload, ApiError> {
    let pod = ClusterPod::of(pod).map_err(|e| e.into_problem("the node's pods"))?;
    Ok(NodeWorkload::of(&pod))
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
        .filter_map(|pod| controller_as::<Job>(&pod.metadata))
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
            let cron_job = read.and_then(|job| controller_as::<CronJob>(&job.metadata));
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
fn controller_as<K: Resource>(meta: &ObjectMeta) -> Option<NodeWorkload> {
    let owner = controller_of(meta).filter(|o| owned_by::<K>(o))?;
    let namespace = meta.namespace.as_deref()?;
    Some(NodeWorkload::new(
        namespace,
        LocalObjectRef::of_owner(owner),
    ))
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
    Vec<Disks>,
) {
    let named = |resource: &ResourceRef, w: &ClusterWorkload| {
        let object = LocalObjectRef::new(&resource.group, &resource.kind, &w.name);
        NodeWorkload::new(&w.namespace, object)
    };
    let known: BTreeSet<NodeWorkload> = workloads
        .iter()
        .map(|(resource, w)| named(resource, w))
        .collect();
    let mut services = BTreeMap::new();
    let mut parents = BTreeMap::new();
    let mut disks = Vec::new();
    for (resource, mut workload) in workloads {
        if !projects.contains(&workload.namespace) {
            continue;
        }
        let this = named(&resource, &workload);
        if let Some(owner) = &workload.owner {
            let owner = NodeWorkload::new(&workload.namespace, owner.clone());
            if known.contains(&owner) {
                disks.extend(Disks::of(owner.clone(), &mut workload));
                parents.insert(this, owner);
                continue;
            }
        }
        disks.extend(Disks::of(this.clone(), &mut workload));
        let everywhere = !workload.tolerations.is_empty()
            && workload
                .tolerations
                .iter()
                .all(|list| goes_everywhere(list));
        let fixed = if everywhere {
            Some(ReservationFixed::Everywhere)
        } else if let Some(LocalObjectRef { kind, name, .. }) = workload.owner {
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
    (services, parents, disks)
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
    let cluster = cluster.as_ref();
    let Tainted { taints, own, .. } = Tainted::read(cluster, &name).await?;
    let (now, builder) = futures_util::join!(Now::read(cluster, &name), Builder::read(cluster));
    let (now, builder) = (now?, builder?);
    let here = now.here()?;
    let kept = builder.installed == Installed::Elsewhere;
    let reserved = taints_for(&taints, &own, Use::Chosen, kept);
    let others: Vec<&NodeTaint> = reserved
        .iter()
        .filter(|t| !reserves(t, &own) && !t.key.starts_with("node.kubernetes.io/"))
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
        limited: others.iter().any(|t| restricts(t)),
        others: others.into_iter().map(Taint::from).collect(),
        builds: builder.offered(is_for_builds(&taints)),
        services,
    }))
}

/// Refuses a node that has another taint with the key and effect of `wanted`: a node has one of a
/// key and effect, and this one is not Zeabur's to replace.
fn check_free(taints: &[NodeTaint], wanted: &NodeTaint) -> Result<(), ApiError> {
    let clash = taints
        .iter()
        .find(|t| t.key == wanted.key && t.effect == wanted.effect && !reserves(t, wanted));
    let Some(NodeTaint {
        key, value, effect, ..
    }) = clash
    else {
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

/// Works out the writes that keep the node for the chosen services or for builds, or open it to
/// all, and which services they restart; writes nothing.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/reservation/plan", tag = "cluster",
    operation_id = "planNodeReservation", request_body = ReservationRequest,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = ReservationPlan),
              Problems<400>,
              Problems<403>,
              Problems<404>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(request): Json<ReservationRequest>,
) -> Result<Json<ReservationPlan>, ApiError> {
    let mut plan = planned(&state, cluster.as_ref(), &name, request).await?;
    writes::review(cluster.as_ref(), &mut plan.writes).await?;
    Ok(Json(plan))
}

async fn planned(
    state: &AppState,
    cluster: &dyn Cluster,
    name: &str,
    request: ReservationRequest,
) -> Result<ReservationPlan, ApiError> {
    let tainted = Tainted::read(cluster, name).await?;
    let services = match request {
        ReservationRequest::Builds => {
            return plan_builds(state, cluster, name, &tainted).await;
        }
        ReservationRequest::All => None,
        ReservationRequest::Chosen { services } => Some(services),
    };
    let builder = Builder::read(cluster).await?;
    let kept = builder.installed == Installed::Elsewhere;
    let for_builds = kept && has_builds_label(tainted.node.metadata.labels.as_ref());
    let builds_anywhere = if builder.waits_without(name) {
        builds::settings_write(state, cluster, None).await?
    } else {
        None
    };
    let builds_move = builds_anywhere.is_some();
    let mut writes: Vec<ClusterWrite> = builds_anywhere.into_iter().collect();
    let Some(services) = services else {
        let taints = taints_for(&tainted.taints, &tainted.own, Use::All, kept);
        writes.extend(node_write(name, &tainted.node, &taints, for_builds));
        return Ok(ReservationPlan {
            writes,
            replaced: Vec::new(),
            stranded: Some(Vec::new()),
            still_allowed: Vec::new(),
            system: Vec::new(),
            builds_move,
        });
    };
    check_free(&tainted.taints, &tainted.own)?;
    let now = Now::read(cluster, name).await?;
    let chosen: BTreeSet<NodeWorkload> = services.into_iter().map(with_group).collect();
    let taints = taints_for(&tainted.taints, &tainted.own, Use::Chosen, kept);
    let changes = changes(&now.services, &chosen, &tainted.own, &taints)?;
    let mut replaced: Vec<ReplacedService> = Vec::new();
    let mut edited: BTreeSet<NodeWorkload> = BTreeSet::new();
    for (workload, write, stops) in edit(cluster, changes.edits).await? {
        edited.extend(write.is_some().then(|| workload.clone()));
        writes.extend(write);
        replaced.extend(stops.map(|stops| ReplacedService { workload, stops }));
    }
    writes.extend(node_write(name, &tainted.node, &taints, for_builds));
    let was_reserved = tainted.taints.iter().any(|t| reserves(t, &tainted.own));
    let left_out: BTreeSet<&NodeWorkload> = if was_reserved {
        edited.iter().collect()
    } else {
        now.services.keys().collect()
    };
    let left_out = left_out
        .into_iter()
        .filter(|service| !chosen.contains(service) && !changes.still_allowed.contains(service))
        .collect();
    Ok(ReservationPlan {
        writes,
        stranded: now.stranded(cluster, &left_out, name).await?,
        replaced,
        still_allowed: changes.still_allowed,
        system: if was_reserved {
            Vec::new()
        } else {
            now.system(&tainted.own)?
        },
        builds_move,
    })
}

/// The plan that keeps the node for builds and sends every build to such nodes. The tolerations of
/// the services it was reserved for stay: without that taint they do nothing.
async fn plan_builds(
    state: &AppState,
    cluster: &dyn Cluster,
    name: &str,
    tainted: &Tainted,
) -> Result<ReservationPlan, ApiError> {
    require_admin(cluster, "a node for builds", "it changes Zeabur Builder.").await?;
    let builder = Builder::read(cluster).await?;
    let refusal = if builder.installed != Installed::Here {
        Some("Install Zeabur Builder under Cluster components first, then keep a node for builds.")
    } else if builder.nodes < 2 {
        Some("This is the only node, and services need one. Add another node first.")
    } else {
        None
    };
    if let Some(detail) = refusal {
        return Err(ApiError::from(Problem::new(Kind::BadRequest, detail)));
    }
    builds::check_labels(cluster, tainted.node.metadata.labels.as_ref()).await?;
    let own = builds_taint();
    check_free(&tainted.taints, &own)?;
    let taints = taints_for(&tainted.taints, &tainted.own, Use::Builds, false);
    let now = Now::read(cluster, name).await?;
    let may = |found: &Found, taints: &[NodeTaint]| admitted(&found.tolerations, taints);
    let left_out = (now.services.iter())
        .filter(|(_, found)| may(found, &tainted.taints) && !may(found, &taints))
        .map(|(workload, _)| workload)
        .collect();
    let settings = builds::settings_write(state, cluster, Some(&taints)).await?;
    Ok(ReservationPlan {
        builds_move: settings.is_some(),
        writes: node_write(name, &tainted.node, &taints, true)
            .into_iter()
            .chain(settings)
            .collect(),
        replaced: Vec::new(),
        stranded: now.stranded(cluster, &left_out, name).await?,
        still_allowed: (now.services.iter())
            .filter(|(_, found)| may(found, &taints))
            .map(|(workload, _)| workload.clone())
            .collect(),
        system: if is_for_builds(&tainted.taints) {
            Vec::new()
        } else {
            now.system(&own)?
        },
    })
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
    services: &BTreeMap<NodeWorkload, Found>,
    chosen: &BTreeSet<NodeWorkload>,
    own: &NodeTaint,
    taints: &[NodeTaint],
) -> Result<Changes, ApiError> {
    if let Some(unknown) = chosen.iter().find(|w| !services.contains_key(w)) {
        return Err(refused(unknown, "is not a service of a project"));
    }
    let mut out = Changes {
        edits: Vec::new(),
        still_allowed: Vec::new(),
    };
    for (workload, found) in services {
        let chosen = chosen.contains(workload);
        let drop = if chosen {
            &[][..]
        } else {
            slice::from_ref(own)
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

/// `service` as a person sent it, with the group of its kind among those they can choose.
fn with_group(service: NodeWorkload) -> NodeWorkload {
    let group = kinds()
        .into_iter()
        .find(|resource| resource.kind == service.kind)
        .map_or_else(String::new, |resource| resource.group);
    NodeWorkload { group, ..service }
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
                ..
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
                    edit.resource.target(namespace, name),
                    Write::patch(read.metadata.uid.as_deref(), operations),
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

/// The write that gives the node `taints`, and the label of a node for builds or not; `None` when
/// it is so already.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn node_write(
    name: &str,
    node: &DynamicObject,
    taints: &[NodeTaint],
    for_builds: bool,
) -> Option<ClusterWrite> {
    let operations = change_node(&json!(node), taints, for_builds)?;
    Some(ClusterWrite::new(
        super::maintenance::node_target(name),
        Write::patch(node.metadata.uid.as_deref(), operations),
    ))
}

/// Why `write` is not one a reservation of the node `name` makes.
fn out_of_scope(name: &str, write: &ClusterWrite) -> Option<&'static str> {
    let target = &write.target;
    if builds::is_settings(write) {
        return None;
    }
    if !matches!(write.write, Write::Patch { .. }) {
        return Some("a reservation only patches");
    }
    let made = (target.resource.is("", "nodes") && target.name == name)
        || kinds()
            .iter()
            .any(|kind| target.resource.is(&kind.group, &kind.resource));
    (!made).then_some("a reservation writes the node and services")
}

/// Sends the writes of a plan in order. When one fails, the ones before it stay: tolerations come
/// before the taint and change nothing without it, and builds are sent only to a node that is
/// ready for them.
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
    if apply.writes.iter().any(builds::is_settings) {
        require_admin(
            cluster.as_ref(),
            "a node for builds",
            "it changes Zeabur Builder.",
        )
        .await?;
    }
    writes::apply(&state, &cluster, apply.writes).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
