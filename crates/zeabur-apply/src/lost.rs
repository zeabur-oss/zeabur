//! Whether a write whose answer was lost is made, as one read of its object tells.

use json_patch::PatchOperation;
use json_patch::jsonptr::Pointer;
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_core::problem::{AppliedObject, FailedWrite, Kind, Problem};
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, WriteBody, WriteRequest, Written};

use crate::{Step, effect, tests, tests_hold};

/// What the object of a write says about it.
enum Found {
    Made(Written),
    NotMade,
    /// Nobody can tell who made the object with this `uid` what it is.
    Unclear(Option<String>),
}

/// Adds to `done`, the first writes of `steps`, those after them that the object says are made. It
/// ends at the first one that is not made.
///
/// # Errors
///
/// `400` when `done` is not of the first steps; the problem of a write nobody can tell about:
/// `unknown` names it, with the `uid` of its object when that is there.
pub async fn settle(
    cluster: &dyn Cluster,
    steps: &[Step],
    mut done: Vec<AppliedObject>,
) -> Result<Vec<AppliedObject>, Box<Problem>> {
    crate::run::refuse_others(steps, &done)?;
    while let Some(step) = steps.get(done.len()) {
        let (uid, problem) = match found(cluster, &step.request).await {
            Ok(Found::Made(written)) => {
                done.push(effect(&step.request, Some(written)));
                continue;
            }
            Ok(Found::NotMade) => break,
            Ok(Found::Unclear(uid)) => {
                let detail = format!(
                    "The answer to the write of {} was lost, and the object does not say who \
                     wrote it.",
                    step.shown
                );
                (uid, Problem::new(Kind::Conflict, detail))
            }
            Err(error) => (None, error.into_problem(&step.shown)),
        };
        let object = AppliedObject {
            uid,
            ..effect(&step.request, None)
        };
        return Err(Box::new(Problem {
            failed: Some(FailedWrite {
                step: done.len(),
                dry_run: false,
                object: object.clone(),
            }),
            unknown: Some(object),
            applied: done,
            ..problem
        }));
    }
    Ok(done)
}

async fn found(cluster: &dyn Cluster, request: &WriteRequest) -> Result<Found, ClusterError> {
    let target = &request.target;
    // The same server-side apply again takes no more fields, and the same merge patch sets the same
    // values. A `uid` or `resourceVersion` in it still holds.
    if matches!(
        request.body,
        WriteBody::Apply(_) | WriteBody::ApplyAs { .. } | WriteBody::MergePatch(_)
    ) {
        return Ok(Found::NotMade);
    }
    let object = cluster
        .find_object(&target.resource(), target.namespace(), &target.name)
        .await?;
    let Some(object) = object else {
        return Ok(if matches!(request.body, WriteBody::Delete(_)) {
            Found::Made(Written::default())
        } else {
            Found::NotMade
        });
    };
    let meta = &object.metadata;
    let written = Written {
        resource_version: meta.resource_version.clone(),
        generation: meta.generation,
        uid: meta.uid.clone(),
        ..Written::default()
    };
    Ok(match &request.body {
        WriteBody::Delete(preconditions) => {
            let other = preconditions.uid.is_some() && preconditions.uid != meta.uid;
            if other || meta.deletion_timestamp.is_some() {
                Found::Made(Written::default())
            } else {
                Found::NotMade
            }
        }
        WriteBody::JsonPatch(operations) | WriteBody::EphemeralContainers(operations) => {
            let now = serde_json::to_value(&object)
                .map_err(|error| ClusterError::Decode(error.to_string()))?;
            if as_asked(operations, &now) {
                Found::Made(written)
            } else if tests_hold(operations, &now) {
                Found::NotMade
            } else {
                Found::Unclear(written.uid)
            }
        }
        WriteBody::Create(_)
        | WriteBody::CreateAs { .. }
        | WriteBody::MergePatch(_)
        | WriteBody::Apply(_)
        | WriteBody::ApplyAs { .. } => Found::Unclear(written.uid),
    })
}

/// Whether `object` has what `operations` set and nothing of what they remove.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn as_asked(operations: &[PatchOperation], object: &Value) -> bool {
    operations.iter().all(|operation| match operation {
        PatchOperation::Test(_) => true,
        // `-` is the end of a list (RFC 6901, section 4).
        PatchOperation::Add(add) => match add.path.split_back() {
            Some((at, end)) if end.encoded() == "-" => at
                .resolve(object)
                .is_ok_and(|list| list.as_array().is_some_and(|all| all.contains(&add.value))),
            _ => add.path.resolve(object) == Ok(&add.value),
        },
        PatchOperation::Replace(replace) => replace.path.resolve(object) == Ok(&replace.value),
        PatchOperation::Remove(remove) => removed(&remove.path, operations, object),
        PatchOperation::Move(_) | PatchOperation::Copy(_) => false,
    })
}

/// Whether `object` no longer has what was at `path`. An entry of a list is known by the tests of
/// its fields, since the entries after it move up.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn removed(path: &Pointer, operations: &[PatchOperation], object: &Value) -> bool {
    let list = path.parent().and_then(|at| at.resolve(object).ok());
    let Some(list) = list.and_then(Value::as_array) else {
        return path.resolve(object).is_err();
    };
    let fields: Vec<_> = tests(operations)
        .filter_map(|test| Some((test.path.strip_prefix(path)?, &test.value)))
        .collect();
    !fields.is_empty()
        && !list.iter().any(|entry| {
            fields
                .iter()
                .all(|(field, value)| field.resolve(entry) == Ok(*value))
        })
}
