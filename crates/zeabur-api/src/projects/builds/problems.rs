//! What is wrong with a service because of the `Build` that makes its image.

use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_model::{
    Diagnosis, DiagnosisGroup, DiagnosisKind, DiagnosisSeverity, Fault, FaultLayer, Fixer, Message,
    PortFix, Remedy, Service,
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
    let serving = service.pods.iter().any(|pod| pod.ready);
    let cause = Message::new("diagnosis.buildFailed.cause")
        .with("service", &service.workload.name)
        .with("serving", serving.to_string());
    let evidence = newest.map_or_else(
        || (zeabur_builder::BUILDS.kind, &build.name),
        |run| (zeabur_builder::BUILD_RUNS.kind, &run.name),
    );
    Diagnosis {
        kind: DiagnosisKind::BuildFailed,
        severity: DiagnosisSeverity::Fail,
        container: String::new(),
        pods: Vec::new(),
        group: DiagnosisGroup::of(DiagnosisKind::BuildFailed, &cause),
        cause,
        why,
        fix,
        evidence: vec![zeabur_model::ObjectReference::object(evidence.0, evidence.1).into()],
        last_seen_at: newest.and_then(|run| run.finished_at),
        fault: Fault::new(layer, Fixer::You),
        remedy: Remedy::ReadBuild,
        incident: None,
        port_fix: None,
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
        let Some((image, build)) =
            image.and_then(|image| Some((image, zeabur_builder::build_of(image, builds)?)))
        else {
            continue;
        };
        if !still_refusing(service, diagnosis, now) {
            continue;
        }
        let to = declared(image, build)
            .filter(|ports| !ports.contains(&port))
            .and_then(|ports| ports.into_iter().min());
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
        diagnosis.group = DiagnosisGroup::of(DiagnosisKind::WrongPort, &diagnosis.cause);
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
