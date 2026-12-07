//! The write endpoints of layer L1: plan, then apply.
//!
//! # Plan, then apply
//!
//! `plan` reads the project as the person, computes the writes ([`zeabur_plan::plan`]) and returns
//! them. Nothing is written. Each write carries its own guard: a patch tests the object's
//! `generation` or `resourceVersion` and every value it replaces or removes, and a deletion has
//! preconditions on the object's `uid` and `resourceVersion` ([`zeabur_kube::Preconditions`]). A
//! write carries no Secret value read from the cluster, only values the person entered.
//!
//! `apply` takes the writes back as the plan returned them ([`ReviewedWrite`]) and checks only
//! their scope: each is routed by its api version, plural and name, in the project's namespace (or
//! is the project's Namespace), to a resource the cluster serves, and a creation's body names the
//! same object. It then sends every write as a dry run as the person, and sends the real writes
//! only when all pass. A write that needs an earlier one (the objects in a new Namespace) is in a
//! later step, dry-run just before it is sent. An object changed by someone else since the plan
//! fails its `test` or precondition with `409` instead of being overwritten.
//!
//! A deletion's plan also says what goes with the object. For a NetworkPolicy, it says which
//! services and connections the policy no longer holds back
//! (`zeabur_modules::network_policy::opened_without`).
//!
//! A plan that writes several objects is not one transaction: kube-apiserver has none across
//! objects. The dry run catches what validation and admission would refuse; a write that fails
//! after earlier ones succeeded answers with a problem naming the objects already written, and a
//! write whose answer was lost names that object as unknown.

pub(crate) mod admission;
mod autoscalers;
pub(crate) mod certificates;
mod creations;
mod deletions;
mod edits;
mod made;
mod namespace;
mod pods;
pub(crate) mod preview;
mod project_deletion;
mod refusals;
pub(crate) mod releases;
pub(crate) mod risk;
mod secrets;
pub(crate) mod terminal;
mod volumes;

use std::sync::Arc;

use axum::extract::State;
use creations::{refuse_existing, served_kinds};
use deletions::{
    deleted, network_policies_opened, public_ports_blocked, reclaim_policies, refuse_unread_users,
    replica_sets_of_deleted,
};
use edits::edited_objects;
use namespace::compute_namespace;
pub(super) use namespace::node_capacity;
use refusals::refused;
use releases::releases_to_roll_back;
use risk::ReadyPods;
use secrets::secret_values;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use volumes::storage_class;
use zeabur_core::problem::{AppliedObject, Kind, Problem, ProblemAt};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, ObjectTarget, Preconditions, WriteBody, WriteRequest};
use zeabur_plan::{
    Change, ClusterFacts, ErrorKind, Fill, Input, Plan, PlanError, PlanRequest, PlanSettings,
    Reads, Target, Write,
};

use crate::cluster::s3_destinations;
use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::plan_token as token;
use crate::projects::{deploy_keys, snapshot, templates};
use crate::settings::Settings;

/// A plan: the writes it makes, as the person reviews them and as `apply` takes them back.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlanResponse {
    /// The plan.
    #[serde(flatten)]
    pub plan: Plan,
    /// What the plan does once applied: the pods it replaces, whether new ones fit, the data
    /// and fields it removes.
    pub preview: preview::Preview,
    /// How much the asked changes can hurt, which decides how they are confirmed.
    pub risk: risk::Risk,
    /// What the workloads it creates miss: resource requests and limits, health checks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<zeabur_model::Gap>,
}

/// One write of a plan, sent back to `apply` as the plan returned it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewedWrite {
    /// The object.
    pub target: Target,
    /// The write.
    pub write: Write,
    /// The Secret values the apply fills in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    /// For an object a `create` makes, the index of that change in the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<usize>,
}

/// The writes of a plan to carry out.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApplyRequest {
    /// The changes the plan was made from: a tools pod is built from them at apply, and a
    /// project's deletion waits for its databases.
    pub changes: Vec<Change>,
    /// The writes of the plan's `objects`, unchanged and in order.
    pub writes: Vec<ReviewedWrite>,
    /// The form that made the plan, when it is one the experience program tells apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
}

/// The form that made a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Via {
    /// Docker Compose import.
    Compose,
    /// The fix of a suggestion.
    Suggestion,
}

/// One object an apply wrote.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    /// The object.
    pub target: Target,
    /// Its `resourceVersion` after the write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_version: Option<String>,
    /// Its `uid` after the write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// Its `metadata.generation` after the write, for the kinds that keep one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<i64>,
}

impl Applied {
    pub(crate) fn of(target: Target, written: zeabur_kube::Written) -> Self {
        Self {
            target,
            resource_version: written.resource_version,
            uid: written.uid,
            generation: written.generation,
        }
    }
}

/// What an apply wrote.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApplyResponse {
    /// The objects, in the order written.
    pub applied: Vec<Applied>,
}

pub(crate) fn plan_problem(error: PlanError) -> ApiError {
    let kind = match error.kind {
        _ if error.managed_by.is_some() => Kind::Managed,
        ErrorKind::BadRequest => Kind::BadRequest,
        ErrorKind::NotFound => Kind::NotFound,
        ErrorKind::Conflict => Kind::Conflict,
        ErrorKind::Invalid => Kind::Invalid,
        ErrorKind::SystemNamespace => Kind::SystemNamespace,
        ErrorKind::Unavailable => Kind::Unavailable,
    };
    let at = error.change.map(|change| ProblemAt {
        change,
        line: error.line,
        field: error.field,
    });
    let mut problem = Problem {
        managed_by: error.managed_by,
        at,
        ..Problem::new(kind, error.detail)
    };
    if let Some(words) = error.words {
        problem.summary = words.summary;
        problem.fix_key = Some(words.fix);
    }
    ApiError::from(problem)
}

/// The cluster's `StorageClasses` when `request` adds or expands a volume; `None` when the person
/// may not list them.
async fn storage_classes(
    cluster: &dyn Cluster,
    request: &PlanRequest,
) -> Result<Option<Vec<zeabur_plan::StorageClassInfo>>, ApiError> {
    if !request
        .changes
        .iter()
        .any(|c| matches!(c, Change::ExpandVolume { .. } | Change::AddVolume { .. }))
    {
        return Ok(Some(Vec::new()));
    }
    match cluster.list::<StorageClass>(None).await {
        Ok(list) => Ok(Some(list.iter().map(storage_class).collect())),
        Err(error) if error.is_refused() => Ok(None),
        Err(error) => Err(ApiError::from(error.into_problem("the StorageClasses"))),
    }
}

/// Reads what a plan needs and computes it, with the ready pods of the workloads it restarts.
async fn compute(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    now: &str,
    read_at: Timestamp,
    settings: &Settings,
) -> Result<(Plan, ReadyPods), ApiError> {
    let cluster_issuer = settings.domains.cluster_issuer.as_deref();
    if request.changes.iter().any(Change::is_namespace_change) {
        let plan = compute_namespace(cluster, project, request, now).await?;
        return Ok((plan, ReadyPods::new()));
    }
    let objects = cluster
        .namespace_objects(project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(project)))?;
    let routes = objects.http_routes.clone();
    let (snapshot, unreadable) = snapshot(objects, read_at);
    refuse_unread_users(request, &unreadable)?;
    let wants_gateways = request
        .changes
        .iter()
        .any(|c| matches!(c, Change::AddDomain(_)));
    let gateways = if wants_gateways {
        super::gateways::attachable(cluster, project).await?
    } else {
        Some(Vec::new())
    };
    let kinds = served_kinds(cluster, request).await?;
    let request = &*autoscalers::with_autoscalers(cluster, project, request, &kinds).await?;
    refuse_existing(cluster, project, request, &kinds).await?;
    let secret_values = secret_values(cluster, project, request, &unreadable).await?;
    let releases = releases_to_roll_back(cluster, project, request, &snapshot).await?;
    let storage_classes = storage_classes(cluster, request).await?;
    let certificates = certificates::checked(request, now)?;
    let issuers = certificates::issuers(cluster, request, &snapshot, cluster_issuer).await;
    let mut objects = edited_objects(cluster, project, request).await?;
    objects.extend(certificates::issued(cluster, project, request, &snapshot).await);
    let replica_sets = replica_sets_of_deleted(cluster, project, request).await?;
    let made = made::made_reads(cluster, project, request).await?;
    let reclaim_policies = reclaim_policies(
        cluster,
        request,
        &snapshot,
        &routes,
        &replica_sets,
        &objects,
    )
    .await?;
    let changes_data = request.changes.iter().any(|c| {
        matches!(c, Change::Data { .. })
            || matches!(c, Change::Edit { resource, .. } if resource.group.is_empty()
                && matches!(resource.resource.as_str(), "configmaps" | "secrets"))
    });
    let reloader = if changes_data {
        crate::cluster::config_reload::read(cluster).await.0.runs()
    } else {
        None
    };
    let mut plan = zeabur_plan::plan(
        Input {
            snapshot: &snapshot,
            http_routes: &routes,
            now,
            reads: Reads {
                secret_values: &secret_values,
                releases: &releases,
                objects: &objects,
                replica_sets: &replica_sets,
                reclaim_policies: &reclaim_policies,
                namespace: None,
                deletion: None,
                issuers: &issuers,
                certificates: &certificates,
                known_hosts: &deploy_keys::host_lines(request)?,
                made: made.as_ref(),
            },
            cluster: ClusterFacts {
                gateways: gateways.as_deref(),
                storage_classes: storage_classes.as_deref(),
                reloader,
                kinds: &kinds,
                platform_namespaces: false,
                node_capacity: None,
            },
            settings: PlanSettings {
                cluster_issuer,
                build_registry: settings.builds.registry.as_deref(),
                public_url: settings.public_url.as_deref(),
            },
        },
        request,
    )
    .map_err(plan_problem)?;
    let policies: Vec<&str> = deleted(request)
        .filter(|(resource, _)| {
            resource.group == "networking.k8s.io" && resource.resource == "networkpolicies"
        })
        .map(|(_, name)| name)
        .collect();
    plan.warnings
        .extend(network_policies_opened(cluster, &snapshot, &policies).await?);
    plan.warnings
        .extend(public_ports_blocked(cluster, &snapshot, request).await?);
    Ok((plan, ready_pods(&snapshot, request)))
}

/// The ready pods of the workloads `request` restarts.
fn ready_pods(snapshot: &zeabur_graph::Snapshot, request: &PlanRequest) -> ReadyPods {
    let restarted: Vec<&zeabur_model::WorkloadRef> = request
        .changes
        .iter()
        .filter_map(|c| {
            if let Change::Restart { workload } = c {
                Some(workload)
            } else {
                None
            }
        })
        .collect();
    zeabur_graph::workloads(snapshot)
        .into_iter()
        .filter(|w| restarted.contains(&&w.reference()))
        .filter_map(|w| Some((w.reference(), zeabur_graph::replicas(w)?.ready)))
        .collect()
}

/// [`compute`], or [`terminal::compute`] for a terminal's change. `now` is when the plan was
/// made; `read_at` is the server's clock as the cluster is read. Only [`compute`] reads ready
/// pods: the other plans restart nothing.
async fn compute_any(
    planner: &terminal::Planner<'_>,
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    now: &str,
    read_at: Timestamp,
    settings: &Settings,
) -> Result<(Plan, ReadyPods), ApiError> {
    let none = |plan| (plan, ReadyPods::new());
    made::refuse_unknown_restarts(request)?;
    if request.changes.iter().any(Change::is_terminal_change) {
        terminal::compute(planner, cluster, project, request, now)
            .await
            .map(none)
    } else if request
        .changes
        .iter()
        .any(|c| matches!(c, Change::ForceDeleteProject))
    {
        project_deletion::compute_force(
            cluster,
            project,
            request,
            now,
            project_deletion::zeabur_namespaces(settings),
        )
        .await
        .map(none)
    } else if request.changes.iter().any(Change::is_project_deletion) {
        project_deletion::compute(
            planner,
            cluster,
            project,
            request,
            now,
            read_at,
            project_deletion::zeabur_namespaces(settings),
        )
        .await
        .map(none)
    } else {
        compute(cluster, project, request, now, read_at, settings).await
    }
}

/// Computes the writes a change needs and returns them; writes nothing.
#[utoipa::path(post, path = "/api/v1/projects/{project}/plan", tag = "projects",
    operation_id = "planProject",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = PlanRequest,
    responses((status = 200, body = PlanResponse),
              Problems<400>,
              Problems<404>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
    Path(project): Path<String>,
    Json(request): Json<PlanRequest>,
) -> Result<Json<PlanResponse>, ApiError> {
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let now = token::whole_second((state.clock)())?;
    let made_at = now.to_string();
    let planner = terminal::Planner {
        settings: &state.settings.terminal,
        person: &identity.username,
        handoff: handoff.as_ref(),
        zeabur: state.terminals.as_deref(),
    };
    let catalog = crate::cluster::catalog::current(&state).await.templates;
    templates::check_forms(&catalog, &request)?;
    s3_destinations::check_copies(cluster.as_ref(), &request).await?;
    let templates::Opened {
        request: opened,
        placements,
    } = templates::open(
        &catalog,
        &project,
        state.settings.domains.cluster_issuer.as_deref(),
        request.clone(),
    )?;
    let placed = if placements.is_empty() {
        Vec::new()
    } else {
        templates::place(&placements, &node_architectures(cluster.as_ref()).await)?
    };
    let (mut plan, ready) = compute_any(
        &planner,
        cluster.as_ref(),
        &project,
        &opened,
        &made_at,
        now,
        &state.settings,
    )
    .await?;
    if creations::creates(&opened) {
        creations::dry_run(cluster.as_ref(), &project, &mut plan).await?;
    }
    for (index, warnings) in pods::dry_run(cluster.as_ref(), &project, &opened, &plan).await? {
        if let Some(object) = plan.objects.get_mut(index) {
            object.warnings.extend(warnings);
        }
    }
    plan.warnings.extend(placed);
    creations::warnings_without_secret_values(&mut plan);
    let from_yaml = creations::from_yaml(&opened);
    let preview = preview::read(cluster.as_ref(), &project, &plan, &opened).await?;
    let risk = risk::weigh(&request.changes, &ready);
    let gaps = if from_yaml {
        creations::gaps(&project, &plan)
    } else {
        Vec::new()
    };
    Ok(Json(PlanResponse {
        plan,
        preview,
        risk,
        gaps,
    }))
}

/// The `kubernetes.io/arch` labels of the cluster's nodes, read as the person; empty when the
/// person may not list nodes.
async fn node_architectures(cluster: &dyn Cluster) -> std::collections::BTreeSet<String> {
    cluster
        .list::<zeabur_kube::k8s_openapi::api::core::v1::Node>(None)
        .await
        .map_or_default(|nodes| {
            nodes
                .iter()
                .filter_map(|n| {
                    n.metadata
                        .labels
                        .as_ref()?
                        .get("kubernetes.io/arch")
                        .cloned()
                })
                .collect()
        })
}

/// Carries out the writes of a plan: checks their scope, dry-runs every write, then writes.
#[utoipa::path(post, path = "/api/v1/projects/{project}/apply", tag = "projects",
    operation_id = "applyProject",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = ApplyRequest,
    responses((status = 200, body = ApplyResponse),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
    Path(project): Path<String>,
    Json(request): Json<ApplyRequest>,
) -> Result<Json<ApplyResponse>, ApiError> {
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let answer = apply_writes(
        &state,
        cluster,
        handoff,
        &identity.username,
        &project,
        request,
    )
    .await;
    crate::measure::submitted(&state, &identity.username, answer.as_ref().map(|_| ()));
    answer.map(|applied| Json(ApplyResponse { applied }))
}

/// Carries out `request` as [`apply`] does once it knows who the person is.
async fn apply_writes(
    state: &AppState,
    cluster: Arc<dyn Cluster>,
    handoff: Option<crate::access::Handoff>,
    person: &str,
    project: &str,
    request: ApplyRequest,
) -> Result<Vec<Applied>, ApiError> {
    let planner = terminal::Planner {
        settings: &state.settings.terminal,
        person,
        handoff: handoff.as_ref(),
        zeabur: state.terminals.as_deref(),
    };
    let changes = PlanRequest {
        changes: request.changes,
    };
    if changes
        .changes
        .iter()
        .any(|c| matches!(c, Change::ClusterTools))
    {
        // Zeabur's own service account writes a tools pod, so the pod is built here from the
        // request, after the person's access check, and never taken from the browser.
        let made_at = token::whole_second((state.clock)())?.to_string();
        let plan =
            terminal::compute(&planner, cluster.as_ref(), project, &changes, &made_at).await?;
        let (namespace, zeabur) = planner.writer(&changes, project, cluster.as_ref())?;
        let writes = reviewed(&plan)
            .into_iter()
            .map(|w| with_reviewed_name(w, &request.writes))
            .collect::<Vec<_>>();
        return write_plan(zeabur, namespace, &writes).await;
    }
    let mut writes = request.writes;
    in_scope(cluster.as_ref(), project, &writes).await?;
    if changes.changes.iter().any(Change::is_project_deletion) {
        return project_deletion::apply(&planner, cluster.as_ref(), project, &writes).await;
    }
    fill(cluster.as_ref(), project, &mut writes).await?;
    let applied = write_plan(cluster.as_ref(), project, &writes).await?;
    report_used(state, cluster.as_ref(), &changes.changes, request.via).await;
    Ok(applied)
}

/// `write`, a tools pod made at apply, under the name of the one in `reviewed` that differs from
/// it only in the suffix its time of planning gave, so the pod is the one the plan named.
fn with_reviewed_name(mut write: ReviewedWrite, reviewed: &[ReviewedWrite]) -> ReviewedWrite {
    let stem = |name: &str| {
        name.rsplit_once('-')
            .filter(|(_, suffix)| {
                suffix.len() == 6 && suffix.bytes().all(|b| b.is_ascii_hexdigit())
            })
            .map(|(stem, _)| stem.to_owned())
    };
    let Write::Create { body } = &mut write.write else {
        return write;
    };
    let Some(name) = reviewed
        .iter()
        .map(|r| &r.target)
        .find(|t| {
            t.kind == write.target.kind
                && stem(&t.name).is_some()
                && stem(&t.name) == stem(&write.target.name)
        })
        .map(|t| t.name.clone())
    else {
        return write;
    };
    if let Some(field) = body.pointer_mut("/metadata/name") {
        *field = Value::String(name.clone());
    }
    write.target.name = name;
    write
}

/// The writes of `plan`, as `apply` takes them back.
#[must_use]
pub fn reviewed(plan: &Plan) -> Vec<ReviewedWrite> {
    plan.objects
        .iter()
        .map(|o| ReviewedWrite {
            target: o.target.clone(),
            write: o.write.clone(),
            fill: o.fill.clone(),
            change: o.change,
        })
        .collect()
}

/// Refuses a write outside the project, naming the first one (see [`out_of_scope`]).
///
/// # Errors
///
/// `400` for a write outside the project; what discovery answers when it fails.
async fn in_scope(
    cluster: &dyn Cluster,
    project: &str,
    writes: &[ReviewedWrite],
) -> Result<(), ApiError> {
    if writes.is_empty() {
        return Ok(());
    }
    let served = cluster
        .served_resources()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's APIs")))?;
    for (index, write) in writes.iter().enumerate() {
        if let Some(reason) = out_of_scope(&served, project, write) {
            let target = &write.target;
            return Err(ApiError::from(Problem::new(
                Kind::BadRequest,
                format!(
                    "Write {index} ({} {} {}) is not one this project's apply makes: {reason}.",
                    target.api_version, target.plural, target.name
                ),
            )));
        }
    }
    Ok(())
}

/// Why `write` is outside `project`, if it is: the cluster does not serve its group and plural as
/// its kind, it is neither in the project's namespace nor the project's Namespace, or it
/// creates a body that names another object.
fn out_of_scope(
    served: &[zeabur_kube::ServedResource],
    project: &str,
    write: &ReviewedWrite,
) -> Option<&'static str> {
    let target = &write.target;
    // Discovery keeps one version of each resource, and a resource's kind and scope are the same
    // at every version; kube-apiserver refuses a version it does not serve in the dry run.
    let group = target
        .api_version
        .rsplit_once('/')
        .map_or("", |(group, _)| group);
    let Some(resource) = served
        .iter()
        .find(|r| r.group == group && r.resource == target.plural)
    else {
        return Some("the cluster does not serve that group and plural");
    };
    if resource.kind != target.kind {
        return Some("the plural is not of that kind");
    }
    let namespace = !target.namespaced();
    if resource.namespaced == namespace || (namespace && target.name != project) {
        return Some("it is neither in the project's namespace nor the project's Namespace");
    }
    if let Write::Create { body } = &write.write {
        let field = |pointer: &str| body.pointer(pointer).and_then(Value::as_str);
        if field("/apiVersion") != Some(target.api_version.as_str())
            || field("/kind") != Some(target.kind.as_str())
            || field("/metadata/name") != Some(target.name.as_str())
        {
            return Some("its body names another object");
        }
        if field("/metadata/namespace").is_some_and(|n| namespace || n != project) {
            return Some("its body names another namespace");
        }
    }
    None
}

/// Writes into the Secrets of `writes` the values the plan left to the apply: a new deploy key,
/// and the keys of an S3 destination read as the person.
///
/// # Errors
///
/// What [`deploy_keys::private_key`] and [`s3_destinations::keys`] refuse; `400` for a fill on a
/// write without `stringData`.
async fn fill(
    cluster: &dyn Cluster,
    project: &str,
    writes: &mut [ReviewedWrite],
) -> Result<(), ApiError> {
    for reviewed in writes {
        let values = match &reviewed.fill {
            None => continue,
            Some(Fill::DeployKey) => vec![(
                zeabur_plan::SSH_PRIVATE_KEY.to_owned(),
                deploy_keys::private_key(project)?,
            )],
            Some(Fill::S3Keys(copy)) => {
                let (access, secret) = s3_destinations::keys(cluster, &copy.destination).await?;
                vec![
                    (copy.access_key_id.clone(), access),
                    (copy.secret_access_key.clone(), secret),
                ]
            }
        };
        let string_data = reviewed.write.string_data_mut().ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::BadRequest,
                format!(
                    "The write of {} fills in values but writes no stringData.",
                    reviewed.target.name
                ),
            ))
        })?;
        string_data.extend(values.into_iter().map(|(k, v)| (k, Value::String(v))));
    }
    Ok(())
}

/// `writes` in the steps they are sent in: a new Namespace first, then what goes in it.
/// kube-apiserver refuses a dry run in a namespace that does not exist yet, so each step is
/// dry-run just before it is sent.
fn steps(writes: &[ReviewedWrite]) -> Vec<Vec<&ReviewedWrite>> {
    let (namespaces, rest): (Vec<&ReviewedWrite>, Vec<&ReviewedWrite>) = writes
        .iter()
        .partition(|w| !w.target.namespaced() && matches!(w.write, Write::Create { .. }));
    <[_; 2]>::from((namespaces, rest))
        .into_iter()
        .filter(|step| !step.is_empty())
        .collect()
}

/// Dry-runs and then writes every write of `writes`, in order, a step at a time.
pub(crate) async fn write_plan(
    cluster: &dyn Cluster,
    namespace: &str,
    writes: &[ReviewedWrite],
) -> Result<Vec<Applied>, ApiError> {
    let mut applied = Vec::new();
    for step in steps(writes) {
        let requests: Vec<(&ReviewedWrite, WriteRequest)> = step
            .into_iter()
            .map(|w| (w, write_request(namespace, &w.target, &w.write)))
            .collect();
        dry_run(cluster, namespace, writes, &requests, &applied).await?;
        for (reviewed, write) in requests {
            match write_once(cluster, &reviewed.target, &write).await {
                Ok(written) => applied.push(Applied::of(reviewed.target.clone(), written)),
                Err(error) => {
                    let lost = error.is_lost();
                    let problem =
                        refused(cluster, namespace, &reviewed.target, &write, error).await;
                    let mut problem = refusal(problem, writes, &reviewed.target, &applied);
                    if lost {
                        let target = &reviewed.target;
                        problem.detail = format!(
                            "The answer to the write of {} {} was lost, so it may or may not be \
                             written. {}",
                            target.kind, target.name, problem.detail
                        );
                        problem.unknown = Some(object_of(target, None));
                    }
                    return Err(ApiError::from(problem));
                }
            }
        }
    }
    Ok(applied)
}

/// Sends each write of `step` as a dry run, so a refusal stops the apply before the step changes
/// anything.
async fn dry_run(
    cluster: &dyn Cluster,
    namespace: &str,
    writes: &[ReviewedWrite],
    step: &[(&ReviewedWrite, WriteRequest)],
    applied: &[Applied],
) -> Result<(), ApiError> {
    for (reviewed, write) in step {
        let dry = WriteRequest {
            dry_run: true,
            ..write.clone()
        };
        if let Err(error) = write_once(cluster, &reviewed.target, &dry).await {
            let problem = refused(cluster, namespace, &reviewed.target, write, error).await;
            return Err(ApiError::from(refusal(
                problem,
                writes,
                &reviewed.target,
                applied,
            )));
        }
    }
    Ok(())
}

/// Tells the experience program what a finished apply used; nothing runs when it is off.
async fn report_used(
    state: &AppState,
    cluster: &dyn Cluster,
    changes: &[Change],
    via: Option<Via>,
) {
    let Some(used) = &state.used else { return };
    let templates = crate::cluster::catalog::current(state).await.templates;
    crate::used::report(used, cluster, &state.settings, &templates, changes).await;
    match via {
        Some(Via::Compose) => used(zeabur_telemetry::Feature::Compose),
        Some(Via::Suggestion) => used(zeabur_telemetry::Feature::SuggestionApplied),
        None => {}
    }
}

/// Writes or dry-runs `write`. kube-apiserver makes the `default` ServiceAccount of a new namespace
/// on its own, and may be first; its token is then switched off by a patch.
async fn write_once(
    cluster: &dyn Cluster,
    target: &Target,
    write: &WriteRequest,
) -> Result<zeabur_kube::Written, zeabur_kube::ClusterError> {
    let result = cluster.write(write).await;
    let taken = matches!(&result, Err(e) if e.code() == Some(409));
    if taken
        && target.kind == "ServiceAccount"
        && target.name == zeabur_plan::DEFAULT_ACCOUNT
        && matches!(write.body, WriteBody::Create(_))
    {
        return cluster
            .write(&WriteRequest {
                body: WriteBody::JsonPatch(serde_json::json!([
                    {"op": "add", "path": "/automountServiceAccountToken", "value": false}
                ])),
                ..write.clone()
            })
            .await;
    }
    result
}

/// `target` as a problem names it, with what its write answered.
fn object_of(target: &Target, written: Option<&Applied>) -> AppliedObject {
    AppliedObject {
        api_version: target.api_version.clone(),
        kind: target.kind.clone(),
        plural: target.plural.clone(),
        name: target.name.clone(),
        resource_version: written.and_then(|a| a.resource_version.clone()),
        uid: written.and_then(|a| a.uid.clone()),
        generation: written.and_then(|a| a.generation),
    }
}

/// The problem for a refused write of `target`: the change that created it, when a create made
/// it; what the apply wrote before it; no Secret's value.
pub(crate) fn refusal(
    mut problem: Problem,
    writes: &[ReviewedWrite],
    target: &Target,
    applied: &[Applied],
) -> Problem {
    problem.at = writes
        .iter()
        .find(|w| &w.target == target)
        .and_then(|w| w.change)
        .map(|change| ProblemAt {
            change,
            line: None,
            field: problem.fields.first().map(|f| f.field.clone()),
        });
    problem.applied = applied
        .iter()
        .map(|a| object_of(&a.target, Some(a)))
        .collect();
    let mut problem = creations::without_written_values(problem, writes);
    if !applied.is_empty() {
        let done: Vec<String> = applied
            .iter()
            .map(|a| format!("{} {}", a.target.kind, a.target.name))
            .collect();
        problem.detail = format!("{} Already written: {}.", problem.detail, done.join(", "));
    }
    problem
}

pub(crate) fn write_request(project: &str, target: &Target, write: &Write) -> WriteRequest {
    WriteRequest {
        target: ObjectTarget {
            api_version: target.api_version.clone(),
            kind: target.kind.clone(),
            plural: target.plural.clone(),
            namespace: if target.namespaced() {
                project.to_owned()
            } else {
                String::new()
            },
            name: target.name.clone(),
        },
        body: match write {
            Write::Create { body } => WriteBody::Create(body.clone()),
            Write::Patch { operations } => WriteBody::JsonPatch(Value::Array(operations.clone())),
            Write::MergePatch { body } => WriteBody::MergePatch(body.clone()),
            Write::EphemeralContainers { operations } => {
                WriteBody::EphemeralContainers(Value::Array(operations.clone()))
            }
            Write::Delete {
                uid,
                resource_version,
                foreground,
            } => WriteBody::Delete(Preconditions {
                uid: uid.clone(),
                resource_version: Some(resource_version.clone()),
                grace_period_seconds: None,
                foreground: *foreground,
            }),
        },
        dry_run: false,
    }
}
