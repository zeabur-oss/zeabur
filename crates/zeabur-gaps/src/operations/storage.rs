//! Claim health, rollout concurrency and scheduler-dependent provisioning.
use super::{
    Check, Gap, Input, IntOrString, Message, ObjectReference, Workload, name, workload_gap,
    workloads,
};

pub(super) fn lost(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    input
        .snapshot
        .persistent_volume_claims
        .iter()
        .filter(|p| p.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Lost"))
        .map(|p| {
            let mut gap = check.finding(
                ObjectReference::object("PersistentVolumeClaim", name(&p.metadata)),
                Message::new("gap.lost"),
            );
            gap.severity = zeabur_model::Severity::Warning;
            gap
        })
        .collect()
}
fn positive(value: &IntOrString, replicas: i32, round_up: bool) -> bool {
    match value {
        IntOrString::Int(n) => *n > 0,
        IntOrString::String(s) => s
            .strip_suffix('%')
            .and_then(|v| v.parse::<i64>().ok())
            .is_some_and(|v| {
                if round_up {
                    v > 0
                } else {
                    v * i64::from(replicas) >= 100
                }
            }),
    }
}
pub(super) fn rollout(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    let mut out = vec![];
    for d in &input.snapshot.deployments {
        let Some(spec) = d.spec.as_ref() else {
            continue;
        };
        if spec.replicas.unwrap_or(1) != 1
            || spec.strategy.as_ref().and_then(|s| s.type_.as_deref()) == Some("Recreate")
        {
            continue;
        }
        let rolling = spec
            .strategy
            .as_ref()
            .and_then(|s| s.rolling_update.as_ref());
        if rolling
            .and_then(|r| r.max_surge.as_ref())
            .is_some_and(|v| !positive(v, 1, true))
            || rolling
                .and_then(|r| r.max_unavailable.as_ref())
                .is_some_and(|v| positive(v, 1, false))
        {
            continue;
        }
        let Some(pod) = &spec.template.spec else {
            continue;
        };
        let mut seen = std::collections::BTreeSet::new();
        for vol in pod.volumes.iter().flatten() {
            let Some(source) = &vol.persistent_volume_claim else {
                continue;
            };
            if source.read_only == Some(true) || !seen.insert(&source.claim_name) {
                continue;
            }
            let Some(pvc) = input
                .snapshot
                .persistent_volume_claims
                .iter()
                .find(|p| name(&p.metadata) == source.claim_name)
            else {
                continue;
            };
            let Some(modes) = pvc.spec.as_ref().and_then(|s| s.access_modes.as_ref()) else {
                continue;
            };
            let [mode] = modes.as_slice() else { continue };
            if !matches!(mode.as_str(), "ReadWriteOnce" | "ReadWriteOncePod") {
                continue;
            }
            out.push(workload_gap(
                check,
                Workload::Deployment(d),
                Message::new("gap.rolloutVolume")
                    .with("claim", &source.claim_name)
                    .with("mode", mode),
                input,
            ));
        }
    }
    out
}
pub(super) fn binding(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    let mut out = vec![];
    for w in workloads(input.snapshot) {
        let Some(pod) = w.pod_spec() else { continue };
        let Some(node) = pod.node_name.as_ref().filter(|n| !n.is_empty()) else {
            continue;
        };
        let mut seen = std::collections::BTreeSet::new();
        for claim in pod
            .volumes
            .iter()
            .flatten()
            .filter_map(|v| v.persistent_volume_claim.as_ref())
            .filter(|claim| seen.insert(&claim.claim_name))
        {
            let Some(pvc) = input
                .snapshot
                .persistent_volume_claims
                .iter()
                .find(|p| name(&p.metadata) == claim.claim_name)
            else {
                continue;
            };
            if pvc.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Pending")
                && pvc
                    .spec
                    .as_ref()
                    .and_then(|s| s.storage_class_name.as_ref())
                    .is_some_and(|c| input.cluster.delayed_classes.contains(c))
            {
                out.push(workload_gap(
                    check,
                    w,
                    Message::new("gap.binding")
                        .with("node", node)
                        .with("claim", &claim.claim_name),
                    input,
                ));
            }
        }
    }
    out
}
