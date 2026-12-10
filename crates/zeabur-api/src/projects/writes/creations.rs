//! What a plan reads before it creates objects, the kinds the cluster serves, and, once planned,
//! whether kube-apiserver would accept each write (a dry run). A name that is taken is the dry
//! run's `409`. The same dry run gives the object after a write the plan does not compute, such
//! as a Secret's key changes.

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem, ProblemAt};
use zeabur_kube::{Cluster, ClusterError, ServedResource, WriteRequest};
use zeabur_model::Gap;
use zeabur_plan::{Change, Plan, PlanRequest, PlannedObject, RouteKind, ServedKind, Write};

use super::refusals::refused;
use crate::error::{ApiError, get_read, read_problem};

/// Whether `request` creates an object, from YAML, as a client built it, or as a new service.
pub(super) fn creates(request: &PlanRequest) -> bool {
    request.changes.iter().any(|c| {
        matches!(
            c,
            Change::Create { .. }
                | Change::CopyS3Keys(_)
                | Change::CreateBuiltService(_)
                | Change::SetBuild(_)
                | Change::CreateImageService(_)
        )
    })
}

/// Whether `request` creates an object from a person's YAML.
pub(super) fn from_yaml(request: &PlanRequest) -> bool {
    request
        .changes
        .iter()
        .any(|c| matches!(c, Change::Create { yaml: Some(_), .. }))
}

/// Maintenance on an Ingress needs Traefik, though it reads no middleware first.
fn is_ingress_maintenance(change: &Change) -> bool {
    matches!(change, Change::Maintenance(m) if m.enabled && m.route.kind == RouteKind::Ingress)
}

/// The kinds discovery names, for a request that creates objects or Traefik middlewares; none
/// otherwise. Every signed-in person may read discovery (`system:discovery`), so a failed read is
/// a cluster problem and the plan is refused.
pub(super) async fn served_kinds(
    cluster: &dyn Cluster,
    request: &PlanRequest,
) -> Result<Vec<ServedKind>, ApiError> {
    let middlewares = request
        .changes
        .iter()
        .any(|c| zeabur_plan::access::middleware_read(c).is_some() || is_ingress_maintenance(c));
    if !creates(request) && !middlewares {
        return Ok(Vec::new());
    }
    let served = cluster
        .served_resources()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's APIs")))?;
    Ok(served.iter().map(served_kind).collect())
}

fn served_kind(served: &ServedResource) -> ServedKind {
    ServedKind {
        group: served.group.clone(),
        kind: served.kind.clone(),
        plural: served.resource.clone(),
        namespaced: served.namespaced,
    }
}

/// The `409` for `objects` that already exist in project `project`: a create never updates.
pub(super) fn already_exist(objects: &str, project: &str) -> Problem {
    let mut problem = Problem::new(
        Kind::AlreadyExists,
        format!("{objects} already exist in project {project}."),
    );
    problem.summary = problem
        .summary
        .with("objects", objects)
        .with("namespace", project);
    problem.fix_for_occasion(
        "Delete them first, or deploy into another project.",
        Message::new("problem.conflict.fix.alreadyExists"),
    );
    problem
}

/// Sends every write of a plan as a dry run, as the person. What their rights, validation (an
/// object's name too), quotas and admission policies would refuse is refused now, at the object
/// it is about. What kube-apiserver warns about goes on the object.
///
/// The plan shows each object as kube-apiserver answers the dry run, with its defaults
/// ([`zeabur_plan::PlannedObject::answered`]), next to the object as the plan read it. An object
/// the plan did not read ([`zeabur_plan::PlannedObject::after_from_dry_run`]) is read first. A
/// Secret is read and answered without its values. A write that takes a field from Helm, Argo CD
/// or Flux, as the `managedFields` of the answer show, is refused. Discovery is read once, when an
/// entry of `managedFields` is gone from an answer: an entry of a version no longer served is
/// dropped, not taken.
///
/// A YAML edit refused with `422` for a field kube-apiserver does not change in place needs a
/// replace ([`replacement`]): the dry run stops and returns `request` with that edit as a deletion
/// and a creation, to plan again, so the deletion is planned and refused as any other. A form's
/// change does not: what it asks for, such as a bigger claim, is not what a new object gives. The
/// creation of an object deleted earlier in the plan is not tried: its name is still taken until
/// the deletion is real.
pub(super) async fn dry_run(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    plan: &mut Plan,
) -> Result<Option<PlanRequest>, ApiError> {
    let values = secret_values(plan);
    let mut served: Option<Vec<ServedResource>> = None;
    let mut i = 0;
    while let Some(object) = plan.objects.get(i) {
        let deleted_before = plan.objects.iter().take(i).any(|earlier| {
            earlier.target == object.target && matches!(earlier.write, Write::Delete { .. })
        });
        if deleted_before && matches!(object.write, Write::Create { .. }) {
            i += 1;
            continue;
        }
        let read = if object.after_from_dry_run {
            Some(read(cluster, project, &object.target).await?)
        } else {
            object.raw_before.clone()
        };
        let write = WriteRequest {
            dry_run: true,
            ..super::write_request(project, &object.target, &object.write)
        };
        match cluster.write(&write).await {
            Ok(written) => {
                if let Some(object) = plan.objects.get_mut(i) {
                    object.warnings = written.warnings;
                    for warning in &mut object.warnings {
                        scrub_text(warning, &values);
                    }
                    if let Some(answer) = written.object
                        && !matches!(object.write, Write::Delete { .. })
                    {
                        let gone = PlannedObject::gone_versions(read.as_ref(), &answer);
                        let unserved = if gone.is_empty() {
                            Vec::new()
                        } else {
                            if served.is_none() {
                                served = Some(cluster.served_resources().await.map_err(|e| {
                                    ApiError::from(e.into_problem("the cluster's APIs"))
                                })?);
                            }
                            let served = served.as_deref().unwrap_or_default();
                            not_served(served, &object.target.plural, gone)
                        };
                        object
                            .answered(read.as_ref(), answer, &unserved)
                            .map_err(super::plan_problem)?;
                    }
                }
            }
            Err(error) => {
                let edit = request.changes.iter().position(|change| {
                    matches!(change, Change::Edit { resource, name, .. }
                        if resource.resource == object.target.plural && *name == object.target.name)
                });
                if let Some(edit) = edit
                    && let Some(body) = replacement(cluster, project, object, &error).await
                {
                    return Ok(Some(replaced(request, edit, body)));
                }
                let mut problem = refused(cluster, project, &object.target, &write, error).await;
                if problem.kind == Kind::AlreadyExists {
                    problem = every_taken(cluster, project, plan, i, problem).await;
                }
                if let Some(change) = object.change {
                    problem.at = Some(ProblemAt {
                        change,
                        line: None,
                        field: refused_field(&problem),
                    });
                }
                return Err(ApiError::from(scrubbed(problem, values)));
            }
        }
        i += 1;
    }
    Ok(None)
}

/// The object to create in place of `object`, a patch kube-apiserver refused with `error`, when
/// the refusal is a `422` that names a field and a dry run of the creation is refused only because
/// the name is taken: the new object is valid, the field just cannot change in place. `None`
/// otherwise, so the `422` stands. A Secret is not replaced: the plan does not hold its values.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
async fn replacement(
    cluster: &dyn Cluster,
    project: &str,
    object: &PlannedObject,
    error: &ClusterError,
) -> Option<Value> {
    let ClusterError::Status(status) = error else {
        return None;
    };
    if status.code != 422 || !status.names_invalid_field() || object.target.kind == "Secret" {
        return None;
    }
    let Write::Patch { .. } = object.write else {
        return None;
    };
    let body = zeabur_graph::manifest::trim(&object.raw_after);
    let create = WriteRequest {
        dry_run: true,
        ..super::write_request(
            project,
            &object.target,
            &Write::Create { body: body.clone() },
        )
    };
    match cluster.write(&create).await {
        Err(ClusterError::Status(answer))
            if answer.code == 409 && answer.reason == "AlreadyExists" =>
        {
            Some(body)
        }
        Ok(_) | Err(_) => None,
    }
}

/// `request` with change `edit`, a YAML edit, as the creation of `body`, and the deletion of the
/// object it edits added last: the planner deletes before it creates.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn replaced(request: &PlanRequest, edit: usize, body: Value) -> PlanRequest {
    let mut request = request.clone();
    let create = Change::Create {
        object: body,
        yaml: None,
        generate: std::collections::BTreeMap::new(),
    };
    if let Some(change) = request.changes.get_mut(edit) {
        let old = std::mem::replace(change, create);
        if let Change::Edit { resource, name, .. } = old {
            request.changes.push(Change::Delete {
                resource,
                name,
                resource_version: None,
                owned: false,
                with: None,
            });
        }
    }
    request
}

/// `problem`, the `409` to the create at `first`, naming every later create of `plan` whose name
/// is taken too, as their dry runs answer: a template deployed again is refused once, not once per
/// object.
async fn every_taken(
    cluster: &dyn Cluster,
    project: &str,
    plan: &Plan,
    first: usize,
    problem: Problem,
) -> Problem {
    let name = |o: &PlannedObject| format!("{} {}", o.target.kind, o.target.name);
    let mut later = plan.objects.iter().skip(first);
    let mut taken: Vec<String> = later.next().map(name).into_iter().collect();
    for object in later {
        if !matches!(object.write, Write::Create { .. }) {
            continue;
        }
        let write = WriteRequest {
            dry_run: true,
            ..super::write_request(project, &object.target, &object.write)
        };
        if let Err(ClusterError::Status(status)) = cluster.write(&write).await
            && status.code == 409
            && status.reason == "AlreadyExists"
        {
            taken.push(name(object));
        }
    }
    Problem {
        kubernetes: problem.kubernetes,
        ..already_exist(&taken.join(", "), project)
    }
}

/// The field of a created object a refusal is about: the first field kube-apiserver names, or
/// `metadata.name` for a name that is taken.
pub(super) fn refused_field(problem: &Problem) -> Option<String> {
    problem
        .fields
        .first()
        .map(|f| f.field.clone())
        .or_else(|| (problem.kind == Kind::AlreadyExists).then(|| "metadata.name".to_owned()))
}

/// The versions of `versions` at which `served` does not hold the resource `plural`.
fn not_served(served: &[ServedResource], plural: &str, versions: Vec<String>) -> Vec<String> {
    versions
        .into_iter()
        .filter(|version| {
            !served
                .iter()
                .any(|r| r.resource == plural && r.served_at(version))
        })
        .collect()
}

/// `target` in `project` as the person reads it: a `get`, which reads a Secret without its
/// values.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
async fn read(
    cluster: &dyn Cluster,
    project: &str,
    target: &zeabur_plan::Target,
) -> Result<Value, ApiError> {
    let (group, version) = target
        .api_version
        .rsplit_once('/')
        .unwrap_or(("", target.api_version.as_str()));
    let resource = zeabur_kube::ResourceRef::new(group, version, &target.plural, &target.kind);
    let what = format!("{} {}", target.kind, target.name);
    let read = || get_read(group, &target.plural, Some(project), &target.name);
    let found = cluster
        .get_object(&resource, Some(project), &target.name)
        .await
        .map_err(|e| read_problem(e, &what, read()))?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("{what} does not exist in project {project}."),
            ))
        })?;
    serde_json::to_value(found)
        .map_err(|e| read_problem(ClusterError::Decode(e.to_string()), &what, read()))
}

/// `problem` without any value a Secret in `plan` has once written, as written or base64: a
/// message from kube-apiserver or a policy may quote the object, as a `422` to a patch does.
pub(super) fn without_secret_values(problem: Problem, plan: &Plan) -> Problem {
    scrubbed(problem, secret_values(plan))
}

/// `plan` without any value a Secret in it has once written in the warnings of its objects, as
/// [`without_secret_values`] for a problem: an admission webhook or policy may quote the object.
pub(super) fn warnings_without_secret_values(plan: &mut Plan) {
    let values = secret_values(plan);
    if values.is_empty() {
        return;
    }
    for warning in plan.objects.iter_mut().flat_map(|o| &mut o.warnings) {
        scrub_text(warning, &values);
    }
}

/// `problem` without any value a Secret of `writes` holds once written, as
/// [`without_secret_values`] for a plan: at apply, the writes are all there is.
pub(crate) fn without_written_values(problem: Problem, writes: &[super::ReviewedWrite]) -> Problem {
    let mut values = Vec::new();
    for write in writes {
        if is_secret(&write.target) {
            written_values(&write.write, &mut values);
        }
    }
    scrubbed(problem, values)
}

fn scrubbed(problem: Problem, mut values: Vec<String>) -> Problem {
    values.retain(|v| !v.is_empty());
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    if values.is_empty() {
        return problem;
    }
    let Ok(mut json) = serde_json::to_value(&problem) else {
        return problem;
    };
    scrub(&mut json, &values);
    serde_json::from_value(json).unwrap_or(problem)
}

fn is_secret(target: &zeabur_plan::Target) -> bool {
    target.api_version == "v1" && target.kind == "Secret"
}

/// The values the Secrets of `plan` hold once written, as written and in or out of base64, the
/// longest first: those of the object as planned and those of the write, which holds the values
/// the apply fills in.
fn secret_values(plan: &Plan) -> Vec<String> {
    let mut values: Vec<String> = Vec::new();
    for object in plan.objects.iter().filter(|o| is_secret(&o.target)) {
        body_values(&object.raw_after, &mut values);
        written_values(&object.write, &mut values);
    }
    values.retain(|v| !v.is_empty());
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    values
}

/// The values `write` puts in a Secret: in a body's `data` and `stringData`, and in the value of
/// a patch operation on either.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn written_values(write: &Write, values: &mut Vec<String>) {
    match write {
        Write::Create { body } | Write::MergePatch { body } | Write::Apply { body } => {
            body_values(body, values);
        }
        Write::Patch { operations } => {
            for operation in operations {
                let Some(path) = operation.get("path").and_then(Value::as_str) else {
                    continue;
                };
                let Some(value) = operation.get("value") else {
                    continue;
                };
                for key in ["data", "stringData"] {
                    let Some(rest) = path.strip_prefix('/').and_then(|p| p.strip_prefix(key))
                    else {
                        continue;
                    };
                    if rest.is_empty() {
                        body_values(&serde_json::json!({ key: value }), values);
                    } else if rest.starts_with('/')
                        && let Some(text) = value.as_str()
                    {
                        push_value(key, text, values);
                    }
                }
            }
        }
        Write::Delete { .. } | Write::EphemeralContainers { .. } => {}
    }
}

/// The values of `body`'s `data` and `stringData`. Edge: a body as the plan carries and sends
/// it, any shape.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a body as the plan carries and sends it, any shape"
)]
fn body_values(body: &Value, values: &mut Vec<String>) {
    for key in ["data", "stringData"] {
        for value in body
            .get(key)
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|m| m.values())
            .filter_map(Value::as_str)
        {
            push_value(key, value, values);
        }
    }
}

fn push_value(key: &str, value: &str, values: &mut Vec<String>) {
    values.push(value.to_owned());
    if key == "data" {
        if let Some(decoded) = decode(value) {
            values.push(decoded);
        }
    } else {
        values.push(encode(value));
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn scrub(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(text) => scrub_text(text, secrets),
        Value::Array(items) => items.iter_mut().for_each(|v| scrub(v, secrets)),
        Value::Object(map) => map.values_mut().for_each(|v| scrub(v, secrets)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn scrub_text(text: &mut String, secrets: &[String]) {
    for secret in secrets {
        if text.contains(secret.as_str()) {
            *text = text.replace(secret.as_str(), zeabur_graph::manifest::HIDDEN);
        }
    }
}

fn decode(value: &str) -> Option<String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(value)
        .ok()?;
    String::from_utf8(bytes).ok()
}

fn encode(value: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(value)
}

/// What the created workloads miss, by the rules that read one object alone: resource requests
/// and limits, and health checks.
pub(super) fn gaps(project: &str, plan: &Plan) -> Vec<Gap> {
    let mut snapshot = zeabur_graph::Snapshot {
        namespace: project.to_owned(),
        ..zeabur_graph::Snapshot::default()
    };
    let mut any = false;
    for object in &plan.objects {
        if let Write::Create { body } = &object.write
            && object.change.is_some()
        {
            any |= snapshot.insert(body.clone()).unwrap_or(false);
        }
    }
    if !any {
        return Vec::new();
    }
    let projection = zeabur_graph::project(&snapshot);
    let traits = zeabur_gaps::ClusterTraits::default();
    zeabur_gaps::evaluate(
        &[&zeabur_gaps::ResourceLimits, &zeabur_gaps::HealthChecks],
        &zeabur_gaps::Input {
            project: &projection,
            snapshot: &snapshot,
            http_routes: &[],
            services_readable: true,
            cluster: &traits,
        },
        Vec::new(),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_problem_never_quotes_a_secret_value() {
        let secret = |name: &str, write: Value| {
            json!({
                "target": {"apiVersion": "v1", "kind": "Secret", "plural": "secrets", "name": name},
                "changes": [], "owners": [], "write": write
            })
        };
        let created = json!({"stringData": {"TOKEN": "hunter22"}, "data": {"B": "c2VjcmV0LWI="}});
        let mut plan: Plan = serde_json::from_value(json!({
            "objects": [
                secret("env", json!({"type": "create", "body": created})),
                secret("db", json!({"type": "mergePatch",
                    "body": {"data": {"password": "aHVudGVyMw=="}}})),
            ],
            "impact": [], "warnings": []
        }))
        .unwrap();
        plan.objects[0].raw_after = created;
        plan.objects[1].raw_after = json!({"data": {"password": "aHVudGVyMw=="}});
        let problem = Problem::new(
            Kind::PolicyDenied,
            "TOKEN is hunter22 (aHVudGVyMjI=); B is secret-b; password is aHVudGVyMw==",
        );
        let problem = without_secret_values(problem, &plan);
        assert_eq!(
            problem.detail,
            "TOKEN is (hidden) ((hidden)); B is (hidden); password is (hidden)"
        );
    }

    /// A value the apply filled in is in the write only; the plan's object holds the stand-in.
    #[test]
    fn a_problem_never_quotes_a_value_filled_in_at_apply() {
        let mut plan: Plan = serde_json::from_value(json!({
            "objects": [{
                "target": {"apiVersion": "v1", "kind": "Secret", "plural": "secrets",
                           "name": "site-git"},
                "changes": [], "owners": [],
                "write": {"type": "create",
                          "body": {"stringData": {"ssh-privatekey": "PRIVATE-KEY-1"}}}
            }],
            "impact": [], "warnings": []
        }))
        .unwrap();
        plan.objects[0].raw_after =
            json!({"stringData": {"ssh-privatekey": zeabur_plan::FILLED_AT_APPLY}});
        let problem = Problem::new(Kind::Invalid, "ssh-privatekey: PRIVATE-KEY-1 is invalid");
        let problem = without_secret_values(problem, &plan);
        assert_eq!(problem.detail, "ssh-privatekey: (hidden) is invalid");
    }
}
