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
pub(super) mod release_store;
pub(crate) mod releases;
pub(crate) mod risk;
mod secrets;
mod template_upgrade;
pub(crate) mod terminal;
mod volumes;

use std::sync::Arc;

use axum::extract::State;
use creations::served_kinds;
use deletions::{
    deleted, network_policies_opened, public_ports_blocked, reclaim_policies, refuse_unread_users,
    replica_sets_of_deleted, with_plurals,
};
use edits::edited_objects;
use namespace::compute_namespace;
pub(super) use namespace::node_capacity;
use refusals::refused;
use releases::releases_to_roll_back;
use risk::ReadyPods;
use secrets::secret_values;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use utoipa::ToSchema;
use volumes::storage_class;
use zeabur_core::problem::{AppliedObject, Kind, Problem, ProblemAt};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, ObjectTarget, WriteRequest};
use zeabur_plan::{
    Change, ChangeReads, ClusterInputs, ErrorKind, FieldManager, Fill, Input, Plan, PlanClass,
    PlanError, PlanRequest, PlanSettings, Random, RandomEncoding, Reads, Target, Write, class_of,
};

use crate::cluster::s3_destinations;
use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::projects::{deploy_keys, snapshot, templates};
use crate::sealing as token;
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<Fill>,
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
    /// `target` as `written` answers it: a create's object is named by kube-apiserver when its
    /// body has only a `metadata.generateName`.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan write carries the raw object of any kind"
    )]
    pub(crate) fn of(mut target: Target, written: zeabur_kube::Written) -> Self {
        if let Some(name) = written
            .object
            .as_ref()
            .and_then(|o| o.pointer("/metadata/name"))
            .and_then(Value::as_str)
        {
            name.clone_into(&mut target.name);
        }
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

impl From<zeabur_plan::json::ReadError> for ApiError {
    fn from(error: zeabur_plan::json::ReadError) -> Self {
        plan_problem(error.into())
    }
}

pub(crate) fn plan_problem(error: PlanError) -> ApiError {
    let kind = match error.kind {
        _ if error.managed_by.is_some() => Kind::Managed,
        ErrorKind::BadRequest => Kind::BadRequest,
        ErrorKind::NotFound => Kind::NotFound,
        ErrorKind::Conflict => Kind::Conflict,
        ErrorKind::Invalid => Kind::Refused,
        ErrorKind::SystemNamespace => Kind::SystemNamespace,
        ErrorKind::Unavailable => Kind::Unavailable,
    };
    let at = error.change.map(|change| ProblemAt {
        change,
        line: error.line,
        field: error.field,
    });
    let mut problem = Problem {
        code: Some(error.code),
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

/// The cluster's `StorageClasses` when `wanted`; `None` when the person may not list them.
async fn storage_classes(
    cluster: &dyn Cluster,
    wanted: bool,
) -> Result<Option<Vec<zeabur_plan::StorageClassInfo>>, ApiError> {
    if !wanted {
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
    let objects = cluster
        .namespace_objects(project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(project)))?;
    let routes = objects.http_routes.clone();
    let (snapshot, unreadable) = snapshot(objects, read_at);
    refuse_unread_users(request, &unreadable)?;
    let kinds = served_kinds(cluster, request).await?;
    let request = &*autoscalers::with_autoscalers(cluster, project, request, &kinds).await?;
    let wanted = ChangeReads::of(&request.changes);
    let gateways = if wanted.gateways {
        super::gateways::attachable(cluster, project).await?
    } else {
        Some(Vec::new())
    };
    let secret_values = secret_values(cluster, project, request, &unreadable).await?;
    let releases = releases_to_roll_back(cluster, project, request, &snapshot).await?;
    let storage_classes = storage_classes(cluster, wanted.storage_classes).await?;
    let certificates = certificates::checked(request, now)?;
    let issuers = certificates::issuers(cluster, request, &snapshot, cluster_issuer).await;
    let mut objects = edited_objects(cluster, project, request, wanted.builds).await?;
    objects.extend(certificates::issued(cluster, project, request, &snapshot).await);
    let replica_sets = replica_sets_of_deleted(cluster, project, wanted.replica_sets).await?;
    let made = made::made_reads(cluster, project, wanted.made).await?;
    let reclaim_policies = reclaim_policies(
        cluster,
        request,
        &snapshot,
        &routes,
        &replica_sets,
        &objects,
    )
    .await?;
    let reloader = if wanted.config_reload {
        crate::cluster::config_reload::runs(crate::cluster::config_reload::read(cluster).await.0)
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
            cluster: ClusterInputs {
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
#[expect(
    clippy::too_many_arguments,
    reason = "one per part of the request and of the server"
)]
async fn compute_any(
    planner: &terminal::Planner<'_>,
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    now: &str,
    read_at: Timestamp,
    settings: &Settings,
    catalog: &zeabur_catalog::Catalog,
    candidate: Option<&release_store::Candidate>,
) -> Result<(Plan, ReadyPods), ApiError> {
    let none = |plan| (plan, ReadyPods::new());
    made::refuse_unknown_restarts(request)?;
    match class_of(&request.changes).map_err(plan_problem)? {
        PlanClass::DebugContainer | PlanClass::ClusterTools => {
            terminal::compute(planner, cluster, project, request, now)
                .await
                .map(none)
        }
        PlanClass::ForceDeleteProject => project_deletion::compute_force(
            cluster,
            project,
            request,
            now,
            project_deletion::zeabur_namespaces(settings),
        )
        .await
        .map(none),
        PlanClass::DeleteProject => project_deletion::compute(
            planner,
            cluster,
            project,
            request,
            now,
            read_at,
            project_deletion::zeabur_namespaces(settings),
        )
        .await
        .map(none),
        class @ (PlanClass::Namespace | PlanClass::CreateProject) => {
            let creating = class == PlanClass::CreateProject;
            compute_namespace(cluster, project, request, now, creating)
                .await
                .map(none)
        }
        PlanClass::UpgradeTemplate => template_upgrade::compute(
            cluster,
            catalog,
            settings.domains.cluster_issuer.as_deref(),
            project,
            request,
            candidate,
        )
        .await
        .map(none),
        PlanClass::Objects => compute(cluster, project, request, now, read_at, settings).await,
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
    let (response, _) = build_plan(&state, cluster, handoff, &project, request).await?;
    Ok(Json(response))
}

async fn build_plan(
    state: &AppState,
    cluster: Arc<dyn Cluster>,
    handoff: Option<crate::access::Handoff>,
    project: &str,
    request: PlanRequest,
) -> Result<(PlanResponse, Option<release_store::Candidate>), ApiError> {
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
    let catalog = crate::cluster::catalog::current(state).await.templates;
    templates::check_forms(&catalog, &request)?;
    s3_destinations::check_copies(cluster.as_ref(), &request).await?;
    let candidate = release_store::prepare(
        cluster.as_ref(),
        &catalog,
        project,
        state.settings.domains.cluster_issuer.as_deref(),
        &request,
    )
    .await?;
    let templates::Opened {
        request: opened,
        ownership,
        placements,
    } = templates::open_release(
        &catalog,
        project,
        state.settings.domains.cluster_issuer.as_deref(),
        request.clone(),
        candidate.as_ref(),
    )?;
    let opened = with_plurals(cluster.as_ref(), opened).await?;
    let placed = if placements.is_empty() {
        Vec::new()
    } else {
        templates::place(&placements, &node_architectures(cluster.as_ref()).await)?
    };
    let (mut plan, ready) = compute_any(
        &planner,
        cluster.as_ref(),
        project,
        &opened,
        &made_at,
        now,
        &state.settings,
        &catalog,
        candidate.as_ref(),
    )
    .await?;
    // The plans of a project's objects and of its namespace. The writes of a new project go in a
    // namespace that does not exist yet, and Zeabur's service account writes a tools pod; apply
    // dry-runs those a step at a time.
    let class = class_of(&opened.changes).map_err(plan_problem)?;
    if matches!(
        class,
        PlanClass::Objects | PlanClass::Namespace | PlanClass::UpgradeTemplate
    ) {
        let dry_run = creations::dry_run(cluster.as_ref(), project, &mut plan).await;
        if matches!(class, PlanClass::UpgradeTemplate) {
            dry_run.map_err(template_upgrade::refused)?;
        } else {
            dry_run?;
        }
    }
    apply_template_creations(&mut plan);
    for (index, warnings) in pods::dry_run(cluster.as_ref(), project, &opened, &plan).await? {
        if let Some(object) = plan.objects.get_mut(index) {
            object.warnings.extend(warnings);
        }
    }
    if !ownership.is_empty() {
        claim_edits(&mut plan, ownership);
    }
    plan.warnings.extend(placed);
    creations::warnings_without_secret_values(&mut plan);
    let from_yaml = creations::from_yaml(&opened);
    let preview = preview::read(cluster.as_ref(), project, &plan, &opened).await?;
    let risk = risk::weigh(&request.changes, &ready);
    let gaps = if from_yaml {
        creations::gaps(project, &plan)
    } else {
        Vec::new()
    };
    Ok((
        PlanResponse {
            plan,
            preview,
            risk,
            gaps,
        },
        candidate,
    ))
}

fn apply_template_creations(plan: &mut Plan) {
    // A template's objects are applied as `zeabur-catalog`, so an upgrade's apply owns what the
    // install wrote. A generated Secret stays a create, so a second apply is refused instead of
    // giving it other values.
    for object in &mut plan.objects {
        if let Write::Create { body } = &object.write
            && object.fills.is_empty()
            && crate::writes::of_template(body)
        {
            object.write = Write::Apply {
                body: body.clone(),
                field_manager: FieldManager::Catalog,
                take: Vec::new(),
            };
        }
    }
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
    let class = class_of(&changes.changes).map_err(plan_problem)?;
    if class == PlanClass::ClusterTools {
        // Zeabur's own service account writes a tools pod, so the pod is built here from the
        // request, after the person's access check, and never taken from the browser.
        let made_at = token::whole_second((state.clock)())?.to_string();
        let plan =
            terminal::compute(&planner, cluster.as_ref(), project, &changes, &made_at).await?;
        let (namespace, zeabur) = planner.tools_writer()?;
        return write_plan(zeabur, namespace, &reviewed(&plan)).await;
    }
    let mut candidate = if release_store::requested(&changes) {
        let (fresh, candidate) = Box::pin(build_plan(
            state,
            Arc::clone(&cluster),
            None,
            project,
            changes.clone(),
        ))
        .await?;
        let expected = reviewed(&fresh.plan);
        if expected.len() != request.writes.len()
            || expected
                .iter()
                .zip(&request.writes)
                .any(|(a, b)| a.target != b.target || a.write != b.write || a.fills != b.fills)
        {
            return Err(ApiError::from(Problem::new(
                Kind::Conflict,
                "The release plan changed. Review it again.",
            )));
        }
        candidate
    } else if request.writes.iter().any(release_store::stamped) {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            "Review the saved release before applying these writes.",
        )));
    } else {
        None
    };
    let mut writes = request.writes;
    in_scope(cluster.as_ref(), project, &writes).await?;
    if class == PlanClass::DeleteProject {
        return project_deletion::apply(&planner, cluster.as_ref(), project, &writes).await;
    }
    check_takes(cluster.as_ref(), project, &mut writes).await?;
    fill(cluster.as_ref(), project, &mut writes).await?;
    if let Some(record) = &mut candidate {
        record.begin(cluster.as_ref()).await?;
    }
    let result = write_plan(cluster.as_ref(), project, &writes).await;
    if let Some(record) = &mut candidate {
        let published = record.finish(cluster.as_ref(), result.is_ok()).await;
        if result.is_ok() && published.is_err() {
            return Err(ApiError::from(Problem::new(
                Kind::Conflict,
                "The resources were written but the release index could not be confirmed. Inspect the project before retrying.",
            )));
        }
    }
    let applied = result?;
    report_used(state, cluster.as_ref(), &changes.changes, request.via).await;
    Ok(applied)
}

#[expect(
    clippy::disallowed_types,
    reason = "sparse applies of rendered objects of any kind"
)]
fn claim_edits(plan: &mut Plan, mut ownership: std::collections::BTreeMap<String, Value>) {
    // The catalog owns the complete desired object. Share just the edited fields with
    // Zeabur so upgrades can distinguish them from defaults.
    let mut claims = Vec::new();
    for object in &plan.objects {
        if let Write::Apply {
            body,
            field_manager: FieldManager::Catalog,
            ..
        } = &object.write
            && let Some(mut fields) = ownership.remove(&templates::object_key(body))
        {
            templates::complete_atomic_maps(&mut fields, body, &object.raw_after);
            let mut claim = object.clone();
            claim.write = Write::Apply {
                body: fields,
                field_manager: FieldManager::Zeabur,
                take: Vec::new(),
            };
            claim.changes.clear();
            claim.warnings.clear();
            claim.before.clone_from(&claim.after);
            claim.before_yaml.clone_from(&claim.after_yaml);
            claims.push(claim);
        }
    }
    plan.objects.extend(claims);
}

/// The writes of `plan`, as `apply` takes them back.
#[must_use]
pub fn reviewed(plan: &Plan) -> Vec<ReviewedWrite> {
    plan.objects
        .iter()
        .map(|o| ReviewedWrite {
            target: o.target.clone(),
            write: o.write.clone(),
            fills: o.fills.clone(),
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
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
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
    let the_namespace = group.is_empty()
        && target.plural == "namespaces"
        && target.kind == "Namespace"
        && target.name == project;
    if resource.namespaced == namespace || (namespace && !the_namespace) {
        return Some("it is neither in the project's namespace nor the project's Namespace");
    }
    if let Write::Create { body } | Write::Apply { body, .. } = &write.write {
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

/// Refuses a forced apply whose object has a conflict that its `take` does not list: another
/// manager changed that field after the plan, and the force would overwrite it unseen. The
/// apply then names the `resourceVersion` this check read, so kube-apiserver refuses it with
/// `409 Conflict` when the object changed after the check [k8s-concurrency].
///
/// [k8s-concurrency]: https://kubernetes.io/docs/reference/using-api/api-concepts/#resource-versions
///
/// # Errors
///
/// `409` naming the fields; what kube-apiserver answers the read and the dry run.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a reviewed apply holds an object of any kind"
)]
async fn check_takes(
    cluster: &dyn Cluster,
    project: &str,
    writes: &mut [ReviewedWrite],
) -> Result<(), ApiError> {
    for reviewed in writes {
        let target = write_request(project, &reviewed.target, &reviewed.write).target;
        let Write::Apply {
            body,
            field_manager,
            take,
        } = &mut reviewed.write
        else {
            continue;
        };
        if take.is_empty() {
            continue;
        }
        let found = cluster
            .find_object(&target.resource(), target.namespace(), &target.name)
            .await
            .map_err(|e| {
                ApiError::from(e.into_problem(&format!("{} {}", target.kind, target.name)))
            })?;
        if let Some(version) = found.and_then(|f| f.metadata.resource_version)
            && let Some(metadata) = body.get_mut("metadata").and_then(Value::as_object_mut)
        {
            metadata.insert("resourceVersion".to_owned(), Value::String(version));
        }
        let object: zeabur_kube::DynamicObject = serde_json::from_value(body.clone())
            .map_err(|e| ApiError::from(Problem::new(Kind::BadRequest, e.to_string())))?;
        let conflicts =
            crate::conflicts::conflicts(cluster, &target, field_manager.name(), &object, None)
                .await?;
        let unseen: Vec<&str> = conflicts
            .iter()
            .filter(|c| !take.contains(&c.field))
            .map(|c| c.field.as_str())
            .collect();
        if !unseen.is_empty() {
            return Err(ApiError::from(Problem::new(
                Kind::Conflict,
                format!(
                    "Fields of {} {} changed after the plan: {}. Plan again to see them.",
                    target.kind,
                    target.name,
                    unseen.join(", ")
                ),
            )));
        }
    }
    Ok(())
}

/// Writes into the Secrets of `writes` the values the plan left to the apply: a new deploy key,
/// the keys of an S3 destination read as the person, and new random values.
///
/// # Errors
///
/// What [`deploy_keys::private_key`], [`s3_destinations::keys`] and [`random_value`] refuse;
/// `400` for a fill on a write without `stringData`.
async fn fill(
    cluster: &dyn Cluster,
    project: &str,
    writes: &mut [ReviewedWrite],
) -> Result<(), ApiError> {
    for reviewed in writes {
        let mut values = Vec::new();
        for fill in &reviewed.fills {
            match fill {
                Fill::DeployKey => values.push((
                    zeabur_plan::SSH_PRIVATE_KEY.to_owned(),
                    deploy_keys::private_key(project)?,
                )),
                Fill::S3Keys(copy) => {
                    let (access, secret) =
                        s3_destinations::keys(cluster, &copy.destination).await?;
                    values.push((copy.access_key_id.clone(), access));
                    values.push((copy.secret_access_key.clone(), secret));
                }
                Fill::Random { values: random } => {
                    for (key, how) in random {
                        values.push((key.clone(), random_value(*how)?));
                    }
                }
                Fill::Sealed { .. } | Fill::S3CredentialsFile { .. } => {
                    return Err(ApiError::from(Problem::new(
                        Kind::BadRequest,
                        format!(
                            "The write of {} fills in a value that a project's plan never makes.",
                            reviewed.target.name
                        ),
                    )));
                }
            }
        }
        if values.is_empty() {
            continue;
        }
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

/// A new value as `how` asks.
///
/// # Errors
///
/// `400` for fewer than 12 or more than 64 bytes; `500` when the system random number generator
/// fails.
fn random_value(how: Random) -> Result<String, ApiError> {
    if !(12..=64).contains(&how.bytes) {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("A random value has 12 to 64 bytes, not {}.", how.bytes),
        )));
    }
    let bytes = zeabur_core::crypto::random_bytes(usize::from(how.bytes)).map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("Zeabur could not make a random value: {e}."),
        ))
    })?;
    Ok(match how.encoding {
        RandomEncoding::Hex => zeabur_core::crypto::hex(&bytes),
        RandomEncoding::Base64url => {
            use base64::Engine as _;
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
        }
    })
}

/// `writes` in the steps they are sent in: a new Namespace first, then what goes in it.
/// kube-apiserver refuses a dry run in a namespace that does not exist yet, so each step is
/// dry-run just before it is sent.
fn steps(writes: &[ReviewedWrite]) -> Vec<Vec<&ReviewedWrite>> {
    let (namespaces, rest): (Vec<&ReviewedWrite>, Vec<&ReviewedWrite>) = writes
        .iter()
        .partition(|w| !w.target.namespaced() && matches!(w.write, Write::Create { .. }));
    // A sparse apply cannot be dry-run until its full template object exists.
    let (claims, objects): (Vec<_>, Vec<_>) = rest.into_iter().partition(|w| {
        matches!(
            w.write,
            Write::Apply {
                field_manager: FieldManager::Zeabur,
                ..
            }
        ) && writes.iter().any(|first| {
            first.target == w.target
                && matches!(
                    first.write,
                    Write::Apply {
                        field_manager: FieldManager::Catalog,
                        ..
                    }
                )
        })
    });
    [namespaces, objects, claims]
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
        let requests: Vec<WriteRequest> = step
            .iter()
            .map(|w| write_request(namespace, &w.target, &w.write))
            .collect();
        match crate::writes::send(cluster, &requests).await {
            Ok(written) => applied.extend(
                step.iter()
                    .zip(written)
                    .map(|(w, written)| Applied::of(w.target.clone(), written)),
            ),
            Err(stopped) => {
                applied.extend(
                    step.iter()
                        .zip(stopped.written)
                        .map(|(w, written)| Applied::of(w.target.clone(), written)),
                );
                let Some((reviewed, write)) =
                    step.get(stopped.index).zip(requests.get(stopped.index))
                else {
                    return Err(ApiError::from(stopped.error.into_problem("a write")));
                };
                let lost = stopped.error.is_lost() && !stopped.dry_run;
                let problem =
                    refused(cluster, namespace, &reviewed.target, write, stopped.error).await;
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
    Ok(applied)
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
            field: creations::refused_field(&problem),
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
        body: crate::writes::body(write),
        dry_run: false,
    }
}
