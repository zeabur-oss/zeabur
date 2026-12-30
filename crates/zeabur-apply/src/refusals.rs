//! What a refused write tells the person: a plan that moved on, the request refused, or a
//! quota's or a policy's refusal (see [`crate::admission`]).

use zeabur_core::message::Message;
use zeabur_core::problem::{Denied, Kind, Problem, StatusCause};
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, WriteBody, WriteRequest};

use crate::admission;
use crate::redact::SecretValues;

/// The problem for a refused `write` of the object `what`, reading the object again when
/// kube-apiserver answers `422`.
///
/// A failed JSON Patch `test` is answered `422 Invalid` like any invalid object
/// [k8s-patch-handler], and its message is not an interface. So on a `422` to a patch, its `test`
/// operations are checked against the object read again: one that no longer holds is a `409`,
/// otherwise the `422` passes through. Only when the object cannot be read is the message consulted
/// (`write_problem`). A refusal from admission, a policy's `422` too, becomes `quota-exceeded` or
/// `policy-denied` ([`crate::admission`]).
///
/// What the refusal is about is read from the answer as it came; each of `values` is hidden in what
/// the problem quotes of it.
///
/// [k8s-patch-handler]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/patch.go
pub async fn refused(
    cluster: &dyn Cluster,
    what: &str,
    write: &WriteRequest,
    error: ClusterError,
    values: &SecretValues,
) -> Problem {
    if matches!(write.body, WriteBody::EphemeralContainers(_)) && error.is_not_found() {
        return ephemeral_containers_off(cluster, what, write).await;
    }
    if let (ClusterError::Status(status), Some(uid)) = (&error, crate::uid_in(&write.body))
        && [409, 422].contains(&status.code)
        && let Ok(Some(current)) = cluster
            .find_object(
                &write.target.resource(),
                write.target.namespace(),
                &write.target.name,
            )
            .await
        && current.metadata.uid.as_deref() != Some(uid)
    {
        return replaced(what);
    }
    let answered = match &error {
        ClusterError::Status(status) => status.message.clone(),
        ClusterError::Transport(_) | ClusterError::Decode(_) | ClusterError::InvalidName(_) => {
            String::new()
        }
    };
    let error = values.hidden_in(error, &write.target);
    if let (
        ClusterError::Status(status),
        WriteBody::JsonPatch(operations) | WriteBody::EphemeralContainers(operations),
    ) = (&error, &write.body)
        && status.code == 422
        && !admission::denies(&answered)
    {
        let target = &write.target;
        let resource = target.resource();
        if let Ok(Some(current)) = cluster
            .get_object(&resource, target.namespace(), &target.name)
            .await
            && let Ok(current) = serde_json::to_value(&current)
        {
            return if crate::tests_hold(operations, &current) {
                error.into_problem(what)
            } else {
                moved_on(what)
            };
        }
    }
    admission::refine(
        cluster,
        &write.target.namespace,
        what,
        write_problem(error, what, write, &answered),
        &answered,
        values,
    )
    .await
}

/// The problem for a `404` to a pod's `ephemeralcontainers`: the pod is gone, or kube-apiserver
/// does not serve the subresource (before Kubernetes 1.23 it is behind the `EphemeralContainers`
/// feature gate [k8s-ephemeral]).
///
/// [k8s-ephemeral]: https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/
async fn ephemeral_containers_off(
    cluster: &dyn Cluster,
    what: &str,
    write: &WriteRequest,
) -> Problem {
    let target = &write.target;
    let resource = target.resource();
    let found = cluster
        .find_object(&resource, target.namespace(), &target.name)
        .await;
    if found == Ok(None) {
        return moved_on(what);
    }
    let mut problem = Problem::new(
        Kind::Invalid,
        "This cluster does not accept debug containers: kube-apiserver does not serve the \
         ephemeral containers of a pod.",
    );
    problem.fix_for_occasion(
        "Ask a cluster administrator to turn on ephemeral containers (on by default since \
         Kubernetes 1.23), or use an image with a shell.",
        Message::new("problem.invalid.fix.ephemeralContainers"),
    );
    problem
}

/// The `409` for an object that changed after its plan was made: one of the plan's
/// preconditions failed.
fn moved_on(what: &str) -> Problem {
    let mut problem = Problem::new(
        Kind::Changed,
        format!("{what} changed after the plan was made."),
    );
    problem.summary = problem.summary.with("name", what);
    problem
}

/// The `409` for an object that was deleted after its plan was made, and made again under the same
/// name.
#[must_use]
pub fn replaced(what: &str) -> Problem {
    let mut problem = Problem::new(
        Kind::Changed,
        format!("{what} is another object with the same name as the one in the plan."),
    );
    problem.summary = Message::new("problem.summary.replaced").with("name", what);
    problem
}

/// The problem for a refused `write` of the object `what`. `answered` is the message of `error` as
/// it came, before values were hidden in it.
///
/// A create whose name is taken is answered `409 AlreadyExists`, or `409 Conflict` when it is sent
/// as an apply ([`WriteBody::CreateAs`]): the object is named as existing,
/// whoever made it, since a plan made again would create it again. A plan's other preconditions
/// failing means the object moved on since the plan: `409 Conflict`, or a `422` that names no
/// invalid field, which is how a JSON Patch that does not apply is answered [k8s-patch]. Both are
/// `changed` here, with the fix to plan again. A `422` that names a field stays as kube-apiserver
/// gave it, as do `429` (with its `Retry-After`) and other refusals. A `403` also names the request
/// that was refused ([`denied`]). A field that the kind does not have is `invalid` and named, also
/// when it is created, which kube-apiserver answers with `400 BadRequest`.
///
/// [k8s-patch]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/patch.go
fn write_problem(error: ClusterError, what: &str, write: &WriteRequest, answered: &str) -> Problem {
    if let ClusterError::Status(status) = &error
        && status.code == 409
        && (status.reason == "AlreadyExists" || matches!(write.body, WriteBody::CreateAs { .. }))
    {
        return Problem {
            kubernetes: Some(status.clone()),
            ..already_exist(what, &write.target.namespace)
        };
    }
    let changed = match &error {
        ClusterError::Status(status) => {
            status.code == 409
                || (status.code == 422
                    && matches!(
                        write.body,
                        WriteBody::JsonPatch(_) | WriteBody::EphemeralContainers(_)
                    )
                    && !status.names_invalid_field()
                    && !admission::denies(answered))
        }
        ClusterError::Transport(_) | ClusterError::Decode(_) | ClusterError::InvalidName(_) => {
            false
        }
    };
    if changed {
        return moved_on(what);
    }
    let mut problem = error.into_problem(what);
    if problem.kind == Kind::Forbidden {
        problem.deny(denied(write));
    }
    if problem.kind == Kind::BadRequest
        && let Some(field) = refused_field(&problem)
    {
        problem.detail = format!("The cluster rejected the change to {what}.");
        problem
            .fields
            .push(StatusCause::invalid(&field, &"unknown field"));
        return problem.refined(Kind::Invalid);
    }
    problem
}

/// `write` as kube-apiserver's authorizers see it [k8s-authz]: a creation is a `create` of the
/// collection, which names no object; a patch or an apply, also one that creates, is a `patch` of
/// the object, a deletion a `delete` of it, and a debug container a `patch` of the pod's
/// `ephemeralcontainers` subresource. A cluster-scoped object (the project's Namespace) names no
/// namespace.
///
/// [k8s-authz]: https://kubernetes.io/docs/reference/access-authn-authz/authorization/#determine-the-request-verb
fn denied(write: &WriteRequest) -> Denied {
    let target = &write.target;
    let verb = if matches!(write.body, WriteBody::CreateAs { .. }) {
        "patch"
    } else {
        verb(&write.body)
    };
    let name = (verb != "create").then_some(target.name.as_str());
    let subresource = if matches!(write.body, WriteBody::EphemeralContainers(_)) {
        "/ephemeralcontainers"
    } else {
        ""
    };
    Denied::new(
        verb,
        &target.resource().group,
        &format!("{}{subresource}", target.plural),
        target.namespace(),
        name,
    )
}

/// What `body` does to its object.
#[must_use]
pub const fn verb(body: &WriteBody) -> &'static str {
    match body {
        WriteBody::Create(_) | WriteBody::CreateAs { .. } => "create",
        WriteBody::Delete(_) => "delete",
        WriteBody::JsonPatch(_)
        | WriteBody::MergePatch(_)
        | WriteBody::Apply(_)
        | WriteBody::ApplyAs { .. }
        | WriteBody::EphemeralContainers(_) => "patch",
    }
}

/// The `409` for `objects` that already exist in the namespace `project`: a create never updates.
#[must_use]
pub fn already_exist(objects: &str, project: &str) -> Problem {
    let mut problem = Problem::new(
        Kind::AlreadyExists,
        format!("{objects} already exist in project {project}."),
    );
    problem.summary = problem
        .summary
        .with("objects", objects)
        .with("namespace", project);
    problem.fix_for_occasion(
        "Use another project, or change the name if you can.",
        Message::new("problem.conflict.fix.alreadyExists"),
    );
    problem
}

/// The field of a written object a refusal is about: a field that its kind does not have, the
/// first field kube-apiserver names, or `metadata.name` for a name that is taken.
#[must_use]
pub fn refused_field(problem: &Problem) -> Option<String> {
    problem
        .kubernetes
        .iter()
        .map(|status| status.message.as_str())
        .chain(problem.fields.iter().map(|cause| cause.message.as_str()))
        .find_map(strict_field)
        .map(str::to_owned)
        .or_else(|| problem.fields.first().map(|cause| cause.field.clone()))
        .or_else(|| (problem.kind == Kind::AlreadyExists).then(|| "metadata.name".to_owned()))
}

/// The first field that strict field validation refuses in `message`: `… strict decoding error:
/// unknown field "spec.replica"`. kube-apiserver names it in the message only.
fn strict_field(message: &str) -> Option<&str> {
    let (_, errors) = message.split_once("strict decoding error: ")?;
    let (_, field) = errors.split_once(" field \"")?;
    field.split_once('"').map(|(field, _)| field)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_core::problem::{Denied, Kind, Status};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Pod};
    use zeabur_kube::{ClusterError, ResourceRef, WriteBody, WriteRequest};

    const WEB: &str = "Deployment web";

    fn patch() -> WriteRequest {
        WriteRequest {
            target: ResourceRef::of::<Deployment>().target("shop", "web"),
            body: WriteBody::JsonPatch(
                json!([{"op": "test", "path": "/metadata/generation", "value": 1}]),
            ),
            dry_run: false,
        }
    }

    fn write_problem(error: ClusterError) -> zeabur_core::problem::Problem {
        super::write_problem(error, WEB, &patch(), "")
    }

    fn answer(code: u16, reason: &str, message: &str) -> ClusterError {
        ClusterError::Status(Status::new(code, reason, message))
    }

    fn invalid_field(message: &str) -> ClusterError {
        ClusterError::Status(Status::new(422, "Invalid", message).with_details(
            zeabur_core::problem::StatusDetails {
                name: "web".to_owned(),
                ..zeabur_core::problem::StatusDetails::default()
            },
        ))
    }

    #[test]
    fn a_failed_precondition_is_a_conflict_however_kube_apiserver_says_it() {
        for error in [
            answer(
                422,
                "Invalid",
                "the server rejected our request due to an error in our request",
            ),
            answer(409, "Conflict", "the object has been modified"),
        ] {
            let problem = write_problem(error);
            assert_eq!(problem.kind, Kind::Changed, "{problem:?}");
            assert_eq!(problem.summary.params["name"], "Deployment web");
        }
    }

    /// A name taken by an object nobody planned around, such as one left by kubectl, is named as
    /// existing: planning again would not help.
    #[test]
    fn a_taken_name_says_the_object_exists() {
        let create = WriteRequest {
            body: WriteBody::Create(json!({})),
            ..patch()
        };
        let problem = super::write_problem(
            answer(409, "AlreadyExists", "deployments \"web\" already exists"),
            WEB,
            &create,
            "",
        );
        assert_eq!(problem.kind, Kind::AlreadyExists);
        assert_eq!(problem.summary.key, "problem.summary.already-exists");
        assert_eq!(problem.summary.params["objects"], "Deployment web");
        assert_eq!(problem.summary.params["namespace"], "shop");
        assert!(!problem.detail.contains("changed"), "{problem:?}");
        assert_eq!(
            problem.kubernetes.map(|k| k.message),
            Some("deployments \"web\" already exists".to_owned())
        );
    }

    #[test]
    fn other_refusals_keep_kube_apiservers_answer() {
        let invalid = write_problem(invalid_field("spec.replicas: Invalid value"));
        assert_ne!(invalid.kind, Kind::Changed);
        let busy = write_problem(answer(429, "TooManyRequests", "too many requests"));
        assert_eq!(busy.kind, Kind::TooManyRequests);
        assert_eq!(busy.denied, None);
    }

    #[test]
    fn a_policys_refusal_stays_one_when_a_hidden_value_is_a_word_of_it() {
        let answered = "admission webhook \"images.example.com\" denied the request: no";
        let hidden = answered.replace("admission", "<hidden>");
        let problem =
            super::write_problem(answer(422, "Invalid", &hidden), WEB, &patch(), answered);
        assert_eq!(problem.kind, Kind::Invalid);
    }

    /// The refused request comes from what Zeabur sent, whatever kube-apiserver's message says.
    #[test]
    fn a_403_names_the_request_that_was_refused() {
        let forbidden = || answer(403, "Forbidden", "no");
        let problem = write_problem(forbidden());
        assert_eq!(problem.kind, Kind::Forbidden);
        assert_eq!(
            problem.denied,
            Some(Denied {
                verb: "patch".to_owned(),
                group: "apps".to_owned(),
                resource: "deployments".to_owned(),
                name: Some("web".to_owned()),
                namespace: Some("shop".to_owned()),
            })
        );
        let create = WriteRequest {
            body: WriteBody::Create(json!({})),
            ..patch()
        };
        let denied = super::write_problem(forbidden(), WEB, &create, "")
            .denied
            .unwrap();
        assert_eq!((denied.verb.as_str(), denied.name), ("create", None));
        let core = WriteRequest {
            target: ResourceRef::of::<Pod>().target("shop", "web"),
            ..patch()
        };
        let denied = super::write_problem(forbidden(), WEB, &core, "")
            .denied
            .unwrap();
        assert_eq!(denied.group, "");
        // The project's Namespace is cluster-scoped: its patch names no namespace.
        let namespace = WriteRequest {
            target: ResourceRef::of::<Namespace>().target("", "shop"),
            ..patch()
        };
        let denied = super::write_problem(forbidden(), WEB, &namespace, "")
            .denied
            .unwrap();
        assert_eq!(
            denied,
            Denied {
                verb: "patch".to_owned(),
                group: String::new(),
                resource: "namespaces".to_owned(),
                name: Some("shop".to_owned()),
                namespace: None,
            }
        );
    }
}
