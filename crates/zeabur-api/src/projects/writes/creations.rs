//! What a plan reads before it creates objects, the kinds the cluster serves, and, once planned,
//! whether kube-apiserver would accept each write (a dry run). A name that is taken is the dry
//! run's `409`. The same dry run gives the object after a write the plan does not compute, such
//! as a Secret's key changes.

use std::collections::BTreeMap;

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_apply::effect;
use zeabur_apply::redact::{body_values, is_secret, scrub_text, scrubbed, written_values};
use zeabur_apply::refusals::{already_exist, refused, refused_field};
use zeabur_core::problem::{FailedWrite, Kind, Problem, ProblemAt};
use zeabur_kube::{Cluster, ClusterError, ServedResource, WriteRequest};
use zeabur_model::Gap;
use zeabur_plan::{Change, Plan, PlanRequest, PlannedObject, RouteKind, ServedKind, Write};

use super::shown;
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

pub(super) fn served_kind(served: &ServedResource) -> ServedKind {
    ServedKind {
        group: served.group.clone(),
        kind: served.kind.clone(),
        plural: served.resource.clone(),
        namespaced: served.namespaced,
    }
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
#[expect(
    clippy::disallowed_types,
    reason = "sparse ownership claims on arbitrary catalog objects"
)]
pub(super) async fn dry_run(
    cluster: &dyn Cluster,
    project: &str,
    plan: &mut Plan,
    ownership: &mut BTreeMap<String, Value>,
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
                        let gone = PlannedObject::gone_versions(read.as_ref(), &answer)
                            .map_err(super::plan_problem)?;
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
                            .answered(read.as_ref(), &answer, &unserved)
                            .map_err(super::plan_problem)?;
                        // Only the dry-run answer carries managedFields. Expand the sparse
                        // claim here so the plan need not retain an unredacted response.
                        if !ownership.is_empty()
                            && let Write::Create { body }
                            | Write::Apply {
                                body,
                                field_manager: zeabur_plan::FieldManager::Catalog,
                                ..
                            } = &object.write
                            && let Some(fields) =
                                ownership.get_mut(&super::templates::object_key(body))
                        {
                            super::templates::complete_atomic_maps(fields, body, &answer)
                                .map_err(|e| super::plan_problem(e.into()))?;
                        }
                    }
                }
            }
            Err(error) => {
                let mut problem = refused(cluster, &shown(&object.target), &write, error).await;
                if problem.kind == Kind::AlreadyExists {
                    problem = every_taken(cluster, project, plan, i, problem).await;
                    problem.failed = Some(FailedWrite {
                        step: i,
                        dry_run: true,
                        object: effect(&write, None),
                    });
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
    }
    Ok(())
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
    let name = |o: &PlannedObject| shown(&o.target);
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

/// The values the Secrets of `plan` hold once written, as written and in or out of base64, the
/// longest first: those of the object as read and those of the write, which holds the values
/// the apply fills in.
fn secret_values(plan: &Plan) -> Vec<String> {
    let mut values: Vec<String> = Vec::new();
    for object in plan
        .objects
        .iter()
        .filter(|o| is_secret(&o.target.api_version, &o.target.kind))
    {
        if let Some(before) = &object.raw_before {
            body_values(before, &mut values);
        }
        written_values(&zeabur_apply::body(&object.write), &mut values);
    }
    values.retain(|v| !v.is_empty());
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    values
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
        plan.objects[1].raw_before = Some(json!({"data":{"untouched":"aHVudGVyNA=="}}));
        plan.objects[1]
            .warnings
            .push("hunter4 (aHVudGVyNA==)".to_owned());
        warnings_without_secret_values(&mut plan);
        assert_eq!(plan.objects[1].warnings, ["(hidden) ((hidden))"]);
        let problem = Problem::new(
            Kind::PolicyDenied,
            "TOKEN is hunter22 (aHVudGVyMjI=); B is secret-b; password is aHVudGVyMw==; old hunter4 (aHVudGVyNA==)",
        );
        let problem = without_secret_values(problem, &plan);
        assert_eq!(
            problem.detail,
            "TOKEN is (hidden) ((hidden)); B is (hidden); password is (hidden); old (hidden) ((hidden))"
        );
    }

    /// kube-apiserver refuses a `stringData` value that is not a string, and may quote it.
    #[test]
    fn a_secret_value_that_is_not_a_string_is_hidden_too() {
        let plan: Plan = serde_json::from_value(json!({
            "objects": [{
                "target": {"apiVersion": "v1", "kind": "Secret", "plural": "secrets",
                           "name": "env"},
                "changes": [], "owners": [],
                "write": {"type": "patch", "uid": "u", "operations": [
                    {"op": "add", "path": "/stringData", "value": {"PIN": 982_451_653}},
                    {"op": "add", "path": "/data/CODE", "value": {"nested": "c2VjcmV0LWM="}}
                ]}
            }],
            "impact": [], "warnings": []
        }))
        .unwrap();
        let problem = Problem::new(
            Kind::Invalid,
            "stringData.PIN: 982451653 is not a string; data.CODE: secret-c",
        );
        let problem = without_secret_values(problem, &plan);
        assert_eq!(
            problem.detail,
            "stringData.PIN: (hidden) is not a string; data.CODE: (hidden)"
        );
    }

    /// A value the apply filled in is in the write only; the plan's object holds the stand-in.
    #[test]
    fn a_problem_never_quotes_a_value_filled_in_at_apply() {
        let plan: Plan = serde_json::from_value(json!({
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
        let problem = Problem::new(Kind::Invalid, "ssh-privatekey: PRIVATE-KEY-1 is invalid");
        let problem = without_secret_values(problem, &plan);
        assert_eq!(problem.detail, "ssh-privatekey: (hidden) is invalid");
    }
}
