//! Service and Ingress references.
use k8s_openapi::api::networking::v1::IngressBackend;

use super::{Check, Gap, Input, Message, ObjectReference, name, workloads};

pub(super) fn unmatched(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    if !input.services_readable || input.cluster.workloads_incomplete {
        return vec![];
    }
    let snap = input.snapshot;
    let templates = workloads(snap);
    let labels: Vec<_> = templates
        .iter()
        .filter_map(|w| w.pod_template()?.metadata.as_ref()?.labels.as_ref())
        .chain(snap.pods.iter().filter_map(|p| p.metadata.labels.as_ref()))
        .collect();
    let mut out = Vec::new();
    for svc in &snap.services {
        let Some(spec) = &svc.spec else { continue };
        let Some(sel) = spec.selector.as_ref().filter(|s| !s.is_empty()) else {
            continue;
        };
        if spec.type_.as_deref() == Some("ExternalName")
            || labels
                .iter()
                .any(|l| sel.iter().all(|(k, v)| l.get(k) == Some(v)))
        {
            continue;
        }
        let required = sel
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        out.push(check.finding(
            ObjectReference::field("Service", name(&svc.metadata), "spec.selector".into()),
            Message::new("gap.unmatched").with("selector", required),
        ));
    }
    out
}

fn backends(input: &Input<'_>, check: &Check, missing: bool) -> Vec<Gap> {
    if !input.services_readable {
        return vec![];
    }
    let mut out = Vec::new();
    for ing in &input.snapshot.ingresses {
        let Some(spec) = &ing.spec else { continue };
        let mut inspect = |backend: &IngressBackend, path: String| {
            let Some(target) = &backend.service else {
                return;
            };
            let service = input
                .snapshot
                .services
                .iter()
                .find(|s| name(&s.metadata) == target.name);
            let subject = ObjectReference::field("Ingress", name(&ing.metadata), path);
            if missing {
                if service.is_none() {
                    out.push(check.finding(
                        subject,
                        Message::new("gap.backendMissing").with("backend", &target.name),
                    ));
                }
                return;
            }
            let (Some(spec), Some(port)) =
                (service.and_then(|s| s.spec.as_ref()), target.port.as_ref())
            else {
                return;
            };
            if spec.type_.as_deref() == Some("ExternalName") {
                return;
            }
            let matched =
                spec.ports.iter().flatten().any(|p| {
                    port.number == Some(p.port) || port.name.is_some() && p.name == port.name
                });
            if !matched {
                let wanted = port
                    .name
                    .clone()
                    .or_else(|| port.number.map(|n| n.to_string()))
                    .unwrap_or_default();
                out.push(
                    check.finding(
                        subject,
                        Message::new("gap.backendPort")
                            .with("backend", &target.name)
                            .with("port", wanted),
                    ),
                );
            }
        };
        if let Some(b) = &spec.default_backend {
            inspect(b, "spec.defaultBackend.service".into());
        }
        for (i, r) in spec.rules.iter().flatten().enumerate() {
            if let Some(http) = &r.http {
                for (j, p) in http.paths.iter().enumerate() {
                    inspect(
                        &p.backend,
                        format!("spec.rules[{i}].http.paths[{j}].backend.service"),
                    );
                }
            }
        }
    }
    out
}
pub(super) fn missing(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    backends(input, check, true)
}
pub(super) fn port(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    backends(input, check, false)
}
pub(super) fn governing(check: &Check, input: &Input<'_>) -> Vec<Gap> {
    if !input.services_readable {
        return vec![];
    }
    input
        .snapshot
        .stateful_sets
        .iter()
        .filter_map(|sts| {
            let spec = sts.spec.as_ref()?;
            // The Service gives each replica an address for the others. One alone needs none.
            if spec.replicas.unwrap_or(1) < 2 {
                return None;
            }
            let target = spec.service_name.as_deref().filter(|n| !n.is_empty())?;
            if input
                .snapshot
                .services
                .iter()
                .any(|s| name(&s.metadata) == target)
            {
                return None;
            }
            Some(check.finding(
                ObjectReference::object("StatefulSet", name(&sts.metadata)),
                Message::new("gap.governing").with("backend", target),
            ))
        })
        .collect()
}
