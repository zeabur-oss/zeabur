//! What a plan reads before it creates objects: the kinds the cluster serves, whether a name is
//! taken, and, once planned, whether kube-apiserver would accept each object (a dry run). The
//! same dry run gives the object after a write the plan does not compute, such as a Secret's key
//! changes.

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem, ProblemAt};
use zeabur_kube::{Cluster, ClusterError, ServedResource, WriteRequest};
use zeabur_model::Gap;
use zeabur_plan::json::{meta_of, read_at};
use zeabur_plan::{
    Change, Plan, PlanRequest, PlannedObject, RouteKind, ServedKind, Write, created_object, resolve,
};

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

/// Refuses `create`s whose objects already exist, naming each one: a create never updates. A name
/// the person may not read is left to the write, which kube-apiserver refuses with `409` when it
/// is taken.
pub(super) async fn refuse_existing(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    kinds: &[ServedKind],
) -> Result<(), ApiError> {
    let mut existing: Vec<(usize, String)> = Vec::new();
    for (index, change) in request.changes.iter().enumerate() {
        let Some(Ok(object)) = created_object(change) else {
            continue;
        };
        let (Some(api_version), Some(kind), Some(name)) = (
            read_at::<String>(&object, "/apiVersion"),
            read_at::<String>(&object, "/kind"),
            meta_of(&object).name,
        ) else {
            continue;
        };
        let (api_version, kind, name) = (api_version.as_str(), kind.as_str(), name.as_str());
        // The planner refuses kinds it does not create; nothing to look up for them.
        let Some((plural, true)) = resolve(kinds, api_version, kind) else {
            continue;
        };
        let (group, version) = api_version.rsplit_once('/').unwrap_or(("", api_version));
        let resource = zeabur_kube::ResourceRef::new(group, version, &plural, kind);
        let found = match cluster.get_object(&resource, Some(project), name).await {
            Ok(found) => found.is_some(),
            Err(error) if error.is_not_found() || error.is_refused() => false,
            Err(other) => {
                return Err(read_problem(
                    other,
                    &format!("{kind} {name}"),
                    get_read(group, &plural, Some(project), name),
                ));
            }
        };
        if found {
            existing.push((index, format!("{kind} {name}")));
        }
    }
    let Some((index, _)) = existing.first() else {
        return Ok(());
    };
    let objects: Vec<&str> = existing.iter().map(|(_, o)| o.as_str()).collect();
    let problem = Problem {
        at: Some(ProblemAt {
            change: *index,
            line: None,
            field: Some("metadata.name".to_owned()),
        }),
        ..already_exist(&objects.join(", "), project)
    };
    Err(ApiError::from(problem))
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
pub(super) async fn dry_run(
    cluster: &dyn Cluster,
    project: &str,
    plan: &mut Plan,
) -> Result<(), ApiError> {
    let values = secret_values(plan);
    let mut served: Option<Vec<ServedResource>> = None;
    for i in 0..plan.objects.len() {
        let Some(object) = plan.objects.get(i) else {
            break;
        };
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
                let mut problem = refused(cluster, project, &object.target, &write, error).await;
                if let Some(change) = object.change {
                    problem.at = Some(ProblemAt {
                        change,
                        line: None,
                        field: problem.fields.first().map(|f| f.field.clone()),
                    });
                }
                return Err(ApiError::from(scrubbed(problem, values)));
            }
        }
    }
    Ok(())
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
