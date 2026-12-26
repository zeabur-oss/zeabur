//! What is wrong with a service because of the `Build` that makes its image.

use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_model::{
    Diagnosis, DiagnosisKind, DiagnosisSeverity, Fault, FaultLayer, Fixer, Message, PortFix,
    Remedy, Service,
};
use zeabur_modules::zeabur_builder::{self, ZeaburBuilderBuild, ZeaburBuilderRun};

use super::{RejectedCredentials, out_of_memory, problem_of, rejected};

/// How long an app has to start listening before a refused readiness probe says it listens on
/// another port.
const BIND_WINDOW: SignedDuration = SignedDuration::from_mins(1);

/// The diagnosis of `service`, whose image `build` makes and whose `newest` run may say why it
/// failed.
pub(super) fn build_failed(
    service: &Service,
    build: &ZeaburBuilderBuild,
    newest: Option<&ZeaburBuilderRun>,
) -> Diagnosis {
    let problem = problem_of(build, newest);
    let reason = problem.and_then(|p| p.reason.as_deref());
    let mut layer = FaultLayer::Configuration;
    let (why, fix) = match rejected(build, reason) {
        Some(RejectedCredentials::DeployKey) => (
            Message::new("diagnosis.buildFailed.why.deployKey"),
            Message::new("diagnosis.buildFailed.fix.deployKey"),
        ),
        Some(RejectedCredentials::Token) => (
            Message::new("diagnosis.buildFailed.why.token"),
            Message::new("diagnosis.buildFailed.fix.token"),
        ),
        None if out_of_memory(reason, newest) => (
            Message::new("diagnosis.buildFailed.why.outOfMemory"),
            Message::new("diagnosis.buildFailed.fix.outOfMemory"),
        ),
        None => {
            layer = FaultLayer::Unknown;
            let ready = build.conditions.iter().find(|c| c.type_ == "Ready");
            let said = [
                problem.and_then(|p| p.message.as_ref()),
                newest.and_then(|r| r.message.as_ref()),
                newest.and_then(|r| r.reason.as_ref()),
                ready.and_then(|c| c.message.as_ref()),
                ready.and_then(|c| c.reason.as_ref()),
            ]
            .into_iter()
            .flatten()
            .find(|text| !text.is_empty());
            let why = said.map_or_else(
                || Message::new("diagnosis.buildFailed.why.none"),
                |said| Message::new("diagnosis.buildFailed.why.message").with("message", said),
            );
            (why, Message::new("diagnosis.buildFailed.fix.steps"))
        }
    };
    let serving = service.workload.replicas.is_some_and(|r| r.ready > 0);
    let severity = if serving {
        DiagnosisSeverity::Warn
    } else {
        DiagnosisSeverity::Fail
    };
    let cause = Message::new("diagnosis.buildFailed.cause")
        .with("service", &service.workload.name)
        .with("serving", serving.to_string());
    let evidence = newest.map_or((zeabur_builder::BUILDS.kind, &build.name), |run| {
        (zeabur_builder::BUILD_RUNS.kind, &run.name)
    });
    Diagnosis {
        kind: DiagnosisKind::BuildFailed,
        severity,
        container: String::new(),
        pods: Vec::new(),
        cause,
        why,
        fix,
        evidence: vec![zeabur_model::ObjectReference::object(evidence.0, evidence.1).into()],
        last_seen_at: newest.and_then(|run| run.finished_at),
        fault: Fault::new(layer, Fixer::You),
        remedy: Remedy::ReadBuild,
        caused_by: None,
        port_fix: None,
        cause_unknown: false,
    }
}

/// Says of a container that runs a `Build`'s image, and still refuses its readiness probe
/// [`BIND_WINDOW`] after it started, that the app listens on another port. Zeabur sets `PORT` for
/// such an image and probes that port, so the probe itself is right.
pub(super) fn wrong_port(service: &mut Service, builds: &[ZeaburBuilderBuild], now: Timestamp) {
    let mut diagnoses = std::mem::take(&mut service.diagnoses);
    for diagnosis in &mut diagnoses {
        if diagnosis.kind != DiagnosisKind::ProbeFailure {
            continue;
        }
        let Some(port) = zeabur_gaps::refused_port(&diagnosis.cause) else {
            continue;
        };
        let image = service
            .containers
            .iter()
            .find(|c| c.name == diagnosis.container)
            .and_then(|c| c.image.as_deref());
        let build = service
            .build_sources
            .get(&diagnosis.container)
            .and_then(|s| s.build.as_deref())
            .and_then(|name| builds.iter().find(|b| b.name == name));
        let Some((image, build)) = image.zip(build) else {
            continue;
        };
        if !still_refusing(service, diagnosis, now) {
            continue;
        }
        let to = declared(image, build)
            .filter(|ports| !ports.contains(&port))
            .and_then(|ports| <[u16; 1]>::try_from(ports).ok())
            .map(|[only]| only);
        let port_text = port.to_string();
        let fix = to.map_or_else(
            || Message::new("diagnosis.wrongPort.fix.none"),
            |to| Message::new("diagnosis.wrongPort.fix.declared").with("to", to.to_string()),
        );
        diagnosis.cause = Message::new("diagnosis.wrongPort.cause")
            .with("container", &diagnosis.container)
            .with("port", &port_text);
        diagnosis.why = Message::new("diagnosis.wrongPort.why").with("port", &port_text);
        diagnosis.fix = fix;
        diagnosis.kind = DiagnosisKind::WrongPort;
        diagnosis.remedy = Remedy::ReadLogs;
        diagnosis.port_fix = to.map(|to| PortFix {
            container: diagnosis.container.clone(),
            from: port,
            to,
        });
    }
    service.diagnoses = diagnoses;
}

/// Whether the container is still not ready in a pod the diagnosis names, longer than
/// [`BIND_WINDOW`] after it started.
fn still_refusing(service: &Service, diagnosis: &Diagnosis, now: Timestamp) -> bool {
    service
        .pods
        .iter()
        .filter(|pod| diagnosis.pods.contains(&pod.name))
        .flat_map(|pod| &pod.container_statuses)
        .filter(|status| status.name == diagnosis.container && !status.ready)
        .filter_map(|status| status.started_at)
        .any(|started| now.duration_since(started) > BIND_WINDOW)
}

/// The TCP ports `image` declares (`EXPOSE`); none known when the container runs an older image
/// than the build's newest, whose ports may differ.
fn declared(image: &str, build: &ZeaburBuilderBuild) -> Option<Vec<u16>> {
    if !zeabur_builder::runs_latest(image, build) {
        return None;
    }
    let ports = build.exposed_ports.iter().flatten();
    Some(
        ports
            .filter_map(|spec| {
                let (port, protocol) = spec.split_once('/').unwrap_or((spec, "tcp"));
                protocol
                    .eq_ignore_ascii_case("tcp")
                    .then(|| port.parse().ok())
                    .flatten()
            })
            .filter(|port| *port > 0)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const IMAGE: &str = "zot.zot.svc:5000/lab/checkout:main-1-5d41402";
    const NOW: &str = "2026-10-26T09:00:00Z";

    fn typed<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn build(extra: &Value) -> ZeaburBuilderBuild {
        let mut value = json!({
            "name": "checkout", "archive": false, "awaitingUpload": false, "env": [],
            "suspended": false, "keelWebhooks": [],
            "readiness": {"status": "current", "reason": "ready"}, "conditions": [],
            "repository": "zot.zot.svc:5000/lab/checkout", "latestImage": IMAGE,
        });
        if let (Some(fields), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
            fields.extend(extra.clone());
        }
        typed(value)
    }

    /// The Deployment checkout, whose readiness probe says `output` and whose container started
    /// at `started`.
    fn checkout(output: &str, started: &str) -> Service {
        let snapshot = zeabur_graph::Snapshot {
            namespace: "lab".to_owned(),
            now: Some(NOW.parse().unwrap()),
            deployments: vec![typed(json!({
                "metadata": {"name": "checkout", "namespace": "lab", "uid": "checkout"},
                "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "checkout"}},
                    "template": {"metadata": {"labels": {"app": "checkout"}},
                        "spec": {"containers": [{"name": "checkout", "image": IMAGE}]}}}
            }))],
            replica_sets: vec![typed(json!({
                "name": "checkout-5d8f", "namespace": "lab", "uid": "checkout-5d8f",
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                    "name": "checkout", "uid": "checkout", "controller": true}]
            }))],
            pods: vec![typed(json!({
                "metadata": {"name": "checkout-1", "namespace": "lab",
                    "labels": {"app": "checkout"},
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                        "name": "checkout-5d8f", "uid": "checkout-5d8f", "controller": true}]},
                "spec": {"containers": [{"name": "checkout", "image": IMAGE}]},
                "status": {"phase": "Running", "containerStatuses": [{"name": "checkout",
                    "image": IMAGE, "imageID": "", "ready": false, "restartCount": 0,
                    "state": {"running": {"startedAt": started}}}]}
            }))],
            ..zeabur_graph::Snapshot::default()
        };
        let mut service = zeabur_graph::project(&snapshot).services.remove(0);
        service.diagnoses = vec![typed(json!({
            "kind": "probeFailure", "severity": "fail", "container": "checkout",
            "pods": ["checkout-1"], "evidence": [], "group": {"key": "probeFailure"},
            "cause": {"key": "diagnosis.probeFailure.cause.readiness",
                "params": {"container": "checkout", "output": output}},
            "why": {"key": "w"}, "fix": {"key": "f"},
            "fault": {"layer": "configuration", "fixer": "you"}, "remedy": "setHealthChecks"
        }))];
        service
    }

    fn judged(output: &str, started: &str, builds: &[ZeaburBuilderBuild]) -> Diagnosis {
        let mut service = checkout(output, started);
        if let Some(build) = builds.first() {
            service.build_sources.insert(
                "checkout".into(),
                zeabur_model::BuildSourceMatch {
                    build: Some(build.name.clone()),
                    candidates: vec![build.name.clone()],
                    reason: Some(zeabur_model::BuildMatchReason::Repository),
                },
            );
        }
        wrong_port(&mut service, builds, NOW.parse().unwrap());
        service.diagnoses.remove(0)
    }

    const REFUSED: &str = "dial tcp 10.42.2.31:8080: connect: connection refused";
    const LONG_AGO: &str = "2026-10-26T08:55:00Z";

    #[test]
    fn a_built_app_that_still_refuses_its_port_after_a_minute_listens_on_another() {
        let ports = [build(&json!({"exposedPorts": ["3000/tcp", "53/udp"]}))];
        let wrong = judged(REFUSED, LONG_AGO, &ports);
        assert_eq!(wrong.kind, DiagnosisKind::WrongPort);
        assert_eq!(wrong.cause.params["port"], "8080");
        assert_eq!(wrong.fix.key, "diagnosis.wrongPort.fix.declared");
        let fix = wrong.port_fix.unwrap();
        assert_eq!(
            (fix.container.as_str(), fix.from, fix.to),
            ("checkout", 8080, 3000)
        );

        let starting = judged(REFUSED, "2026-10-26T08:59:20Z", &ports);
        assert_eq!(starting.kind, DiagnosisKind::ProbeFailure);
        let slow = judged("dial tcp 10.42.2.31:8080: i/o timeout", LONG_AGO, &ports);
        assert_eq!(slow.kind, DiagnosisKind::ProbeFailure);
        let not_built = judged(REFUSED, LONG_AGO, &[]);
        assert_eq!(not_built.kind, DiagnosisKind::ProbeFailure);
    }

    #[test]
    fn a_wrong_port_offers_only_a_port_the_running_image_is_known_to_declare() {
        for extra in [
            json!({}),
            json!({"exposedPorts": ["8080/tcp", "3000/tcp"]}),
            json!({"exposedPorts": ["9000/tcp", "3000/tcp"]}),
            json!({"exposedPorts": ["53/udp"]}),
            json!({"exposedPorts": ["3000/tcp"],
                "latestImage": "zot.zot.svc:5000/lab/checkout:main-2-aaaaaaa"}),
        ] {
            let wrong = judged(REFUSED, LONG_AGO, &[build(&extra)]);
            assert_eq!(wrong.kind, DiagnosisKind::WrongPort, "{extra}");
            assert_eq!(wrong.port_fix, None, "{extra}");
            assert_eq!(wrong.fix.key, "diagnosis.wrongPort.fix.none", "{extra}");
        }
    }

    #[test]
    fn a_failed_build_says_why_as_far_as_the_builder_does() {
        let service = checkout("", LONG_AGO);
        let run = |extra: Value| -> ZeaburBuilderRun {
            let mut value = json!({"name": "checkout-1", "build": "checkout", "phase": "Failed",
                "tags": []});
            if let (Some(fields), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
                fields.extend(extra.clone());
            }
            typed(value)
        };
        let why = |b: &Value, r: Option<Value>| {
            let run = r.map(run);
            build_failed(&service, &build(b), run.as_ref()).why.key
        };
        let refused = |url: &str| {
            json!({"gitUrl": url, "credentials": {"name": "git", "own": true},
                "problem": {"condition": "SourceReady", "reason": "AuthFailed", "lasting": true}})
        };
        assert_eq!(
            why(&refused("git@github.com:a/b.git"), None),
            "diagnosis.buildFailed.why.deployKey"
        );
        assert_eq!(
            why(&refused("https://github.com/a/b"), None),
            "diagnosis.buildFailed.why.token"
        );
        assert_eq!(
            why(&json!({}), Some(json!({"reason": "OutOfMemory"}))),
            "diagnosis.buildFailed.why.outOfMemory"
        );
        assert_eq!(why(&json!({}), None), "diagnosis.buildFailed.why.none");
        let said = json!({"reason": "BuildFailed", "message": "exit code 1"});
        assert_eq!(
            build_failed(&service, &build(&json!({})), Some(&run(said)))
                .why
                .params["message"],
            "exit code 1"
        );
    }
}
