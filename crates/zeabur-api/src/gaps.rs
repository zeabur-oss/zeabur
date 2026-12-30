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
use zeabur_catalog::api::ComponentFile;
use zeabur_catalog::format::common::WorkloadKind;
use zeabur_catalog::format::component::HelmRelease;
use zeabur_catalog::format::input::{Input as ChartInput, InputValue, Scalar};
use zeabur_catalog::format::values::Values;
use zeabur_catalog_engine::inputs::lookup;
use zeabur_catalog_engine::objects::{CHART_NAMESPACE, COMPONENT, MANAGED_BY, MANAGED_BY_ZEABUR};
use zeabur_core::isolation::{
    PLATFORM_LABEL, PROJECT_POLICY, STORE_FENCES, StoreFence, matches_store_policy,
};
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Denied, Status};
use zeabur_gaps::{
    BUILTIN, ClusterTraits, GatewayRef, IngressClassFact, Input, NamespaceFact, OpenStore,
    ProjectPolicy, SERVER_SETTINGS, ServerSetting, cluster_gaps, evaluate, pod_security_warn,
    policies_not_enforced,
};
use zeabur_kube::helm_controller::helmchartconfigs::HelmChartConfig;
use zeabur_kube::helm_controller::helmcharts::HelmChart;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
use zeabur_kube::k8s_openapi::api::core::v1::{Node, PodSpec};
use zeabur_kube::k8s_openapi::api::networking::v1::{IngressClass, NetworkPolicy};
use zeabur_kube::k8s_openapi::api::rbac::v1::ClusterRole;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, DynamicObject, ResourceRef};
use zeabur_model::kernel::builder::{BuilderRole, ClusterRoleBinding, RoleBinding};
use zeabur_model::node_match::selector_matches;
use zeabur_model::tolerations::tolerated;
use zeabur_model::{Gap, GapGroup, GapRule, SkippedSuggestions};

use crate::cluster::build_permissions;
use crate::error::{ApiError, Problems, get_read, list_of, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// What a project or the cluster is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GapList {
    /// The findings: warnings first, then by rule and subject.
    pub items: Vec<ListedGap>,
    /// Reads the person was refused; rules that need them did not run on their facts.
    pub errors: Vec<Status>,
}

/// One finding, and where it is listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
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

fn ingress_classes() -> ResourceRef {
    ResourceRef::new("networking.k8s.io", "v1", "ingressclasses", "IngressClass")
}

/// The Gateways of every namespace. `None` when the person may not list them: no rule says then
/// that one is missing, and the plan names the refusal when a route is written.
async fn gateways(cluster: &dyn Cluster) -> Result<Option<Vec<GatewayRef>>, ApiError> {
    cluster
        .gateways()
        .await
        .map_err(|other| ApiError::from(other.into_problem("Gateways")))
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
    let (objects, gateways, namespace, distribution_ignores) = futures_util::join!(
        cluster.namespace_objects(&project),
        gateways(cluster),
        cluster.get_object(&namespace, None, &project),
        distribution_ignores_policies(cluster),
    );
    let objects = objects
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?;
    let gateways = gateways?;
    let http_routes = objects.http_routes.clone();
    let now = (state.clock)();
    let (snapshot, mut unreadable) = crate::projects::snapshot(objects, now);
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
        now,
        cluster,
        &crate::cluster::catalog::current(&state).await.components,
        &project,
        &snapshot,
        &projection,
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
    let traits = ClusterTraits {
        workloads_incomplete: crate::projects::workloads_unread(&unreadable),
        gateways,
    };
    let gaps = evaluate(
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
    let skips = SkippedSuggestions::from_annotations(namespace.annotations.as_ref());
    Ok(Json(GapList {
        items: gaps
            .into_iter()
            .map(|gap| ListedGap::new(gap, &skips))
            .collect(),
        errors: unreadable,
    }))
}

/// The gaps the modules find in `project`: NetworkPolicy blocking a connection the
/// project's variables imply, services that no NetworkPolicy isolates, and claims or databases that
/// no backup schedule covers. Their reads are the person's; a refused read is named in `unreadable`
/// and its rule has nothing to say.
async fn module_findings(
    now: zeabur_kube::k8s_openapi::jiff::Timestamp,
    cluster: &dyn Cluster,
    catalogue: &[zeabur_catalog::Component],
    project: &str,
    snapshot: &zeabur_graph::Snapshot,
    projection: &zeabur_model::Project,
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
        use zeabur_modules::network_policy;
        let reachability = network_policy::reachability(facts.input());
        found.extend(network_policy::dns_gaps(&reachability));
        found.extend(network_policy::gaps(&reachability, &facts.workloads));
        found.extend(network_policy::unprotected(project, &reachability));
    }
    // Without the claims nothing is known of their backups; `unreadable` names the refusal.
    if !unreadable
        .iter()
        .any(|u| u.resource() == "persistentvolumeclaims")
    {
        let backups = crate::projects::backups::read(cluster, catalogue, project, now).await?;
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
        unreadable.extend(backups.errors);
    }
    found.extend(longhorn_findings(cluster, project, snapshot, projection).await?);
    found.extend(build_findings(now, cluster, project).await?);
    Ok(found)
}

/// The rule `build-not-deleted` on the project's Builds. Without Zeabur Builder's API, or the
/// right to list Builds, there is no finding.
async fn build_findings(
    now: zeabur_kube::k8s_openapi::jiff::Timestamp,
    cluster: &dyn Cluster,
    project: &str,
) -> Result<Vec<Gap>, ApiError> {
    use zeabur_modules::{Reading, zeabur_builder};
    let read =
        crate::cluster::modules::read_in(cluster, &zeabur_builder::BUILDS, Some(project)).await;
    match read.map_err(|e| ApiError::from(e.into_problem("Builds")))? {
        Reading::Objects(objects) => {
            // One that does not read is told where the service's builds are.
            let builds: Vec<_> = objects
                .iter()
                .filter_map(|o| zeabur_modules::try_parsed(o).ok())
                .collect();
            Ok(zeabur_builder::gaps(&builds, now))
        }
        Reading::NotInstalled(_) | Reading::Refused(_) => Ok(Vec::new()),
    }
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
    let policies_read = isolated.is_some();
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
                } else if !policies_read {
                    ProjectPolicy::Unknown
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

async fn builds_permission(
    cluster: &dyn Cluster,
    namespaces: &[NamespaceFact],
    errors: &mut Vec<Status>,
) -> Option<Gap> {
    if !namespaces.iter().any(|n| n.project) {
        return None;
    }
    let BuilderRole::Known(controller) = suggestion_read(
        build_permissions::builder_role(cluster).await,
        list_of::<ClusterRole>(None),
        errors,
    )?
    else {
        return None;
    };
    let bindings = suggestion_read(
        cluster.list::<RoleBinding>(None).await,
        list_of::<RoleBinding>(None),
        errors,
    )?;
    let projects = namespaces
        .iter()
        .filter(|n| n.project)
        .map(|n| n.name.as_str())
        .collect();
    let missing = build_permissions::missing(&controller, projects, &bindings);
    if missing.is_empty() {
        return None;
    }
    let everywhere = suggestion_read(
        cluster.list::<ClusterRoleBinding>(None).await,
        list_of::<ClusterRoleBinding>(None),
        errors,
    )?
    .iter()
    .any(|b| controller.allowed_everywhere_by(b));
    zeabur_gaps::builds_permission(&controller.role, &missing, everywhere)
}

/// Whether the policy of `fence` says what Zeabur, in the namespace `zeabur`, writes; also when it
/// was deleted since it was listed. A refused read is the error, where there is one to show.
async fn has_zeaburs_policy(
    cluster: &dyn Cluster,
    fence: &StoreFence,
    zeabur: &str,
) -> Result<bool, Option<Status>> {
    let policies = ResourceRef::of::<NetworkPolicy>();
    let found = cluster
        .find_object(&policies, Some(fence.namespace), fence.policy)
        .await
        .map_err(|error| {
            let read = policies.listed_in(Some(fence.namespace));
            error.into_unreadable(read).ok().map(Into::into)
        })?;
    let spec = found
        .map(|found| zeabur_modules::try_parsed::<NetworkPolicy>(&found))
        .transpose()
        .map_err(|error| Some(error.status()))?
        .map(|policy| policy.spec);
    Ok(spec.is_none_or(|spec| matches_store_policy(fence, zeabur, spec.as_ref())))
}

/// The stores from Zeabur Catalog that are installed without the policy Zeabur writes, when Zeabur
/// runs in the cluster (its pods are what the policy admits). A store is installed when its
/// Service is there; a refused read is added to `unreadable` and gives none.
async fn open_stores(
    cluster: &dyn Cluster,
    state: &AppState,
    policies: Option<&BTreeSet<String>>,
    unreadable: &mut Vec<Status>,
) -> Vec<OpenStore> {
    let (Some(zeabur), Some(policies)) = (&state.settings.namespace, policies) else {
        return Vec::new();
    };
    let services = ResourceRef::new("", "v1", "services", "Service");
    let mut open = Vec::new();
    for fence in STORE_FENCES {
        let other_policy = policies.contains(&format!("{}/{}", fence.namespace, fence.policy));
        if other_policy {
            match has_zeaburs_policy(cluster, &fence, zeabur).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(refusal) => {
                    unreadable.extend(refusal);
                    continue;
                }
            }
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
                    open.push(OpenStore {
                        fence,
                        other_policy,
                    });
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

// The DaemonSet controller adds these tolerations to the pod.
fn daemon_tolerates(key: &str, effect: &str, pod: &PodSpec) -> bool {
    match key.strip_prefix("node.kubernetes.io/") {
        Some("not-ready" | "unreachable") => effect == "NoExecute",
        Some("disk-pressure" | "memory-pressure" | "pid-pressure" | "unschedulable") => {
            effect == "NoSchedule"
        }
        Some("network-unavailable") => effect == "NoSchedule" && pod.host_network == Some(true),
        _ => false,
    }
}

fn eligible(node: &Node, pod: &PodSpec, daemon: bool) -> bool {
    let spec = node.spec.as_ref();
    if !crate::cluster::maintenance::is_ready(node)
        || node.metadata.deletion_timestamp.is_some()
        || spec.and_then(|s| s.unschedulable) == Some(true)
    {
        return false;
    }
    let empty = BTreeMap::new();
    let labels = node.metadata.labels.as_ref().unwrap_or(&empty);
    let name = node.metadata.name.as_deref().unwrap_or_default();
    let required = pod
        .affinity
        .as_ref()
        .and_then(|a| a.node_affinity.as_ref())
        .and_then(|a| {
            a.required_during_scheduling_ignored_during_execution
                .as_ref()
        });
    let tolerations = pod.tolerations.as_deref().unwrap_or_default();
    pod.node_name.as_deref().is_none_or(|n| n == name)
        && pod
            .node_selector
            .as_ref()
            .is_none_or(|selector| selector.iter().all(|(k, v)| labels.get(k) == Some(v)))
        && required.is_none_or(|selector| selector_matches(selector, labels, name))
        && spec
            .and_then(|s| s.taints.as_ref())
            .into_iter()
            .flatten()
            .all(|taint| {
                taint.effect == "PreferNoSchedule"
                    || tolerated(tolerations, taint)
                    || (daemon && daemon_tolerates(&taint.key, &taint.effect, pod))
            })
}

fn suggestion_read<T>(
    result: Result<T, ClusterError>,
    request: Denied,
    errors: &mut Vec<Status>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            if !error.is_not_found() {
                let status = error.into_unreadable(request).map_or_else(
                    |other| other.into_problem("cluster suggestions").to_status(),
                    Into::into,
                );
                errors.push(status);
            }
            None
        }
    }
}

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

async fn workload(
    cluster: &dyn Cluster,
    file: &ComponentFile,
    release: &HelmRelease,
    errors: &mut Vec<Status>,
) -> Option<(PodSpec, Option<i32>)> {
    let detectors = &file.declaration.detection.workloads;
    // Replica settings apply only to the Deployment when both modes are available.
    let detector = detectors
        .iter()
        .find(|d| d.kind == WorkloadKind::Deployment)
        .or_else(|| detectors.iter().find(|d| d.kind == WorkloadKind::DaemonSet))?;
    let namespace = release.namespace.as_str();
    let name = release.helm_name();
    let instance = if detector.kind == WorkloadKind::Deployment {
        format!("{name}-{namespace}")
    } else {
        name.to_owned()
    };
    let matches = |meta: &ObjectMeta| {
        meta.deletion_timestamp.is_none()
            && meta.labels.as_ref().is_some_and(|labels| {
                labels.get("app.kubernetes.io/instance") == Some(&instance)
                    && detector
                        .labels
                        .iter()
                        .all(|(key, value)| labels.get(key) == Some(value))
            })
    };
    let ns = Some(namespace);
    match detector.kind {
        WorkloadKind::Deployment => {
            let spec = unique(
                suggestion_read(
                    cluster.list::<Deployment>(ns).await,
                    ResourceRef::of::<Deployment>().listed_in(ns),
                    errors,
                )?
                .into_iter()
                .filter(|d| matches(&d.metadata)),
            )?
            .spec?;
            Some((spec.template.spec?, Some(spec.replicas.unwrap_or(1))))
        }
        WorkloadKind::DaemonSet => {
            let spec = unique(
                suggestion_read(
                    cluster.list::<DaemonSet>(ns).await,
                    ResourceRef::of::<DaemonSet>().listed_in(ns),
                    errors,
                )?
                .into_iter()
                .filter(|d| matches(&d.metadata)),
            )?
            .spec?;
            Some((spec.template.spec?, None))
        }
        WorkloadKind::StatefulSet | WorkloadKind::Unknown => None,
    }
}

fn release_input(file: &ComponentFile, rule: ServerSetting) -> Option<(&HelmRelease, ChartInput)> {
    let component = &file.declaration;
    component.releases.iter().find_map(|release| {
        let chart = release.helm()?;
        let input = (component.release_inputs(release.name()?).into_iter())
            .find(|i| i.name == rule.input)?;
        Some((chart, input))
    })
}

fn invalid_chart(name: &str, field: &str) -> Status {
    Status::invalid_field(
        "helm.cattle.io/v1",
        "HelmChart",
        name,
        field,
        &"Couldn't read the settings.",
    )
}

fn packaged_value(
    chart: &HelmChart,
    name: &str,
    path: &str,
    input: &ChartInput,
    errors: &mut Vec<Status>,
) -> Option<i64> {
    let yaml = chart
        .spec
        .values_content
        .as_deref()
        .filter(|v| !v.is_empty())
        .map(serde_saphyr::from_str::<Values>)
        .transpose()
        .inspect_err(|_error| errors.push(invalid_chart(name, "spec.valuesContent")))
        .ok()?;
    let values = chart.spec.values.as_ref().and_then(|v| v.as_object());
    let sources = [
        ("spec.values", values),
        ("spec.valuesContent", yaml.as_ref()),
    ];
    let setting = |key: &str| {
        sources
            .iter()
            .find_map(|(field, source)| Some((*field, lookup((*source)?, key)?)))
    };
    if setting("deployment.kind").is_some_and(|(_, v)| v == "DaemonSet") {
        return None;
    }
    if let Some((field, value)) = setting(path) {
        let number = value.as_i64();
        if number.is_none() {
            errors.push(invalid_chart(name, &format!("{field}.{path}")));
        }
        return number;
    }
    let InputValue::Scalar(Scalar::Integer(default)) = input.schema.default.as_ref()? else {
        return None;
    };
    Some(*default)
}

fn accepts(input: &ChartInput, value: i64) -> bool {
    input
        .schema
        .problem(&Scalar::Integer(value).into())
        .is_none()
}

async fn current_setting(
    cluster: &dyn Cluster,
    rule: ServerSetting,
    release: &HelmRelease,
    input: &ChartInput,
    errors: &mut Vec<Status>,
) -> Option<i64> {
    let ns = Some(CHART_NAMESPACE);
    let name = release.helm_name();
    let chart = suggestion_read(
        cluster.find::<HelmChart>(ns, name).await,
        ResourceRef::of::<HelmChart>().got(ns, name),
        errors,
    )??;
    if chart.metadata.deletion_timestamp.is_some()
        || chart.spec.version.as_deref() != Some(release.version.as_str())
        || chart.spec.set.is_some()
        || chart.spec.values_secrets.is_some()
    {
        return None;
    }
    let paths = input.values_paths()?;
    let [path] = paths.as_slice() else {
        return None;
    };
    let path = path.join(".");
    let current = packaged_value(&chart, name, &path, input, errors)?;
    if !accepts(input, current)
        || !rule
            .targets
            .into_iter()
            .any(|value| value > current && accepts(input, value))
    {
        return None;
    }
    let config = suggestion_read(
        cluster.find::<HelmChartConfig>(ns, name).await,
        ResourceRef::of::<HelmChartConfig>().got(ns, name),
        errors,
    )?;
    if let Some(config) = config {
        if config
            .spec
            .values_content
            .as_deref()
            .is_some_and(|v| !v.is_empty())
            || config.spec.values_secrets.is_some()
        {
            return None;
        }
        if let Some(values) = config.spec.values {
            let values = values.as_object()?;
            if lookup(values, "deployment.kind").is_some_and(|v| v == "DaemonSet") {
                return None;
            }
            if let Some(value) = lookup(values, &path) {
                if value.as_i64().is_none() {
                    errors.push(Status::invalid_field(
                        "helm.cattle.io/v1",
                        "HelmChartConfig",
                        name,
                        &format!("spec.values.{path}"),
                        &"Couldn't read the settings.",
                    ));
                }
                return None;
            }
        }
    }
    Some(current)
}

async fn server_settings(
    cluster: &dyn Cluster,
    state: &AppState,
    errors: &mut Vec<Status>,
) -> Vec<(ServerSetting, i64, usize)> {
    let resource = ResourceRef::of::<HelmChart>();
    let ns = Some(CHART_NAMESPACE);
    let charts = suggestion_read(
        cluster
            .list_labelled(&resource, ns, MANAGED_BY, MANAGED_BY_ZEABUR)
            .await,
        resource.listed_in(ns),
        errors,
    )
    .unwrap_or_default();
    let installed = |rule: &ServerSetting| {
        charts.iter().find(|meta| {
            meta.deletion_timestamp.is_none()
                && meta
                    .labels
                    .as_ref()
                    .and_then(|l| l.get(COMPONENT))
                    .is_some_and(|id| id == rule.component)
        })
    };
    if !SERVER_SETTINGS.iter().any(|rule| installed(rule).is_some()) {
        return Vec::new();
    }
    let snapshot = match crate::cluster::catalog::read(state).await {
        Ok((snapshot, _)) => snapshot,
        Err(error) => {
            errors.push(error.0.to_status());
            return Vec::new();
        }
    };
    let mut candidates = Vec::new();
    for rule in SERVER_SETTINGS {
        let Some(meta) = installed(&rule) else {
            continue;
        };
        let Some(file) = snapshot.components.get(rule.component) else {
            continue;
        };
        let Some((release, input)) = release_input(file, rule) else {
            continue;
        };
        if meta.name.as_deref() != Some(release.helm_name()) {
            continue;
        }
        let Some(current) = current_setting(cluster, rule, release, &input, errors).await else {
            continue;
        };
        candidates.push((rule, current, input, file, release));
    }
    let mut pods = Vec::new();
    for (rule, current, input, file, release) in candidates {
        if let Some(pod) = workload(cluster, file, release, errors).await {
            pods.push((rule, current, input, pod));
        }
    }
    if pods.is_empty() {
        return Vec::new();
    }
    let nodes = suggestion_read(
        cluster.list::<Node>(None).await,
        ResourceRef::of::<Node>().listed_in(None),
        errors,
    )
    .unwrap_or_default();
    pods.into_iter()
        .filter_map(|(rule, current, input, (pod, replicas))| {
            let servers = nodes
                .iter()
                .filter(|node| eligible(node, &pod, replicas.is_none()))
                .count();
            let value = rule.target(current, servers)?;
            (replicas.is_none_or(|n| i64::from(n) < value) && accepts(&input, value))
                .then_some((rule, current, servers))
        })
        .collect()
}

/// What the cluster itself is missing, apart from any project: an IngressClass served by a
/// retired controller, a project namespace without its NetworkPolicy, and a store from Zeabur
/// Catalog that every pod can query or whose NetworkPolicy is not the one Zeabur writes.
#[utoipa::path(get, path = "/api/v1/cluster/gaps", tag = "cluster",
    operation_id = "listClusterGaps",
    responses((status = 200, body = GapList), Problems<403>))]
pub(crate) async fn cluster(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<GapList>, ApiError> {
    let cluster = cluster.as_ref();
    let mut unreadable = Vec::new();
    let classes = ingress_class_facts(cluster, &mut unreadable).await?;
    let (namespaces, policies) = namespace_facts(cluster, &mut unreadable).await?;
    let stores = open_stores(cluster, &state, policies.as_ref(), &mut unreadable).await;
    let settings = server_settings(cluster, &state, &mut unreadable).await;
    let mut gaps = cluster_gaps(&classes, &namespaces, &stores, &settings);
    gaps.extend(builds_permission(cluster, &namespaces, &mut unreadable).await);
    gaps.sort_by_key(|gap| gap.severity);
    Ok(Json(GapList {
        items: gaps
            .into_iter()
            .map(|gap| ListedGap::new(gap, &SkippedSuggestions::default()))
            .collect(),
        errors: unreadable,
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_catalog_accepts_the_suggested_values() {
        let catalog = zeabur_catalog::api::fixture().unwrap();
        for rule in SERVER_SETTINGS {
            let file = catalog
                .components
                .get(rule.component)
                .expect("catalog component");
            let (_, input) = release_input(file, rule).unwrap();
            assert!(input.values_paths().is_some());
            for servers in [2, 3] {
                let value = rule.target(1, servers).unwrap();
                assert_eq!(input.schema.problem(&Scalar::Integer(value).into()), None);
            }
        }
    }

    #[test]
    fn a_server_must_accept_the_pod() {
        let pod: PodSpec = serde_json::from_value(json!({
            "containers": [], "nodeSelector": {"pool":"data"},
            "tolerations":[{"key":"disk","operator":"Exists"}],
            "affinity":{"nodeAffinity":{"requiredDuringSchedulingIgnoredDuringExecution":{
                "nodeSelectorTerms":[{"matchExpressions":[{"key":"zone","operator":"In","values":["west"]}]}]
            }}}
        })).unwrap();
        let accepts = |pool, zone, key, cordon, ready| {
            let node = serde_json::from_value(json!({
                "metadata":{"labels":{"pool":pool,"zone":zone}},
                "spec":{"unschedulable":cordon,"taints":[{"key":key,"effect":"NoSchedule"}]},
                "status":{"conditions":[{"type":"Ready","status":ready}]}
            }))
            .unwrap();
            eligible(&node, &pod, false)
        };
        assert!(accepts("data", "west", "disk", false, "True"));
        assert!(!accepts("data", "west", "disk", false, "False"));
        assert!(!accepts("data", "west", "disk", true, "True"));
        assert!(!accepts("data", "west", "other", false, "True"));
        assert!(!accepts(
            "data",
            "west",
            "node.kubernetes.io/disk-pressure",
            false,
            "True"
        ));
        assert!(!accepts("data", "east", "disk", false, "True"));
        assert!(!accepts("web", "west", "disk", false, "True"));
    }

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
