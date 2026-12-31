//! What a YAML edit shuts off or removes: the reasons a form gives for the same change, so that a
//! client can tell such an edit from one of a number.

use zeabur_plan::{Change, PlannedObject, Write, variables_name};

use super::super::preview::{Preview, hosts, workload_of};
use super::{RiskReason, Weight, high, high_for, isolates};

pub(super) fn weigh<'a>(
    changes: &'a [Change],
    objects: &'a [PlannedObject],
    preview: &'a Preview,
) -> impl Iterator<Item = Weight> + 'a {
    objects
        .iter()
        .filter(|object| {
            let change = object.change.and_then(|index| changes.get(index));
            matches!(
                change,
                Some(Change::Edit {
                    spec_only: false,
                    ..
                })
            )
        })
        .flat_map(|object| {
            let removed = [
                (removes_keys(object), RiskReason::DeletesKeys),
                (removes_host(object), RiskReason::RemovesDomain),
                (shuts_off(object), RiskReason::Isolates),
            ];
            let removed = removed.into_iter().filter(|(is, _)| *is);
            stops(object, preview).chain(removed.map(|(_, reason)| high(reason)))
        })
}

/// The values that build options delete with a key, or with the Secret.
pub(super) fn build_values<'a>(
    changes: &'a [Change],
    objects: &'a [PlannedObject],
) -> impl Iterator<Item = Weight> + 'a {
    let of_build = |change: &Change, secret: &PlannedObject| {
        matches!(change, Change::BuildOptions(options)
            if variables_name(&options.build) == secret.target.name)
    };
    objects
        .iter()
        .filter(|o| o.target.kind == "Secret")
        .filter(move |o| changes.iter().any(|c| of_build(c, o)))
        .filter_map(|secret| {
            if matches!(secret.write, Write::Delete { .. }) {
                return Some(high(RiskReason::Deletes));
            }
            removes_keys(secret).then(|| high(RiskReason::DeletesKeys))
        })
}

/// The workload edited, when its replicas stop, for a moment or until it is scaled up.
fn stops(object: &PlannedObject, preview: &Preview) -> impl Iterator<Item = Weight> {
    let workload = workload_of(object);
    let rollout = preview
        .rollouts
        .iter()
        .find(|rollout| Some(&rollout.workload) == workload.as_ref());
    let to_zero = rollout.filter(|r| r.replicas == Some(0) && r.from_replicas != Some(0));
    let briefly = rollout.filter(|r| r.downtime);
    let reasons = [
        to_zero.map(|r| high_for(RiskReason::ScaleToZero, &r.workload)),
        briefly.map(|r| high_for(RiskReason::Interrupts, &r.workload)),
    ];
    reasons.into_iter().flatten()
}

fn removes_keys(object: &PlannedObject) -> bool {
    matches!(object.target.kind.as_str(), "ConfigMap" | "Secret")
        && object.changes.iter().any(|change| {
            let map = change.path.split('.').next();
            change.after.is_none() && matches!(map, Some("data" | "binaryData" | "stringData"))
        })
}

/// Whether a host is not served any more. Hosts that do not read count as removed.
fn removes_host(object: &PlannedObject) -> bool {
    let kind = &object.target.kind;
    let (Some(before), Some(after)) = (&object.before, &object.after) else {
        return false;
    };
    match (hosts(kind, before), hosts(kind, after)) {
        (Ok(before), Ok(after)) => before.iter().any(|host| !after.contains(host)),
        _ => true,
    }
}

/// Whether a policy that let pods in begins to shut them off.
fn shuts_off(object: &PlannedObject) -> bool {
    let isolating = |side: Option<&_>| side.is_some_and(isolates);
    isolating(object.after.as_ref()) && !isolating(object.before.as_ref())
}
