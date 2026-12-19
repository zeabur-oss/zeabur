//! Risks visible in a pod template or its rollout status.
use super::{
    BTreeSet, Check, Gap, Input, IntOrString, Message, ObjectReference, name, running_containers,
    workload_gap, workloads,
};

fn config(check: &Check, input: &Input<'_>, env: bool) -> Vec<Gap> {
    let mut out = Vec::new();
    for w in workloads(input.snapshot) {
        if matches!(
            w,
            zeabur_graph::Workload::CronJob(_) | zeabur_graph::Workload::Job(_)
        ) {
            continue;
        }
        let Some(pod) = w.pod_spec() else { continue };
        let mut refs = BTreeSet::new();
        for c in running_containers(pod) {
            if env {
                for cfg in c
                    .env
                    .iter()
                    .flatten()
                    .filter_map(|v| Some(&v.value_from.as_ref()?.config_map_key_ref.as_ref()?.name))
                    .chain(
                        c.env_from
                            .iter()
                            .flatten()
                            .filter_map(|v| Some(&v.config_map_ref.as_ref()?.name)),
                    )
                {
                    refs.insert(format!("{} → {cfg}", c.name));
                }
            } else {
                for m in c.volume_mounts.iter().flatten().filter(|m| {
                    m.sub_path.as_deref().is_some_and(|s| !s.is_empty())
                        || m.sub_path_expr.as_deref().is_some_and(|s| !s.is_empty())
                }) {
                    let Some(v) = pod.volumes.iter().flatten().find(|v| v.name == m.name) else {
                        continue;
                    };
                    if let Some(cfg) = &v.config_map {
                        refs.insert(format!("{} → {}", c.name, cfg.name));
                    }
                    for cfg in v
                        .projected
                        .iter()
                        .flat_map(|p| p.sources.iter().flatten())
                        .filter_map(|s| s.config_map.as_ref())
                    {
                        refs.insert(format!("{} → {}", c.name, cfg.name));
                    }
                }
            }
        }
        if !refs.is_empty() {
            let key = if env {
                "gap.envConfig"
            } else {
                "gap.mountConfig"
            };
            out.push(workload_gap(
                check,
                w,
                Message::new(key).with("refs", refs.into_iter().collect::<Vec<_>>().join(", ")),
                input,
            ));
        }
    }
    out
}
pub(super) fn env(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    config(check, input, true)
}
pub(super) fn mount(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    config(check, input, false)
}

pub(super) fn schedule(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    input
        .snapshot
        .cron_jobs
        .iter()
        .filter_map(|c| {
            let spec = c.spec.as_ref()?;
            let delay = spec.starting_deadline_seconds?;
            if spec.suspend == Some(true) || delay >= 10 {
                return None;
            }
            Some(check.finding(
                ObjectReference::object("CronJob", name(&c.metadata)),
                Message::new("gap.schedule").with("seconds", delay.to_string()),
            ))
        })
        .collect()
}
pub(super) fn paused(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    input
        .snapshot
        .deployments
        .iter()
        .filter_map(|d| {
            let spec = d.spec.as_ref()?;
            let wanted = spec.replicas.unwrap_or(1);
            let status = d.status.as_ref()?;
            if spec.paused != Some(true)
                || wanted <= 0
                || status.updated_replicas.unwrap_or(0) >= wanted
                || status.observed_generation < d.metadata.generation
            {
                return None;
            }
            Some(workload_gap(
                check,
                zeabur_graph::Workload::Deployment(d),
                Message::new("gap.paused").with("desired", wanted.to_string()),
                input,
            ))
        })
        .collect()
}
pub(super) fn probe(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    let mut out = Vec::new();
    for w in workloads(input.snapshot) {
        let Some(pod) = w.pod_spec() else { continue };
        let mut unknown = BTreeSet::new();
        for c in running_containers(pod) {
            for (kind, probe) in [
                ("readiness", &c.readiness_probe),
                ("liveness", &c.liveness_probe),
                ("startup", &c.startup_probe),
            ] {
                let Some(p) = probe else { continue };
                let port = p
                    .http_get
                    .as_ref()
                    .map(|h| &h.port)
                    .or_else(|| p.tcp_socket.as_ref().map(|s| &s.port));
                let Some(IntOrString::String(target)) = port else {
                    continue;
                };
                if target.parse::<u16>().is_err()
                    && !c
                        .ports
                        .iter()
                        .flatten()
                        .any(|p| p.name.as_ref() == Some(target))
                {
                    unknown.insert(format!("{} / {kind}: {target}", c.name));
                }
            }
        }
        if !unknown.is_empty() {
            let mut gap = workload_gap(
                check,
                w,
                Message::new("gap.probePort")
                    .with("ports", unknown.into_iter().collect::<Vec<_>>().join(", ")),
                input,
            );
            gap.severity = zeabur_model::Severity::Warning;
            out.push(gap);
        }
    }
    out
}
