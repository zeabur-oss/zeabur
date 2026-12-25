//! What a project and the cluster are missing ([`zeabur_gaps`]), each finding with the guidance
//! it rests on and its fix.
//!
//! # Shape
//!
//! Gaps are their own read, not part of the project document: the rules need two cluster-wide
//! facts (whether Gateway API serves a Gateway, and which `IngressClasses` belong to a retired
//! controller) that change rarely and that a polled document should not pay for every few
//! seconds. Each gap carries its fix ([`Fix`](zeabur_model::Fix)): what to change, on which object
//! and to which values, which the web interface turns into a plan or into the form that asks for
//! what the plan needs.
//!
//! The cluster-wide facts are read as the person. Someone who may not list `IngressClasses` or
//! Gateways gets the rules that do not need them, and the refused reads are named in
//! `unreadable`; a missing Gateway API (not served) is not a refusal.
//!
//! Diagnoses (what is going wrong with a service right now) are not gaps: they ride on each
//! service in the project document, see [`crate::projects`].

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::isolation::{PLATFORM_LABEL, PROJECT_POLICY, STORE_FENCES};
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::Status;
use zeabur_gaps::{
    BUILTIN, ClusterTraits, GatewayRef, IngressClassFact, Input, NamespaceFact, OpenStore,
    ProjectPolicy, cluster_gaps, databases_without_operator, evaluate, pod_security_warn,
    policies_not_enforced, retired_classes, suggest_memory_by_use,
};
use zeabur_kube::k8s_openapi::api::networking::v1::IngressClass;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, DynamicObject, ResourceRef};
use zeabur_model::http_route::HttpRoute;
use zeabur_model::{Gap, GapGroup, GapRule, SkippedSuggestions};

use crate::cluster::modules;
use crate::error::{ApiError, Problems, get_read, list_of, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// What a project or the cluster is missing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GapList {
    /// The findings: warnings first, then by rule and subject.
    pub items: Vec<ListedGap>,
    /// Reads the person was refused; rules that need them did not run on their facts.
    pub errors: Vec<Status>,
}

/// One finding, and where it is listed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListedGap {
    /// The finding.
    #[serde(flatten)]
    pub gap: Gap,
    /// What acting on it avoids, or `broken` when it is a problem of now.
    pub group: GapGroup,
    /// What a person skips the rule for, as `Kind/name`: the service, else the object.
    pub about: String,
    /// A person skipped it for the project.
    pub skipped: bool,
}

impl ListedGap {
    fn new(gap: Gap, skips: &SkippedSuggestions) -> Self {
        Self {
            group: gap.rule.group(),
            about: gap.about(),
            skipped: skips.contains(&gap),
            gap,
        }
    }
}

/// The cluster-wide facts the rules need, and the refused reads.
struct Facts {
    classes: Vec<IngressClassFact>,
    /// `None` when the person may not list them.
    gateways: Option<Vec<GatewayRef>>,
    unreadable: Vec<Status>,
}

fn ingress_classes() -> ResourceRef {
    ResourceRef::new("networking.k8s.io", "v1", "ingressclasses", "IngressClass")
}

async fn facts(cluster: &dyn Cluster) -> Result<Facts, ApiError> {
    let mut unreadable = Vec::new();
    let classes = ingress_class_facts(cluster, &mut unreadable).await?;
    // Refused (`None`): the rules run as if no Gateway were served and none says one is
    // missing; the plan names the refusal when a route is written.
    let gateways = cluster
        .gateways()
        .await
        .map_err(|other| ApiError::from(other.into_problem("Gateways")))?;
    Ok(Facts {
        classes,
        gateways,
        unreadable,
    })
}

/// The cluster's `IngressClasses`; a refusal is added to `unreadable` and gives none.
pub(crate) async fn ingress_class_facts(
    cluster: &dyn Cluster,
    unreadable: &mut Vec<Status>,
) -> Result<Vec<IngressClassFact>, ApiError> {
    let resource = ingress_classes();
    Ok(match cluster.list_objects(&resource, None).await {
        Ok(objects) => class_facts(&objects.unwrap_or_default(), unreadable),
        Err(error) => {
            let refusal = error
                .into_unreadable(resource.listed_in(None))
                .map_err(|other| ApiError::from(other.into_problem("IngressClasses")))?;
            unreadable.push(refusal.into());
            Vec::new()
        }
    })
}

/// The facts of `objects`, read as `IngressClasses`. One that does not read, or names no
/// controller, is added to `unreadable` and gives none.
#[expect(
    clippy::disallowed_types,
    reason = "the generic list of IngressClasses, each read as its kind"
)]
fn class_facts(objects: &[DynamicObject], unreadable: &mut Vec<Status>) -> Vec<IngressClassFact> {
    let mut out = Vec::new();
    for object in objects {
        let class = match zeabur_modules::try_parsed::<IngressClass>(object) {
            Ok(class) => class,
            Err(error) => {
                unreadable.push(error.status());
                continue;
            }
        };
        let name = class.metadata.name.unwrap_or_default();
        match class.spec.and_then(|s| s.controller) {
            Some(controller) => out.push(IngressClassFact { name, controller }),
            None => unreadable.push(Status::required_field(
                "networking.k8s.io/v1",
                "IngressClass",
                &name,
                "spec.controller",
            )),
        }
    }
    out
}

/// What a project is missing, by the built-in rules, each with its citations and fix.
#[utoipa::path(get, path = "/api/v1/projects/{project}/gaps", tag = "projects",
    operation_id = "listProjectGaps",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = GapList), Problems<403>))]
pub(crate) async fn project(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<GapList>, ApiError> {
    let cluster = cluster.as_ref();
    let namespace = ResourceRef::new("", "v1", "namespaces", "Namespace");
    let (objects, facts, namespace, distribution_ignores) = futures_util::join!(
        cluster.namespace_objects(&project),
        facts(cluster),
        cluster.get_object(&namespace, None, &project),
        distribution_ignores_policies(cluster),
    );
    let objects = objects
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?;
    let facts = facts?;
    let http_routes = objects.http_routes.clone();
    let (snapshot, mut unreadable) = crate::projects::snapshot(objects, (state.clock)());
    // A refused list leaves `snapshot.services` empty; it says nothing about which exist.
    let services_readable = !unreadable.iter().any(|u| u.resource() == "services");
    let projection = zeabur_graph::project(&snapshot);
    let namespace = match namespace {
        Ok(found) => found.map_or_default(|n| n.metadata),
        Err(error) => {
            let denied = get_read("", "namespaces", None, &project);
            let refusal = error
                .into_unreadable(denied)
                .map_err(|other| ApiError::from(other.into_problem("Namespace")))?;
            unreadable.push(refusal.into());
            ObjectMeta::default()
        }
    };
    let mut found = module_findings(
        cluster,
        &crate::cluster::catalog::current(&state).await.components,
        &project,
        &snapshot,
        &projection,
        &http_routes,
        &mut unreadable,
    )
    .await?;
    let labels = namespace.labels.unwrap_or_default();
    let adopted = labels.contains_key(LABEL_PROJECT);
    let rests_on_policies = |gap: &Gap| {
        matches!(
            gap.rule,
            GapRule::NoNetworkPolicy | GapRule::BlockedConnection | GapRule::DnsEgress
        )
    };
    // Kubernetes audits a refused read, so `kube-system` is read only when its answer can change
    // the list. A person who may not read it learns nothing of what it declares.
    let unenforced = distribution_ignores
        || ((adopted || found.iter().any(rests_on_policies)) && {
            let system = ResourceRef::new("", "v1", "namespaces", "Namespace");
            let system = cluster.get_object(&system, None, "kube-system").await;
            let annotations = system.ok().flatten().and_then(|n| n.metadata.annotations);
            declares_no_enforcement(annotations.as_ref())
        });
    if unenforced {
        // No policy blocks or protects anything there, whatever the objects say.
        found.retain(|gap| !rests_on_policies(gap));
    }
    if adopted {
        found.extend(pod_security_warn(&project, &labels));
        found.extend(unenforced.then(|| policies_not_enforced(&project)));
    }
    let workloads_incomplete = unreadable.iter().any(|u| {
        matches!(
            u.resource().split('.').next(),
            Some("pods" | "deployments" | "statefulsets" | "daemonsets" | "jobs" | "cronjobs")
        )
    });
    let traits = ClusterTraits {
        workloads_incomplete,
        delayed_classes: delayed_classes(cluster, &snapshot, &mut unreadable).await?,
        retired_ingress_classes: retired_classes(&facts.classes),
        gateways: facts.gateways,
    };
    let mut gaps = evaluate(
        &BUILTIN,
        &Input {
            project: &projection,
            snapshot: &snapshot,
            http_routes: &http_routes,
            services_readable,
            cluster: &traits,
        },
        found,
    );
    suggest_measured_memory(cluster, &project, &projection, &mut gaps).await;
    unreadable.extend(facts.unreadable);
    let skips = SkippedSuggestions::from_annotations(namespace.annotations.as_ref());
    Ok(Json(GapList {
        items: gaps
            .into_iter()
            .map(|gap| ListedGap::new(gap, &skips))
            .collect(),
        errors: unreadable,
    }))
}

/// Gives the memory limits that `gaps` suggest the use of now, read only when one is missing.
/// Without metrics-server the starting values stay, and say that nothing measured them.
async fn suggest_measured_memory(
    cluster: &dyn Cluster,
    project: &str,
    projection: &zeabur_model::Project,
    gaps: &mut [Gap],
) {
    if !gaps.iter().any(|gap| gap.rule == GapRule::ResourceLimits) {
        return;
    }
    let used = memory_used(cluster, project).await;
    suggest_memory_by_use(gaps, |workload, container| {
        let service = projection
            .services
            .iter()
            .find(|s| s.workload.kind == workload.kind && s.workload.name == workload.name)?;
        let pods = service.pods.iter();
        pods.filter_map(|pod| used.get(&(pod.name.clone(), container.to_owned())))
            .max()
            .copied()
    });
}

/// The memory each container of each pod uses now, in bytes. Empty when nothing measures it.
async fn memory_used(cluster: &dyn Cluster, project: &str) -> BTreeMap<(String, String), u64> {
    use zeabur_modules::metrics_server::{POD_METRICS, pod_usage};
    let read = modules::read_metrics(cluster, &POD_METRICS, Some(project)).await;
    let samples = modules::measured(read, |objects| {
        Ok(pod_usage(&zeabur_modules::try_parsed_all(objects)?))
    });
    samples
        .into_iter()
        .flatten()
        .flat_map(|pod| {
            pod.containers.into_iter().filter_map(move |container| {
                let bytes = zeabur_core::quantity::bytes(&container.memory)?;
                Some(((pod.pod.clone(), container.name), bytes))
            })
        })
        .collect()
}

/// A bound claim or a normal scheduler path needs no extra cluster read.
async fn delayed_classes(
    cluster: &dyn Cluster,
    snapshot: &zeabur_graph::Snapshot,
    unreadable: &mut Vec<Status>,
) -> Result<BTreeSet<String>, ApiError> {
    use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
    if !snapshot
        .persistent_volume_claims
        .iter()
        .any(|p| p.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Pending"))
        || !zeabur_graph::workloads(snapshot)
            .iter()
            .any(|w| w.pod_spec().is_some_and(|p| p.node_name.is_some()))
    {
        return Ok(BTreeSet::new());
    }
    let classes = match cluster.list::<StorageClass>(None).await {
        Ok(list) => list,
        Err(e) => {
            unreadable.push(
                e.into_unreadable(list_of::<StorageClass>(None))
                    .map_err(|e| ApiError::from(e.into_problem("StorageClasses")))?
                    .into_status(),
            );
            return Ok(BTreeSet::new());
        }
    };
    Ok(classes
        .into_iter()
        .filter(|c| c.volume_binding_mode.as_deref() == Some("WaitForFirstConsumer"))
        .filter_map(|c| c.metadata.name)
        .collect())
}

/// The gaps the modules find in `project`: NetworkPolicy blocking a connection the
/// project's variables imply, services no NetworkPolicy protects, claims or databases no
/// backup schedule covers, and databases without an operator or a backup. Their reads are the
/// person's; a refused read is named in `unreadable` and its rule has nothing to say.
async fn module_findings(
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    snapshot: &zeabur_graph::Snapshot,
    projection: &zeabur_model::Project,
    http_routes: &[HttpRoute],
    unreadable: &mut Vec<Status>,
) -> Result<Vec<Gap>, ApiError> {
    let mut found = Vec::new();
    if let Some(facts) = crate::projects::network_policy::read(
        cluster,
        snapshot,
        &projection.connections,
        unreadable,
    )
    .await?
    {
        use zeabur_modules::network_policy::{self, Exposed};
        let reachability = network_policy::reachability(facts.input());
        found.extend(network_policy::dns_gaps(&reachability));
        found.extend(network_policy::gaps(
            project,
            &reachability,
            &facts.workloads,
        ));
        let (routed, published) = crate::projects::network_policy::exposed(projection, http_routes);
        found.extend(network_policy::unprotected(
            facts.input(),
            Exposed {
                routed: &routed,
                published: &published,
            },
        ));
    }
    // Without the claims nothing is known of their backups; `unreadable` names the refusal.
    if !unreadable
        .iter()
        .any(|u| u.resource() == "persistentvolumeclaims")
    {
        let backups = crate::projects::backups::read(cluster, catalogue, project).await?;
        let installed = |module: &str| {
            backups
                .providers
                .iter()
                .any(|p| p.module == module && p.error.is_none())
        };
        found.extend(zeabur_modules::backups::gaps(
            &backups.coverage,
            zeabur_modules::backups::Installed {
                k8up: installed("k8up"),
                velero: installed("velero"),
            },
            |claim| claim_owner(projection, claim),
        ));
        let claims: Vec<&str> = zeabur_modules::backups::unscheduled(&backups.coverage)
            .into_iter()
            .filter(|c| c.target.kind == zeabur_modules::backups::TargetKind::Volume)
            .map(|c| c.target.name.as_str())
            .collect();
        found.extend(databases_without_operator(projection, &claims));
        unreadable.extend(backups.errors);
    }
    found.extend(longhorn_findings(cluster, project, snapshot, projection).await?);
    Ok(found)
}

/// The rules `degraded-volume` and `faulted-volume` on the project's claims. A refused read of
/// PersistentVolumes or of `longhorn-system` gives no finding and no error: the rule is only for
/// people who may read them.
async fn longhorn_findings(
    cluster: &dyn Cluster,
    project: &str,
    snapshot: &zeabur_graph::Snapshot,
    projection: &zeabur_model::Project,
) -> Result<Vec<Gap>, ApiError> {
    use zeabur_modules::longhorn;
    let mut bound = Vec::new();
    for claim in &snapshot.persistent_volume_claims {
        let (Some(name), Some(volume)) = (
            claim.metadata.name.as_deref(),
            claim.spec.as_ref().and_then(|s| s.volume_name.as_deref()),
        ) else {
            continue;
        };
        match crate::projects::storage::persistent_volume(cluster, volume).await {
            Ok(Some(found)) => bound.push((name, found)),
            Ok(None) => {}
            Err(error) => {
                if !error.is_refused() {
                    return Err(ApiError::from(error.into_problem("persistentvolumes")));
                }
                break;
            }
        }
    }
    let volumes: Vec<_> = bound.iter().map(|(_, pv)| pv.clone()).collect();
    let longhorn = crate::projects::storage::longhorn_volumes(cluster, &volumes).await?;
    let claims: Vec<longhorn::ClaimVolume> = bound
        .iter()
        .filter_map(|(claim, pv)| {
            Some(longhorn::ClaimVolume {
                claim: (*claim).to_owned(),
                volume: longhorn.get(pv.metadata.name.as_deref()?)?.clone(),
                owners: longhorn::claim_owners(projection, claim),
            })
        })
        .collect();
    Ok(longhorn::gaps(project, &claims))
}

/// The first workload that mounts the claim `name`, as the project's attribution says.
fn claim_owner(project: &zeabur_model::Project, name: &str) -> Option<zeabur_model::WorkloadRef> {
    project
        .resources
        .iter()
        .find(|r| r.kind == zeabur_model::ResourceKind::PersistentVolumeClaim && r.name == name)
        .and_then(|r| r.attribution.owners.first().cloned())
}

/// Whether the annotations of `kube-system`, where a cluster administrator declares it, say that
/// the network plugin ignores NetworkPolicies.
fn declares_no_enforcement(system: Option<&BTreeMap<String, String>>) -> bool {
    system
        .and_then(|annotations| annotations.get("zeabur.com/network-policy-enforcement"))
        .is_some_and(|value| value == "disabled")
}

/// Whether the distribution's network plugin ignores NetworkPolicies. Kubernetes lists the objects
/// either way. Every signed-in person may read the version.
async fn distribution_ignores_policies(cluster: &dyn Cluster) -> bool {
    cluster
        .version()
        .await
        .is_ok_and(|version| crate::cluster::distribution(&version).as_deref() == Some("kubesolo"))
}

/// The cluster's namespaces and which hold the project policy, and every NetworkPolicy as
/// `namespace/name`. A refused read is added to `unreadable` and gives none.
async fn namespace_facts(
    cluster: &dyn Cluster,
    unreadable: &mut Vec<Status>,
) -> Result<(Vec<NamespaceFact>, Option<BTreeSet<String>>), ApiError> {
    let namespaces = ResourceRef::new("", "v1", "namespaces", "Namespace");
    let policies = ResourceRef::new(
        "networking.k8s.io",
        "v1",
        "networkpolicies",
        "NetworkPolicy",
    );
    let (found, isolated) = futures_util::future::join(
        cluster.list_metadata(&namespaces, None),
        cluster.list_metadata(&policies, None),
    )
    .await;
    let mut read =
        |resource: &ResourceRef, answer: Result<Option<Vec<_>>, ClusterError>| match answer {
            Ok(list) => Ok(Some(list.unwrap_or_default())),
            Err(error) => {
                let refusal = error
                    .into_unreadable(resource.listed_in(None))
                    .map_err(|other| ApiError::from(other.into_problem(&resource.kind)))?;
                unreadable.push(refusal.into());
                Ok::<_, ApiError>(None)
            }
        };
    let (found, isolated) = (read(&namespaces, found)?, read(&policies, isolated)?);
    let every = isolated.as_ref().map(|policies| {
        policies
            .iter()
            .filter_map(|p| {
                Some(format!(
                    "{}/{}",
                    p.namespace.as_deref()?,
                    p.name.as_deref()?
                ))
            })
            .collect()
    });
    let Some(found) = found else {
        return Ok((Vec::new(), every));
    };
    let system = found
        .iter()
        .find(|meta| meta.name.as_deref() == Some("kube-system"));
    let unenforced = declares_no_enforcement(system.and_then(|meta| meta.annotations.as_ref()))
        || distribution_ignores_policies(cluster).await;
    if !unenforced && isolated.is_none() {
        return Ok((Vec::new(), every));
    }
    let isolated: BTreeSet<&str> = isolated
        .iter()
        .flatten()
        .filter(|p| p.name.as_deref() == Some(PROJECT_POLICY))
        .filter_map(|p| p.namespace.as_deref())
        .collect();
    let facts = found
        .iter()
        .filter_map(|meta| {
            let name = meta.name.clone()?;
            let labels = meta.labels.as_ref();
            Some(NamespaceFact {
                project: labels.is_some_and(|l| l.contains_key(LABEL_PROJECT)),
                platform: labels
                    .is_some_and(|l| l.get(PLATFORM_LABEL).map(String::as_str) == Some("true")),
                project_policy: if unenforced {
                    ProjectPolicy::Unenforced
                } else if isolated.contains(name.as_str()) {
                    ProjectPolicy::Present
                } else {
                    ProjectPolicy::Missing
                },
                name,
            })
        })
        .collect();
    Ok((facts, every))
}

/// The stores from Zeabur Catalog that are installed without their policy, when Zeabur runs in
/// the cluster (its pods are what the policy admits). A store is installed when its Service is
/// there; a refused read is added to `unreadable` and gives none.
async fn open_stores(
    cluster: &dyn Cluster,
    state: &AppState,
    policies: Option<&BTreeSet<String>>,
    unreadable: &mut Vec<Status>,
) -> Vec<OpenStore> {
    let (Some(_), Some(policies)) = (&state.settings.namespace, policies) else {
        return Vec::new();
    };
    let services = ResourceRef::new("", "v1", "services", "Service");
    let mut open = Vec::new();
    for fence in STORE_FENCES {
        if policies.contains(&format!("{}/{}", fence.namespace, fence.policy)) {
            continue;
        }
        match cluster
            .list_metadata(&services, Some(fence.namespace))
            .await
        {
            Ok(found) => {
                if found
                    .unwrap_or_default()
                    .iter()
                    .any(|meta| meta.name.as_deref() == Some(fence.service))
                {
                    open.push(OpenStore { fence });
                }
            }
            Err(error) => {
                if let Ok(refusal) =
                    error.into_unreadable(services.listed_in(Some(fence.namespace)))
                {
                    unreadable.push(refusal.into());
                }
            }
        }
    }
    open
}

/// What the cluster itself is missing, apart from any project: an IngressClass served by a
/// retired controller, a project namespace without its NetworkPolicy, and a store from Zeabur
/// Catalog that every pod can query.
#[utoipa::path(get, path = "/api/v1/cluster/gaps", tag = "cluster",
    operation_id = "listClusterGaps",
    responses((status = 200, body = GapList), Problems<403>))]
pub(crate) async fn cluster(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<GapList>, ApiError> {
    let cluster = cluster.as_ref();
    let mut facts = facts(cluster).await?;
    let (namespaces, policies) = namespace_facts(cluster, &mut facts.unreadable).await?;
    let stores = open_stores(cluster, &state, policies.as_ref(), &mut facts.unreadable).await;
    Ok(Json(GapList {
        items: cluster_gaps(&facts.classes, &namespaces, &stores)
            .into_iter()
            .map(|gap| ListedGap::new(gap, &SkippedSuggestions::default()))
            .collect(),
        errors: facts.unreadable,
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn class(name: &str, spec: &serde_json::Value) -> DynamicObject {
        serde_json::from_value(json!({
            "apiVersion": "networking.k8s.io/v1",
            "kind": "IngressClass",
            "metadata": {"name": name},
            "spec": spec,
        }))
        .unwrap()
    }

    #[test]
    fn an_ingress_class_that_does_not_read_is_unreadable_not_dropped() {
        let objects = [
            class("nginx", &json!({"controller": "k8s.io/ingress-nginx"})),
            class("odd", &json!({"controller": 7})),
            class("bare", &json!({})),
        ];
        let mut unreadable = Vec::new();
        let facts = class_facts(&objects, &mut unreadable);
        assert_eq!(
            facts,
            [IngressClassFact {
                name: "nginx".to_owned(),
                controller: "k8s.io/ingress-nginx".to_owned(),
            }]
        );
        let named: Vec<_> = unreadable
            .iter()
            .filter_map(|s| Some(s.details.as_ref()?.name.clone()))
            .collect();
        assert_eq!(named, ["odd", "bare"]);
    }
}
