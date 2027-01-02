//! The changes that take a plan back.
//!
//! An object the plan edits goes back to what it was, with an `edit` from the object after the plan
//! to the object before it: what somebody else changed since stays, and a field that changed again
//! refuses the undo. A workload's pod template is then the one of its previous revision, so
//! Kubernetes scales that revision up again. An object the plan creates is deleted, and a route, a
//! NetworkPolicy or a ConfigMap it deletes is created again.
//!
//! There is none when one part of the plan cannot go back: a Secret's old values are not kept, a
//! disk cannot shrink, deleted data is gone, and a restart or a run has happened.

use zeabur_graph::manifest::HIDDEN;
use zeabur_plan::{Change, PlannedObject, Write};

use super::operated;

pub(in super::super) fn undo(changes: &[Change], objects: &[PlannedObject]) -> Option<Vec<Change>> {
    match changes {
        [] => return None,
        [Change::Adopt] => return Some(vec![Change::Unadopt]),
        [Change::Unadopt] => return Some(vec![Change::Adopt]),
        _ => {}
    }
    let creates = changes.iter().all(|c| matches!(c, Change::Create { .. }));
    if objects.is_empty() || changes.iter().any(happened) {
        return None;
    }
    objects
        .iter()
        .rev()
        .map(|object| back(object, creates))
        .collect()
}

/// Whether `change` does something once, which no write takes back.
const fn happened(change: &Change) -> bool {
    matches!(
        change,
        Change::Restart { .. }
            | Change::RestartRoot { .. }
            | Change::Rebuild { .. }
            | Change::Upload { .. }
            | Change::RunTask { .. }
            | Change::DebugContainer { .. }
            | Change::ClusterTools
            | Change::CreateProject { .. }
            | Change::Details { .. }
            | Change::BuildLimits { .. }
            | Change::DeleteProject
            | Change::ForceDeleteProject
            | Change::UpgradeTemplate(_)
            | Change::SwapClaim { .. }
    )
}

/// The change that puts `object` back. An object a form makes, such as a service, is deleted from
/// its own page, which says what goes with it; `creates` is for objects made one by one.
fn back(object: &PlannedObject, creates: bool) -> Option<Change> {
    let target = &object.target;
    let hidden = |yaml: &str| yaml.contains(HIDDEN);
    match (&object.before_yaml, &object.after_yaml) {
        (None, Some(_)) => {
            let made = matches!(
                target.kind.as_str(),
                "Ingress" | "HTTPRoute" | "NetworkPolicy"
            );
            (creates || made).then(|| Change::delete(target.resource(), target.name.clone()))
        }
        (Some(before), None) => {
            let plain = matches!(
                target.kind.as_str(),
                "ConfigMap" | "Ingress" | "HTTPRoute" | "NetworkPolicy"
            ) && !before.contains("ownerReferences:");
            (plain && matches!(object.write, Write::Delete { .. }))
                .then(|| Change::create_yaml(before.clone()))
        }
        (Some(before), Some(after)) => {
            let spec = || object.changes.iter().any(|c| c.path.starts_with("spec"));
            let fixed = target.kind == "Secret"
                || hidden(before)
                || hidden(after)
                || ((target.kind == "PersistentVolumeClaim" || operated(target)) && spec());
            (!fixed && before != after).then(|| Change::Edit {
                resource: target.resource(),
                name: target.name.clone(),
                yaml: before.clone(),
                base: Some(after.clone()),
                spec_only: false,
                generated: true,
            })
        }
        (None, None) => None,
    }
}
