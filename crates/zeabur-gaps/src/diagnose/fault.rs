//! Where each diagnosis's cause lies and who can remove it: by its kind, or as the code that finds
//! it says.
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

use zeabur_model::{
    Diagnosis, DiagnosisKind, DiagnosisReason, DiagnosisSeverity, Fault, FaultLayer, Fixer,
    Message, Remedy,
};

use crate::ComponentKind;

/// Where most diagnoses of `kind` lie, who can fix them and what to change.
const fn usual(kind: DiagnosisKind) -> (FaultLayer, Fixer, Remedy) {
    use FaultLayer::{Cluster, Component, Configuration, Unknown};
    use Fixer::{ClusterAdmin, ComponentOwner, You};
    match kind {
        DiagnosisKind::CrashLoop | DiagnosisKind::RunFailed | DiagnosisKind::WrongPort => {
            (Configuration, You, Remedy::ReadLogs)
        }
        DiagnosisKind::OutOfMemory => (Configuration, You, Remedy::SetMemory),
        DiagnosisKind::ImagePull => (Configuration, You, Remedy::ReadEvents),
        DiagnosisKind::ProbeFailure => (Configuration, You, Remedy::SetHealthChecks),
        DiagnosisKind::Unreachable | DiagnosisKind::RouteNotAccepted | DiagnosisKind::Domain => {
            (Configuration, You, Remedy::SetNetworking)
        }
        DiagnosisKind::ConfigMissing => (Configuration, You, Remedy::SetVariables),
        DiagnosisKind::PodSecurity => (Configuration, You, Remedy::SetSecurity),
        DiagnosisKind::Unschedulable => (Cluster, ClusterAdmin, Remedy::ReadEvents),
        DiagnosisKind::QuotaBlocked => (Cluster, ClusterAdmin, Remedy::SetReplicas),
        DiagnosisKind::NodeNotReady
        | DiagnosisKind::NodeMemoryPressure
        | DiagnosisKind::NodeDiskPressure
        | DiagnosisKind::NodeNetworkUnavailable
        | DiagnosisKind::NodeMemoryFull
        | DiagnosisKind::NodeDiskFull
        | DiagnosisKind::NodePidPressure => (Cluster, ClusterAdmin, Remedy::SeeNodes),
        DiagnosisKind::ComponentDown => (Component, ComponentOwner, Remedy::SeeComponents),
        DiagnosisKind::BuildFailed => (Unknown, You, Remedy::ReadBuild),
        DiagnosisKind::Unexplained => (Unknown, You, Remedy::ReadEvents),
    }
}

/// A diagnosis of `kind` with these sentences. Whoever finds it adds what else is known.
#[must_use]
pub fn diagnosis(kind: DiagnosisKind, (cause, why, fix): (Message, Message, Message)) -> Diagnosis {
    let (layer, fixer, remedy) = usual(kind);
    Diagnosis {
        kind,
        reason: None,
        severity: DiagnosisSeverity::Fail,
        container: String::new(),
        pods: Vec::new(),
        cause,
        why,
        fix,
        evidence: Vec::new(),
        last_seen_at: None,
        cause_unknown: false,
        fault: Fault::new(layer, fixer),
        remedy,
        caused_by: None,
        port_fix: None,
        browser_check: None,
    }
}

/// The diagnosis that traffic does not arrive because of `reason`; `with` adds the values to each
/// sentence.
pub(crate) fn unreachable(reason: DiagnosisReason, with: impl Fn(Message) -> Message) -> Diagnosis {
    let sentence = |part: &str| {
        let key = format!("diagnosis.unreachable.{part}.{}", reason.as_str());
        with(Message::new(&key))
    };
    let sentences = (sentence("cause"), sentence("why"), sentence("fix"));
    let mut found = diagnosis(DiagnosisKind::Unreachable, sentences);
    found.reason = Some(reason);
    if matches!(
        reason,
        DiagnosisReason::SelectsNone | DiagnosisReason::GoverningSelectsOther
    ) {
        found.remedy = Remedy::EditObject;
    } else if reason == DiagnosisReason::ControllerDown {
        found.fault = Fault::new(FaultLayer::Component, Fixer::ComponentOwner).of("ingress");
        found.caused_by = Some(ComponentKind::IngressController.problem());
    } else if reason == DiagnosisReason::CertificateNotReady {
        found.fault = Fault::new(FaultLayer::Component, Fixer::You).of("cert-manager");
    }
    found
}
