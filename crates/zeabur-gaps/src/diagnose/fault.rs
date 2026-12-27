//! Where each diagnosis's cause lies and who can remove it, by the sentence that states it.
//!
//! A person must not read a full node or an unreachable registry as a bug of their own.
//!
//! - A program that exits is the **code**.
//! - A command, image name, probe, port, variable, limit or node selector the service sets is its
//!   **configuration**; whoever may change the service fixes both.
//! - No node with room, and a `ResourceQuota`, are the **cluster**'s: a cluster administrator adds
//!   nodes or raises the quota. A container killed for memory without a limit of its own ran the
//!   node out of memory, the cluster's, though setting a limit is the service's fix.
//! - A registry that throttles, cannot be reached or answers what Zeabur cannot read is
//!   **upstream**, named by its host; a registry the nodes cannot reach is the cluster
//!   administrator's to fix.
//! - An ingress controller with no ready replica is that **component**'s, fixed by whoever runs it;
//!   a certificate cert-manager has not issued is cert-manager's to report, though the cause (a DNS
//!   record, a challenge the domain does not answer) is usually the service's to fix.
//! - The fallback says nothing about where the cause lies: **unknown**.
//!
//! The remedy names where the cause is removed, or the log or events that say more when Zeabur
//! cannot tell.

use zeabur_model::{DiagnosisKind, Fault, FaultLayer, Fixer, Message, Remedy};

/// The last part of a sentence key: `noLimit` of `diagnosis.outOfMemory.cause.noLimit`.
pub(crate) fn variant(message: &Message) -> &str {
    message.key.rsplit('.').next().unwrap_or_default()
}

/// The remedy of a diagnosis of `kind` whose cause is `cause` and fix `fix`.
pub(crate) fn remedy(kind: DiagnosisKind, cause: &Message, fix: &Message) -> Remedy {
    match kind {
        DiagnosisKind::CrashLoop | DiagnosisKind::RunFailed | DiagnosisKind::WrongPort => {
            Remedy::ReadLogs
        }
        DiagnosisKind::OutOfMemory => Remedy::SetMemory,
        DiagnosisKind::ProbeFailure => Remedy::SetHealthChecks,
        DiagnosisKind::Unreachable => match variant(cause) {
            "selectsNone" | "governingSelectsOther" => Remedy::EditObject,
            _ => Remedy::SetNetworking,
        },
        DiagnosisKind::RouteNotAccepted | DiagnosisKind::Domain => Remedy::SetNetworking,
        DiagnosisKind::BuildFailed => Remedy::ReadBuild,
        DiagnosisKind::ComponentDown => Remedy::SeeComponents,
        DiagnosisKind::NodeNotReady
        | DiagnosisKind::NodeMemoryPressure
        | DiagnosisKind::NodeDiskPressure
        | DiagnosisKind::NodeNetworkUnavailable
        | DiagnosisKind::NodeMemoryFull
        | DiagnosisKind::NodeDiskFull
        | DiagnosisKind::NodePidPressure => Remedy::SeeNodes,
        DiagnosisKind::QuotaBlocked => Remedy::SetReplicas,
        DiagnosisKind::Unschedulable => match variant(cause) {
            "cpu" | "memory" => Remedy::SetRequests,
            _ => Remedy::ReadEvents,
        },
        DiagnosisKind::ConfigMissing => match variant(cause) {
            "volume" => Remedy::SetStorage,
            _ => Remedy::SetVariables,
        },
        DiagnosisKind::ImagePull => Remedy::ReadEvents,
        DiagnosisKind::PodSecurity => match variant(fix) {
            "privileged" => Remedy::EditObject,
            _ => Remedy::SetSecurity,
        },
        DiagnosisKind::Unexplained => match (variant(fix), variant(cause)) {
            ("multiAttach", _) => Remedy::EditObject,
            ("outOfMemory", _) => Remedy::SetMemory,
            (_, "notReady") => Remedy::ReadLogs,
            _ => Remedy::ReadEvents,
        },
    }
}

/// Whether the sentences of a diagnosis of `kind` say only what is seen: a program that stopped
/// with an error of its own, or a replica that is not ready and no event says why.
pub(crate) fn cause_unknown(kind: DiagnosisKind, cause: &Message, fix: &Message) -> bool {
    let stopped = matches!(kind, DiagnosisKind::CrashLoop | DiagnosisKind::RunFailed)
        && matches!(variant(cause), "exitCode" | "killed" | "terminated");
    let only_seen = kind == DiagnosisKind::Unexplained
        && matches!(
            variant(fix),
            "waiting" | "terminated" | "pending" | "notReady" | "phase" | "none"
        );
    stopped || only_seen
}

/// The fault of a diagnosis of `kind` whose cause is `cause`.
pub(crate) fn fault(kind: DiagnosisKind, cause: &Message) -> Fault {
    use FaultLayer::{Cluster, Code, Configuration, Unknown, Upstream};
    use Fixer::{ClusterAdmin, You};
    let sub = variant(cause);
    match kind {
        DiagnosisKind::CrashLoop | DiagnosisKind::RunFailed => match sub {
            "exitCode" => Fault::new(Code, You),
            _ => Fault::new(Configuration, You),
        },
        DiagnosisKind::OutOfMemory => match sub {
            "noLimit" => Fault::new(Cluster, You),
            _ => Fault::new(Configuration, You),
        },
        DiagnosisKind::ImagePull => {
            let registry = cause.params.get("image").map(|image| registry(image));
            let upstream = |fixer| {
                let fault = Fault::new(Upstream, fixer);
                match &registry {
                    Some(host) => fault.of(host.clone()),
                    None => fault,
                }
            };
            match sub {
                "rateLimited" | "unknown" => upstream(You),
                "unreachable" => upstream(ClusterAdmin),
                _ => Fault::new(Configuration, You),
            }
        }
        DiagnosisKind::ProbeFailure
        | DiagnosisKind::WrongPort
        | DiagnosisKind::RouteNotAccepted
        | DiagnosisKind::Domain
        | DiagnosisKind::ConfigMissing => Fault::new(Configuration, You),
        DiagnosisKind::Unreachable => match sub {
            "controllerDown" => {
                Fault::new(FaultLayer::Component, Fixer::ComponentOwner).of("ingress")
            }
            "certificateNotReady" => Fault::new(FaultLayer::Component, You).of("cert-manager"),
            _ => Fault::new(Configuration, You),
        },
        DiagnosisKind::ComponentDown => Fault::new(FaultLayer::Component, Fixer::ComponentOwner),
        DiagnosisKind::QuotaBlocked
        | DiagnosisKind::NodeNotReady
        | DiagnosisKind::NodeMemoryPressure
        | DiagnosisKind::NodeDiskPressure
        | DiagnosisKind::NodeNetworkUnavailable
        | DiagnosisKind::NodeMemoryFull
        | DiagnosisKind::NodeDiskFull
        | DiagnosisKind::NodePidPressure => Fault::new(Cluster, ClusterAdmin),
        DiagnosisKind::PodSecurity => match cause.params.get("level").map(String::as_str) {
            Some("baseline" | "privileged") => Fault::new(Configuration, ClusterAdmin),
            _ => Fault::new(Configuration, You),
        },
        DiagnosisKind::Unschedulable => match sub {
            "placement" | "claimMissing" => Fault::new(Configuration, You),
            _ => Fault::new(Cluster, ClusterAdmin),
        },
        DiagnosisKind::BuildFailed | DiagnosisKind::Unexplained => Fault::new(Unknown, You),
    }
}

/// The registry an image reference names: its first segment when that is a host (it has a dot or
/// a port, or is `localhost`), else Docker Hub, as the container runtimes resolve a short name
/// [distribution-reference].
///
/// [distribution-reference]: https://github.com/distribution/reference/blob/main/normalize.go
fn registry(image: &str) -> String {
    match image.split_once('/') {
        Some((first, _)) if first.contains(['.', ':']) || first == "localhost" => first.to_owned(),
        _ => "docker.io".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_names_its_registry() {
        assert_eq!(registry("nginx:1.29"), "docker.io");
        assert_eq!(registry("library/nginx"), "docker.io");
        assert_eq!(registry("ghcr.io/example/blog:2.4.1"), "ghcr.io");
        assert_eq!(registry("registry.local:5000/app"), "registry.local:5000");
        assert_eq!(registry("localhost/app"), "localhost");
    }

    #[test]
    fn every_sentence_has_a_fault_and_only_the_fallback_is_unknown() {
        let cases = [
            (
                DiagnosisKind::CrashLoop,
                "diagnosis.crashLoop.cause.exitCode",
                FaultLayer::Code,
            ),
            (
                DiagnosisKind::CrashLoop,
                "diagnosis.crashLoop.cause.commandNotFound",
                FaultLayer::Configuration,
            ),
            (
                DiagnosisKind::OutOfMemory,
                "diagnosis.outOfMemory.cause.noLimit",
                FaultLayer::Cluster,
            ),
            (
                DiagnosisKind::ImagePull,
                "diagnosis.imagePull.cause.rateLimited",
                FaultLayer::Upstream,
            ),
            (
                DiagnosisKind::ImagePull,
                "diagnosis.imagePull.cause.notFound",
                FaultLayer::Configuration,
            ),
            (
                DiagnosisKind::Unschedulable,
                "diagnosis.unschedulable.cause.memory",
                FaultLayer::Cluster,
            ),
            (
                DiagnosisKind::QuotaBlocked,
                "diagnosis.quotaBlocked.cause",
                FaultLayer::Cluster,
            ),
            (
                DiagnosisKind::Unreachable,
                "diagnosis.unreachable.cause.targetPort",
                FaultLayer::Configuration,
            ),
            (
                DiagnosisKind::PodSecurity,
                "diagnosis.podSecurity.cause.runsAsRoot",
                FaultLayer::Configuration,
            ),
            (
                DiagnosisKind::Unexplained,
                "diagnosis.unexplained.cause.waiting",
                FaultLayer::Unknown,
            ),
        ];
        for (kind, key, layer) in cases {
            assert_eq!(fault(kind, &Message::new(key)).layer, layer, "{key}");
        }
        let pull = Message::new("diagnosis.imagePull.cause.unreachable")
            .with("image", "registry.example.test/app:1");
        let privileged =
            Message::new("diagnosis.podSecurity.cause.refused").with("level", "baseline");
        assert_eq!(
            fault(DiagnosisKind::PodSecurity, &privileged).fixer,
            Fixer::ClusterAdmin
        );
        assert_eq!(
            fault(DiagnosisKind::ImagePull, &pull),
            Fault::new(FaultLayer::Upstream, Fixer::ClusterAdmin).of("registry.example.test")
        );
    }
}
