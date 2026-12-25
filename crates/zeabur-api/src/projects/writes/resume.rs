//! The plan of what is left after an apply stopped part way, less the writes that are done.
//! `zeabur-plan` leaves out the deletions; whether an object was created or changed is the
//! cluster's to answer.

use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_plan::{Plan, ResumedObject};

use super::{shown, write_request};
use crate::error::ApiError;

/// Takes out of `plan` each object `resume` says is done, while the cluster still has the one
/// that was written. One that is gone is planned again, and one made again under the same name
/// stays in the plan, whose dry run then says that the name is taken.
pub(super) async fn leave_out_done(
    cluster: &dyn Cluster,
    project: &str,
    resume: &[ResumedObject],
    plan: &mut Plan,
) -> Result<(), ApiError> {
    if !resume.iter().any(|o| o.done && !o.deletes) {
        return Ok(());
    }
    let mut left = Vec::with_capacity(plan.objects.len());
    for object in std::mem::take(&mut plan.objects) {
        // A template's object can be written twice, once for each field manager.
        let written = resume.iter().filter(|o| o.target == object.target);
        let Some(written) = written
            .reduce(|first, next| if first.done { next } else { first })
            .filter(|o| o.done && !o.deletes)
        else {
            left.push(object);
            continue;
        };
        let target = write_request(project, &object.target, &object.write).target;
        let now = match cluster
            .find_object(&target.resource(), target.namespace(), &target.name)
            .await
        {
            Ok(Some(found)) => found.metadata.uid,
            Ok(None) => {
                left.push(object);
                continue;
            }
            // Someone who may write an object they may not read: the confirmed write stands.
            Err(error) if error.is_refused() => written.uid.clone(),
            Err(error) => {
                return Err(ApiError::from(error.into_problem(&shown(&object.target))));
            }
        };
        if written.uid.is_some() && written.uid != now {
            left.push(object);
        }
    }
    plan.objects = left;
    Ok(())
}
