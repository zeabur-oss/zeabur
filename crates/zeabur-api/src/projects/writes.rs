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

mod autoscalers;
pub(crate) mod certificates;
mod creations;
mod deletions;
mod edits;
mod files;
mod made;
mod namespace;
mod pods;
pub(crate) mod preview;
mod project_deletion;
pub(super) mod release_store;
pub(crate) mod releases;
mod resume;
pub(crate) mod risk;
mod secrets;
mod stores;
mod template_upgrade;
pub(crate) mod terminal;
mod uptime_checks;
mod volumes;

use std::sync::Arc;

use axum::extract::State;
use creations::served_kinds;
use deletions::{
    deleted, network_policies_opened, public_ports_blocked, reclaim_policies, refuse_unread_users,
    still_deleted, takes_dependents, unread_users, with_plurals,
};
use edits::edited_objects;
use namespace::compute_namespace;
pub(super) use namespace::node_capacity;
use releases::releases_to_roll_back;
use secrets::{as_text, copied_values, read_values, secret_values};
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use utoipa::ToSchema;
use volumes::storage_class;
use zeabur_apply::{Step, run, to_end};
use zeabur_core::problem::{AppliedObject, Kind, Problem, ProblemAt};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, ObjectTarget, WriteRequest};
use zeabur_plan::{
    Change, ChangeReads, ClusterInputs, ErrorKind, FieldManager, Fill, Input, Plan, PlanClass,
    PlanError, PlanRequest, PlanSettings, PlannedObject, Random, RandomEncoding, Reads,
    ResumedObject, Target, Write, class_of,
};

use crate::cluster::s3_destinations;
use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::members::apps;
use crate::projects::{deploy_keys, snapshot, templates};
use crate::sealing as token;
use crate::settings::Settings;

/// What a person asks to change in a project, as one plan.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ProjectPlanRequest {
    /// The changes, applied in order.
    pub changes: Vec<Change>,
    /// The objects of the plan that an earlier apply of the same changes stopped in, to plan
    /// only what is left; empty for a first plan.
    #[serde(default)]
    pub resume: Vec<ResumedObject>,
}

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
    /// The databases it creates whose data goes with their container.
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
    /// For an object a `create` makes or an `edit` writes, the index of that change in the
    /// request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<usize>,
}

/// The writes of a plan to carry out.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApplyRequest {
    /// The changes the plan was made from: a tools pod is built from them at apply, and a
    /// project's deletion waits for its databases.
    pub changes: Vec<Change>,
    /// The `resume` the plan was made with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resume: Vec<ResumedObject>,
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
    /// `target` as kube-apiserver answered its write in `made`, by the name it gave.
    fn of(target: Target, made: AppliedObject) -> Self {
        Self {
            target: Target {
                name: made.name,
                ..target
            },
            resource_version: made.resource_version,
            uid: made.uid,
            generation: made.generation,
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

/// The plan of `request` with what follows from it: the checks of the domains it removes.
async fn compute(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    resume: &[ResumedObject],
    now: &str,
    read_at: Timestamp,
    settings: &Settings,
) -> Result<Plan, ApiError> {
    let mut request = request.clone();
    let left = uptime_checks::left(cluster, project, &request, resume).await?;
    request.changes.extend(left);
    let plan = compute_changes(cluster, project, &request, resume, now, read_at, settings).await?;
    let follow = uptime_checks::follow(cluster, project, &request, &plan).await?;
    if follow.is_empty() {
        return Ok(plan);
    }
    request.changes.extend(follow);
    let mut plan =
        compute_changes(cluster, project, &request, resume, now, read_at, settings).await?;
    uptime_checks::delete_last(&mut plan);
    Ok(plan)
}

/// Reads what a plan needs and computes it.
async fn compute_changes(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    resume: &[ResumedObject],
    now: &str,
    read_at: Timestamp,
    settings: &Settings,
) -> Result<Plan, ApiError> {
    let cluster_issuer = settings.domains.cluster_issuer.as_deref();
    let objects = cluster
        .namespace_objects(project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(project)))?;
    let routes = objects.http_routes.clone();
    let (snapshot, unreadable) = snapshot(objects, read_at);
    refuse_unread_users(request, &unreadable)?;
    let kinds = served_kinds(cluster, request).await?;
    let expanded = stores::with_parts(cluster, project, request, &snapshot, &unreadable).await?;
    let request = &*expanded.request;
    let request = &*autoscalers::with_autoscalers(cluster, project, request, &kinds).await?;
    let wanted = ChangeReads::of(&request.changes);
    let gateways = if wanted.gateways {
        super::gateways::attachable(cluster, project).await.ok()
    } else {
        Some(Vec::new())
    };
    let secret_values = secret_values(cluster, project, request, &unreadable).await?;
    let releases = releases_to_roll_back(cluster, project, request, &snapshot).await?;
    let storage_classes = storage_classes(cluster, wanted.storage_classes).await?;
    let servers = if wanted.servers {
        Some(super::servers::read(cluster).await?)
    } else {
        None
    };
    let certificates = certificates::checked(request, now)?;
    let issuers = certificates::issuers(cluster, request, &snapshot, cluster_issuer).await;
    let (mut objects, runs, builds_refused) = edited_objects(
        cluster,
        project,
        request,
        resume,
        wanted.builds,
        &expanded.objects,
    )
    .await?;
    objects.extend(certificates::issued(cluster, project, request, &snapshot).await);
    let made = made::made_reads(cluster, project, wanted.made).await?;
    let reclaim_policies =
        reclaim_policies(cluster, request, resume, &snapshot, &routes, &objects).await?;
    let reloader = if wanted.config_reload {
        crate::cluster::config_reload::runs(crate::cluster::config_reload::read(cluster).await.0)
    } else {
        None
    };
    let mut plan = zeabur_plan::plan_left(
        Input {
            snapshot: &snapshot,
            http_routes: &routes,
            now,
            reads: &Reads {
                unreadable: &unreadable,
                file_modes: &files::modes(cluster, &snapshot, request).await?,
                secret_values: &secret_values,
                releases: &releases,
                objects: &objects,
                build_runs: runs.as_deref(),
                builds_refused,
                reclaim_policies: &reclaim_policies,
                issuers: &issuers,
                certificates: &certificates,
                known_hosts: &deploy_keys::host_lines(request)?,
                made: made.as_ref(),
                ..Reads::default()
            },
            cluster: ClusterInputs {
                gateways: gateways.as_deref(),
                storage_classes: storage_classes.as_deref(),
                reloader,
                kinds: &kinds,
                users_unread: !unread_users(&unreadable).is_empty(),
                servers: servers.as_deref(),
                ..ClusterInputs::default()
            },
            settings: PlanSettings {
                cluster_issuer,
                build_registry: settings.builds.registry.as_deref(),
                public_url: settings.public_url.as_deref(),
            },
        },
        request,
        resume,
    )
    .map_err(|error| expanded.at_asked(plan_problem(error)))?;
    stores::refuse_taken_secrets(&plan, &snapshot, project)?;
    plan.warnings.extend(expanded.warnings.iter().cloned());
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
    Ok(plan)
}

/// [`compute`], or [`terminal::compute`] for a terminal's change. `now` is when the plan was
/// made; `read_at` is the server's clock as the cluster is read.
#[expect(
    clippy::too_many_arguments,
    reason = "one per part of the request and of the server"
)]
async fn compute_any(
    planner: &terminal::Planner<'_>,
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    resume: &[ResumedObject],
    now: &str,
    read_at: Timestamp,
    settings: &Settings,
    catalog: &zeabur_catalog::Catalog,
    candidate: Option<&release_store::Candidate>,
) -> Result<Plan, ApiError> {
    made::refuse_unknown_roots(request)?;
    let plan = match class_of(&request.changes).map_err(plan_problem)? {
        PlanClass::DebugContainer | PlanClass::ClusterTools => {
            terminal::compute(planner, cluster, project, request, now).await
        }
        PlanClass::ForceDeleteProject => {
            project_deletion::compute_force(
                cluster,
                project,
                request,
                now,
                settings.own_namespaces(),
            )
            .await
        }
        PlanClass::DeleteProject => {
            project_deletion::compute(
                planner,
                cluster,
                project,
                request,
                now,
                read_at,
                settings.own_namespaces(),
            )
            .await
        }
        class @ (PlanClass::Namespace | PlanClass::CreateProject) => {
            let creating = class == PlanClass::CreateProject;
            compute_namespace(cluster, project, request, resume, now, creating).await
        }
        PlanClass::UpgradeTemplate => {
            template_upgrade::compute(
                cluster,
                catalog,
                settings.domains.cluster_issuer.as_deref(),
                project,
                request,
                candidate,
            )
            .await
        }
        PlanClass::Objects => {
            compute(cluster, project, request, resume, now, read_at, settings).await
        }
    }?;
    for object in &plan.objects {
        apps::refuse_write(&settings.identity, project, &object.target)?;
    }
    Ok(plan)
}

/// Computes the writes a change needs and returns them; writes nothing.
#[utoipa::path(post, path = "/api/v1/projects/{project}/plan", tag = "projects",
    operation_id = "planProject",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = ProjectPlanRequest,
    responses((status = 200, body = PlanResponse),
              Problems<400>,
              Problems<404>,
              Problems<409>,
              Problems<422>,
              Problems<503>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
    Path(project): Path<String>,
    Json(ProjectPlanRequest { changes, resume }): Json<ProjectPlanRequest>,
) -> Result<Json<PlanResponse>, ApiError> {
    let request = PlanRequest { changes };
    let response = build_plan(&state, cluster, handoff, &project, request, &resume).await?;
    Ok(Json(response))
}

/// `request` with its imports opened, once what its forms name is known to exist.
async fn checked(
    state: &AppState,
    cluster: &dyn Cluster,
    catalog: &zeabur_catalog::Catalog,
    project: &str,
    request: PlanRequest,
) -> Result<PlanRequest, ApiError> {
    let wait_image = &state.settings.terminal.debug_image;
    let request = super::compose::open(cluster, catalog, project, wait_image, request).await?;
    templates::check_forms(catalog, &request)?;
    s3_destinations::check_copies(cluster, &request).await?;
    Ok(request)
}

async fn build_plan(
    state: &AppState,
    cluster: Arc<dyn Cluster>,
    handoff: Option<crate::access::Handoff>,
    project: &str,
    request: PlanRequest,
    resume: &[ResumedObject],
) -> Result<PlanResponse, ApiError> {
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
        zeabur: &state.own,
    };
    let catalog = crate::cluster::catalog::current(state).await.templates;
    let request = checked(state, cluster.as_ref(), &catalog, project, request).await?;
    let candidate = release_store::prepare(
        cluster.as_ref(),
        &catalog,
        project,
        state.settings.domains.cluster_issuer.as_deref(),
        &request,
        resume,
    )
    .await?;
    let templates::Opened {
        request: opened,
        mut ownership,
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
    let mut plan = compute_any(
        &planner,
        cluster.as_ref(),
        project,
        &opened,
        resume,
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
    let in_namespace = matches!(
        class,
        PlanClass::Objects | PlanClass::Namespace | PlanClass::UpgradeTemplate
    );
    if in_namespace || matches!(class, PlanClass::CreateProject) {
        resume::leave_out_done(cluster.as_ref(), project, resume, &mut plan, &mut ownership)
            .await?;
    }
    if in_namespace {
        let dry_run =
            creations::dry_run(cluster.as_ref(), project, &mut plan, &mut ownership).await;
        if matches!(class, PlanClass::UpgradeTemplate) {
            dry_run.map_err(template_upgrade::refused)?;
        } else {
            dry_run?;
        }
    }
    for (index, warnings) in pods::dry_run(cluster.as_ref(), project, &opened, &plan).await? {
        if let Some(object) = plan.objects.get_mut(index) {
            object.warnings.extend(warnings);
        }
    }
    claim_edits(&mut plan, ownership);
    plan.warnings.extend(placed);
    creations::warnings_without_secret_values(&mut plan);
    let preview = preview::read(cluster.as_ref(), project, &plan, &opened).await?;
    let unproven = preview::unproven_commands(&opened.changes, &plan, &preview)?;
    plan.warnings.extend(unproven);
    let risk = risk::weigh_plan(&opened.changes, &plan.objects, &preview);
    let gaps = if creations::from_yaml(&opened) {
        creations::gaps(project, &plan)
    } else {
        Vec::new()
    };
    if let Some(candidate) = candidate {
        plan.objects.splice(0..0, candidate.record);
    }
    secrets::hide_edits(&mut plan, &request)?;
    Ok(PlanResponse {
        plan,
        preview,
        risk,
        gaps,
    })
}

/// The template's object that `object` creates as `zeabur-catalog`, so an upgrade's apply owns what
/// the install wrote. One with generated values is not it: a second apply would have other values.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn catalog_creation(object: &PlannedObject) -> Option<&Value> {
    let Write::Create { body } = &object.write else {
        return None;
    };
    (object.fills.is_empty() && zeabur_apply::of_template(body)).then_some(body)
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
              Problems<422>,
              Problems<503>))]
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
    let changes = PlanRequest {
        changes: request.changes,
    };
    let class = class_of(&changes.changes).map_err(plan_problem)?;
    if class == PlanClass::ClusterTools {
        // Zeabur's own service account writes a tools pod, so the pod is built here from the
        // request, after the person's access check, and never taken from the browser.
        let planner = terminal::Planner {
            settings: &state.settings.terminal,
            person,
            handoff: handoff.as_ref(),
            zeabur: &state.own,
        };
        let made_at = token::whole_second((state.clock)())?.to_string();
        let plan =
            terminal::compute(&planner, cluster.as_ref(), project, &changes, &made_at).await?;
        let namespace = state.settings.terminal.namespace.clone();
        let zeabur = Arc::clone(crate::tools::client(&state.own, &namespace).await?);
        let writes = reviewed(&plan);
        return to_end(async move { write_plan(zeabur.as_ref(), &namespace, &writes).await }).await;
    }
    if takes_dependents(&changes.changes) {
        let fresh = Box::pin(build_plan(
            state,
            Arc::clone(&cluster),
            None,
            project,
            changes.clone(),
            &request.resume,
        ))
        .await?;
        let fresh = reviewed(&fresh.plan);
        still_deleted(&request.writes, &fresh)?;
        stores::refuse_added_parts(&request.writes, &fresh)?;
    }
    let mut writes = request.writes;
    in_scope(cluster.as_ref(), project, &writes).await?;
    for write in &writes {
        apps::refuse_write(&state.settings.identity, project, &write.target)?;
    }
    check_takes(cluster.as_ref(), project, &mut writes).await?;
    fill(cluster.as_ref(), project, &changes, &mut writes).await?;
    super::volume_restores::check_restores(cluster.as_ref(), project, &writes, (state.clock)())
        .await?;
    let (project, person) = (project.to_owned(), person.to_owned());
    let (state, via) = (state.clone(), request.via);
    to_end(async move {
        let applied = write_plan(cluster.as_ref(), &project, &writes).await?;
        if class == PlanClass::DeleteProject {
            let planner = terminal::Planner {
                settings: &state.settings.terminal,
                person: &person,
                handoff: handoff.as_ref(),
                zeabur: &state.own,
            };
            project_deletion::delete_tools_pods(&planner, cluster.as_ref(), &project).await;
        }
        tokio::spawn(async move {
            report_used(&state, cluster.as_ref(), &changes.changes, via).await;
        });
        Ok(applied)
    })
    .await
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
        if let Write::Create { body }
        | Write::Apply {
            body,
            field_manager: FieldManager::Catalog,
            ..
        } = &object.write
            && let Some(fields) = ownership.remove(&templates::object_key(body))
        {
            let mut claim = object.clone();
            claim.write = Write::Apply {
                uid: claim.uid.clone(),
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
    let body = zeabur_apply::body_meta(
        &write.write,
        &target.api_version,
        &target.kind,
        &target.name,
    )?;
    match body {
        Err(reason) => Some(reason),
        Ok(meta)
            if meta
                .namespace
                .as_deref()
                .is_some_and(|n| namespace || n != project) =>
        {
            Some("its body names another namespace")
        }
        Ok(_) => None,
    }
}

/// Refuses a forced apply whose object has a conflict that its `take` does not list with the
/// same value: someone changed that field after the plan, and the force would overwrite it
/// unseen. An apply without a `resourceVersion` then names the one this check read, so
/// kube-apiserver refuses it with `409 Conflict` when the object changed after the check
/// [k8s-concurrency].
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
            ..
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
        if let Some(version) = found
            .as_ref()
            .and_then(|f| f.metadata.resource_version.clone())
            && let Some(metadata) = body.get_mut("metadata").and_then(Value::as_object_mut)
        {
            metadata
                .entry("resourceVersion")
                .or_insert(Value::String(version));
        }
        let object: zeabur_kube::DynamicObject = serde_json::from_value(body.clone())
            .map_err(|e| ApiError::from(Problem::new(Kind::BadRequest, e.to_string())))?;
        let conflicts = crate::conflicts::conflicts(
            cluster,
            &target,
            field_manager.name(),
            &object,
            found.as_ref(),
        )
        .await?;
        let unseen: Vec<&str> = conflicts
            .iter()
            .filter(|c| !take.iter().any(|t| t.field == c.field && t.now == c.now))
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
/// the keys of an S3 destination and the values of another Secret read as the person, and new
/// random values for the keys that the Secret does not have.
///
/// # Errors
///
/// What [`deploy_keys::private_key`], [`s3_destinations::keys`], [`copied_values`],
/// [`read_values`], [`as_text`] and [`random_value`] refuse;
/// `400` for a fill on a write without `stringData`.
async fn fill(
    cluster: &dyn Cluster,
    project: &str,
    changes: &PlanRequest,
    writes: &mut [ReviewedWrite],
) -> Result<(), ApiError> {
    for reviewed in writes {
        let mut values = Vec::new();
        for fill in &reviewed.fills {
            match fill {
                Fill::EditedKey { change, key } => {
                    let value =
                        secrets::edited_key(&reviewed.target, changes.changes.get(*change), key)?;
                    values.push((key.clone(), value));
                }
                Fill::KeptFile { change } => {
                    files::fill(
                        &reviewed.target,
                        &mut reviewed.write,
                        changes.changes.get(*change),
                    )?;
                }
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
                Fill::SecretValues(copy) => {
                    values.extend(copied_values(cluster, project, copy).await?);
                }
                Fill::Random { values: random } => {
                    // A merge is into a Secret that exists. A value it has stays: the password
                    // of a backup repository opens the backups taken with it.
                    let mut held = if matches!(reviewed.write, Write::MergePatch { .. }) {
                        read_values(cluster, project, &reviewed.target.name).await?
                    } else {
                        std::collections::BTreeMap::new()
                    };
                    for (key, how) in random {
                        let value = match held.remove(key) {
                            Some(value) => as_text(&reviewed.target.name, key, value)?,
                            None => random_value(*how)?,
                        };
                        values.push((key.clone(), value));
                    }
                }
                Fill::OwnerUid => {}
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
        reviewed.write.set_string_data(values).ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::BadRequest,
                format!(
                    "The write of {} fills in values but writes no stringData.",
                    reviewed.target.name
                ),
            ))
        })?;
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

/// Sends `writes` in order and returns what kube-apiserver confirmed.
async fn write_plan(
    cluster: &dyn Cluster,
    namespace: &str,
    writes: &[ReviewedWrite],
) -> Result<Vec<Applied>, ApiError> {
    let steps: Vec<Step> = writes
        .iter()
        .map(|w| Step {
            request: write_request(namespace, &w.target, &w.write),
            shown: shown(&w.target),
            change: w.change,
            owned: w.fills.contains(&Fill::OwnerUid),
        })
        .collect();
    let applied = run(cluster, &steps).await?;
    Ok(writes
        .iter()
        .zip(applied)
        .map(|(w, made)| Applied::of(w.target.clone(), made))
        .collect())
}

/// `target` as a problem names it. Its namespace is the project's, which the person is in.
fn shown(target: &Target) -> String {
    format!("{} {}", target.kind, target.name)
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
        body: zeabur_apply::body(write),
        dry_run: false,
    }
}
