//! The write endpoints of layer L1: plan, then apply.
//!
//! # Plan, then apply
//!
//! `plan` reads the project as the person, computes the writes ([`zeabur_plan::plan`]) and returns
//! them with a token. Nothing is written. `apply` takes only the token: it opens it (the token is
//! encrypted and authenticated), checks the expiry, that the person is the one who planned, and
//! that every object it writes still has the `resourceVersion` it was planned against; then it
//! computes the same writes again, sends each as a dry run with strict field validation, and only
//! when all pass, sends them for real. Each write repeats the `resourceVersion` precondition, so an
//! object changed between the check and the write fails with `409` instead of being overwritten.
//! Of many applies of one plan, exactly one succeeds.
//!
//! A deletion is planned and applied the same way: its write is a `DELETE` with preconditions on
//! the object's `uid` and `resourceVersion` ([`zeabur_kube::Preconditions`]), dry-run first like
//! every write. Its plan also says what goes with the object. For a NetworkPolicy, it says which
//! services and connections the policy no longer holds back
//! (`zeabur_modules::network_policy::opened_without`).
//!
//! A plan that writes several objects is not one transaction: kube-apiserver has none across
//! objects. The dry run catches what validation and admission would refuse; a write that fails
//! after earlier ones succeeded answers with a problem naming the objects already written.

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
    Reads, Write,
};

use crate::cluster::s3_destinations;
use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::plan_token::{self as token, Claims, LIFETIME_SECONDS, PlanKey, TokenError};
use crate::projects::{deploy_keys, snapshot, templates};
use crate::settings::Settings;

/// A plan and the token that applies it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlanResponse {
    /// Send this to `apply` to carry out exactly this plan.
    pub token: String,
    /// When the token stops working.
    pub expires_at: Timestamp,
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

/// The token of a plan to apply.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApplyRequest {
    /// The token `plan` returned.
    pub token: String,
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
    pub target: zeabur_plan::Target,
    /// Its `resourceVersion` after the write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_version: Option<String>,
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

fn key(state: &AppState) -> Result<Arc<PlanKey>, ApiError> {
    state.plan_key.clone().ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "Zeabur could not make a token key when it started, so it cannot plan changes.",
        ))
    })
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

/// Computes the writes a change needs and returns them with a token; writes nothing.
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
    let key = key(&state)?;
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
        digest: rendered,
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
    let expires_at = token::expiry(now)?;
    let claims = Claims {
        person: identity.username,
        groups: identity.groups,
        project,
        request,
        versions: zeabur_plan::versions(&plan),
        templates: rendered,
        made_at,
        expires_at: expires_at.as_second(),
    };
    let token = token::sign(&key, &claims).map_err(|_random| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "The system random number generator failed, so Zeabur could not seal the plan.",
        ))
    })?;
    Ok(Json(PlanResponse {
        token,
        expires_at,
        plan: plan.without_secret_values(),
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

/// The problem for a plan token that does not open.
pub(crate) fn token_problem(error: TokenError) -> ApiError {
    let kind = match error {
        TokenError::Expired => Kind::PlanExpired,
        TokenError::Altered | TokenError::Malformed => Kind::BadRequest,
    };
    let detail = match error {
        TokenError::Expired => "The plan expired.",
        TokenError::Altered => "The plan token was altered, or it is not from this server.",
        TokenError::Malformed => "The plan token is malformed.",
    };
    let mut problem = Problem::new(kind, detail);
    let (fix, key) = match error {
        TokenError::Expired => (
            "Plans last ten minutes. Make the plan again.",
            zeabur_core::message::Message::new("problem.planExpired.fix.again")
                .with("minutes", (LIFETIME_SECONDS / 60).to_string()),
        ),
        TokenError::Altered | TokenError::Malformed => (
            "Make the plan again; a plan applies only with the token it came with, \
             unchanged, on the server that made it.",
            zeabur_core::message::Message::new("problem.badRequest.fix.planToken"),
        ),
    };
    problem.fix_for_occasion(fix, key);
    ApiError::from(problem)
}

/// Carries out a plan by its token: checks it, dry-runs every write, then writes.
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
    let key = key(&state)?;
    let claims =
        token::verify(&key, &request.token, (state.clock)().as_second()).map_err(token_problem)?;
    let answer = apply_claims(&state, cluster, handoff, &project, &claims, request.via).await;
    crate::measure::submitted(&state, &claims.person, answer.as_ref().map(|_| ()));
    answer.map(|applied| Json(ApplyResponse { applied }))
}

/// Carries out the plan of verified `claims`, as [`apply`] does once the token checks out.
async fn apply_claims(
    state: &AppState,
    cluster: Arc<dyn Cluster>,
    handoff: Option<crate::access::Handoff>,
    project: &str,
    claims: &Claims,
    via: Option<Via>,
) -> Result<Vec<Applied>, ApiError> {
    if claims.project != project {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!(
                "This plan is for project {}, not {project}.",
                claims.project
            ),
        )));
    }
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let planned_by = (claims.person.as_str(), claims.groups.as_slice());
    if (identity.username.as_str(), identity.groups.as_slice()) != planned_by {
        return Err(ApiError::from(Problem::new(
            Kind::Forbidden,
            "Someone else made this plan, or you made it with other group memberships.",
        )));
    }
    let planner = terminal::Planner {
        settings: &state.settings.terminal,
        person: &identity.username,
        handoff: handoff.as_ref(),
        zeabur: state.terminals.as_deref(),
    };
    let opened = templates::open_as_planned(
        &crate::cluster::catalog::current(state).await.templates,
        project,
        state.settings.domains.cluster_issuer.as_deref(),
        claims.request.clone(),
        claims.templates.as_deref(),
    )?;
    let (mut plan, _) = compute_any(
        &planner,
        cluster.as_ref(),
        project,
        &opened,
        &claims.made_at,
        (state.clock)(),
        &state.settings,
    )
    .await?;
    let (namespace, target_cluster) = planner.writer(&claims.request, project, cluster.as_ref())?;
    if zeabur_plan::versions(&plan) != claims.versions {
        return Err(ApiError::from(Problem::new(
            Kind::Changed,
            "Someone changed an object in this plan after the plan was made.",
        )));
    }
    if claims
        .request
        .changes
        .iter()
        .any(Change::is_project_deletion)
    {
        return project_deletion::apply(&planner, cluster.as_ref(), project, &plan).await;
    }
    fill(cluster.as_ref(), project, &mut plan).await?;
    let applied = write_plan(target_cluster, namespace, &plan).await?;
    report_used(state, cluster.as_ref(), &claims.request.changes, via).await;
    Ok(applied)
}

/// Writes into the Secrets of `plan` the values the plan left to the apply: a new deploy key, and
/// the keys of an S3 destination read as the person.
///
/// # Errors
///
/// What [`deploy_keys::private_key`] and [`s3_destinations::keys`] refuse.
async fn fill(cluster: &dyn Cluster, project: &str, plan: &mut Plan) -> Result<(), ApiError> {
    for object in &mut plan.objects {
        let values = match &object.fill {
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
        let string_data = object.write.string_data_mut().ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::Internal,
                format!("The plan fills {} without writing it.", object.target.name),
            ))
        })?;
        string_data.extend(values.into_iter().map(|(k, v)| (k, Value::String(v))));
    }
    Ok(())
}

/// Dry-runs and then writes every object of `plan`, in order.
async fn write_plan(
    cluster: &dyn Cluster,
    namespace: &str,
    plan: &Plan,
) -> Result<Vec<Applied>, ApiError> {
    let writes: Vec<(zeabur_plan::Target, WriteRequest)> = plan
        .objects
        .iter()
        .map(|object| {
            (
                object.target.clone(),
                write_request(namespace, &object.target, &object.write),
            )
        })
        .collect();
    dry_run(cluster, namespace, plan, &writes).await?;
    let mut applied = Vec::new();
    for (target, write) in writes {
        match write_once(cluster, &target, &write).await {
            Ok(written) => {
                applied.push(Applied {
                    target,
                    resource_version: written.resource_version,
                });
            }
            Err(error) => {
                let problem = refused(cluster, namespace, &target, &write, error).await;
                return Err(ApiError::from(refusal(problem, plan, &target, &applied)));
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

/// Writes `write`. kube-apiserver makes the `default` ServiceAccount of a new namespace on its
/// own, and may be first; its token is then switched off by a patch.
async fn write_once(
    cluster: &dyn Cluster,
    target: &zeabur_plan::Target,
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

/// The problem for a refused write of `target`: the document it came from, when a create made
/// it; what the apply wrote before it; no Secret's value.
/// Sends each write as a dry run first, so a refusal stops the plan before anything changes.
async fn dry_run(
    target_cluster: &dyn Cluster,
    namespace: &str,
    plan: &Plan,
    writes: &[(zeabur_plan::Target, WriteRequest)],
) -> Result<(), ApiError> {
    // kube-apiserver refuses a dry run in a namespace that does not exist yet.
    let new_namespace = writes
        .iter()
        .any(|(target, write)| !target.namespaced() && matches!(write.body, WriteBody::Create(_)));
    for (target, write) in writes {
        if new_namespace && target.namespaced() {
            continue;
        }
        let dry = WriteRequest {
            dry_run: true,
            ..write.clone()
        };
        if let Err(error) = target_cluster.write(&dry).await {
            let problem = refused(target_cluster, namespace, target, write, error).await;
            return Err(ApiError::from(refusal(problem, plan, target, &[])));
        }
    }
    Ok(())
}

fn refusal(
    mut problem: Problem,
    plan: &Plan,
    target: &zeabur_plan::Target,
    applied: &[Applied],
) -> Problem {
    problem.at = change_of(plan, target).map(|change| ProblemAt {
        change,
        line: None,
        field: problem.fields.first().map(|f| f.field.clone()),
    });
    problem.applied = applied
        .iter()
        .map(|a| AppliedObject {
            api_version: a.target.api_version.clone(),
            kind: a.target.kind.clone(),
            plural: a.target.plural.clone(),
            name: a.target.name.clone(),
            resource_version: a.resource_version.clone(),
        })
        .collect();
    let mut problem = creations::without_secret_values(problem, plan);
    if !applied.is_empty() {
        let done: Vec<String> = applied
            .iter()
            .map(|a| format!("{} {}", a.target.kind, a.target.name))
            .collect();
        problem.detail = format!("{} Already written: {}.", problem.detail, done.join(", "));
    }
    problem
}

/// The index of the `create` that makes `target`, if one does.
fn change_of(plan: &Plan, target: &zeabur_plan::Target) -> Option<usize> {
    plan.objects
        .iter()
        .find(|o| &o.target == target)
        .and_then(|o| o.change)
}

pub(crate) fn write_request(
    project: &str,
    target: &zeabur_plan::Target,
    write: &Write,
) -> WriteRequest {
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

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_plan::{Plan, PlannedObject, Target, Write};

    fn object(kind: &str, write: Write) -> PlannedObject {
        PlannedObject {
            target: Target {
                api_version: "v1".to_owned(),
                kind: kind.to_owned(),
                plural: format!("{}s", kind.to_lowercase()),
                name: "s3".to_owned(),
            },
            before: None,
            after: None,
            before_yaml: None,
            after_yaml: None,
            changes: Vec::new(),
            owners: Vec::new(),
            resource_version: None,
            write,
            change: None,
            warnings: Vec::new(),
            raw_after: serde_json::Value::Null,
            fill: None,
        }
    }

    #[test]
    fn a_plan_shows_no_secret_value_in_its_writes_and_everything_else_as_it_is() {
        let body = |kind: &str| {
            json!({"apiVersion": "v1", "kind": kind, "metadata": {"name": "s3"},
                   "stringData": {"key": "hunter2"}, "data": {"id": "aWQ="}})
        };
        let patch = Write::Patch {
            operations: vec![
                json!({"op": "test", "path": "/metadata/resourceVersion", "value": "7"}),
                json!({"op": "replace", "path": "/data/id", "value": "bmV3"}),
                json!({"op": "add", "path": "/stringData", "value": {"key": "hunter3"}}),
                json!({"op": "add", "path": "/dataSource", "value": "kept"}),
            ],
        };
        let plan = Plan {
            objects: vec![
                object(
                    "Secret",
                    Write::Create {
                        body: body("Secret"),
                    },
                ),
                object("Secret", patch.clone()),
                object(
                    "Secret",
                    Write::MergePatch {
                        body: json!({"data": {"id": "aWQ=", "gone": null}}),
                    },
                ),
                object(
                    "ConfigMap",
                    Write::Create {
                        body: body("ConfigMap"),
                    },
                ),
                object("ConfigMap", patch),
            ],
            impact: Vec::new(),
            warnings: Vec::new(),
        }
        .without_secret_values();
        let secret_values = ["hunter2", "hunter3", "aWQ=", "bmV3"];
        let shown = serde_json::to_string(&plan.objects[..3]).unwrap();
        for value in secret_values {
            assert!(!shown.contains(value), "{value} in {shown}");
        }
        assert!(shown.contains("\"7\"") && shown.contains("kept"), "{shown}");
        assert!(shown.contains("\"gone\":null"), "{shown}");
        let kept = serde_json::to_string(&plan.objects[3..]).unwrap();
        for value in secret_values {
            assert!(kept.contains(value), "{value} in {kept}");
        }
    }
}
