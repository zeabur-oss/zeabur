//! The plan of what is left after an apply stopped part way, less the writes that are done.
//! `zeabur-plan` leaves out the deletions; whether an object was created or changed is the
//! cluster's to answer.

use std::collections::BTreeMap;

#[expect(
    clippy::disallowed_types,
    reason = "a person's own fields of a template's object of any kind"
)]
use serde_json::Value;
#[expect(
    clippy::disallowed_types,
    reason = "the object as read, of any kind, for its managedFields"
)]
use zeabur_kube::DynamicObject;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_plan::{FieldManager, Plan, PlannedObject, ResumedObject, Write};

use super::{catalog_creation, plan_problem, shown, templates, write_request};
use crate::error::ApiError;

/// Takes out of `plan` each object `resume` says is done, while the cluster still has the one
/// that was written. One that is gone is planned again, and one made again under the same name
/// stays in the plan, whose dry run then says that the name is taken.
///
/// A template's object with the person's own fields in `ownership` is written twice: the
/// template's fields, then the person's. When only the first write is done, the second one is
/// planned in its place and taken out of `ownership`.
#[expect(
    clippy::disallowed_types,
    reason = "a person's own fields of a template's object of any kind"
)]
pub(super) async fn leave_out_done(
    cluster: &dyn Cluster,
    project: &str,
    resume: &[ResumedObject],
    plan: &mut Plan,
    ownership: &mut BTreeMap<String, Value>,
) -> Result<(), ApiError> {
    let mut left = Vec::with_capacity(plan.objects.len());
    for mut object in std::mem::take(&mut plan.objects) {
        let key = catalog_creation(&object).map(templates::object_key);
        let own = key.as_ref().is_some_and(|key| ownership.contains_key(key));
        let writes: Vec<&ResumedObject> = resume
            .iter()
            .filter(|o| o.target == object.target)
            .collect();
        // A plan of what was left held the second write alone.
        let first_left_out = own && writes.len() == 1;
        let Some(first) = writes
            .first()
            .filter(|o| (o.done || first_left_out) && !o.deletes)
        else {
            left.push(object);
            continue;
        };
        let target = write_request(project, &object.target, &object.write).target;
        let found = match cluster
            .find_object(&target.resource(), target.namespace(), &target.name)
            .await
        {
            Ok(Some(found)) => Some(found),
            Ok(None) => {
                left.push(object);
                continue;
            }
            // Someone who may write an object they may not read: the confirmed write stands.
            Err(error) if error.is_refused() => None,
            Err(error) => {
                return Err(ApiError::from(error.into_problem(&shown(&object.target))));
            }
        };
        if let Some(found) = &found
            && first.uid.is_some()
            && first.uid != found.metadata.uid
        {
            left.push(object);
            continue;
        }
        let fields = key.and_then(|key| ownership.remove(&key));
        if writes.iter().all(|o| o.done) {
            continue;
        }
        if let Some(fields) = fields {
            own_fields(&mut object, fields, found.as_ref())?;
        }
        left.push(object);
    }
    plan.objects = left;
    Ok(())
}

/// Makes `object`, the creation of a template's object that is there as `found`, the write of the
/// person's own `fields` of it.
#[expect(
    clippy::disallowed_types,
    reason = "a person's own fields of a template's object of any kind"
)]
fn own_fields(
    object: &mut PlannedObject,
    mut fields: Value,
    found: Option<&DynamicObject>,
) -> Result<(), ApiError> {
    if let (Some(body), Some(found)) = (catalog_creation(object), found) {
        let found_as_json = serde_json::to_value(found).map_err(|e| {
            ApiError::from(ClusterError::Decode(e.to_string()).into_problem(&shown(&object.target)))
        })?;
        templates::complete_atomic_maps(&mut fields, body, &found_as_json)
            .map_err(|e| plan_problem(e.into()))?;
    }
    object.uid = found.and_then(|found| found.metadata.uid.clone());
    object.write = Write::Apply {
        uid: object.uid.clone(),
        body: fields,
        field_manager: FieldManager::Zeabur,
        take: Vec::new(),
    };
    object.change = None;
    object.after_from_dry_run = true;
    Ok(())
}
