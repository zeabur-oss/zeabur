//! How much a planned change can hurt, which decides how a person confirms it.
//!
//! Every write is planned and applied the same way; only the confirmation changes with the risk.
//! A change that is easy to take back and keeps the service up is confirmed lightly. A change
//! that loses data, takes the service down or cannot be reversed is confirmed in full, with its
//! consequence first. Confirmations stay rare and specific so they keep their weight
//! [nng-confirmation].
//!
//! Rules, per change (a plan of several changes takes the highest; no change is normal):
//! - low: restarting a workload that keeps serving meanwhile, as the preview says; scaling to one
//!   pod or more; adopting a namespace, creating a project, its details and build limits, a rebuild
//!   and an upload token.
//! - high, with the reason the confirmation states: a restart that interrupts the service; scaling
//!   to zero; removing a ConfigMap or Secret key; a rollback; a new volume that interrupts the
//!   service, and any change of a volume it has (a claim cannot shrink, a moved mount hides the
//!   files); a YAML edit, written as typed (a form's spec-only edit is not), with the reasons of
//!   what it shuts off or removes ([`edited`]); removing a domain; the project's own NetworkPolicy,
//!   which isolates the project, one that isolates its pods, or an egress limit; opening a port to
//!   the internet; deleting an object or a project.
//! - normal: everything else.
//!
//! [nng-confirmation]: https://www.nngroup.com/articles/confirmation-dialog/

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_kube::k8s_openapi::api::networking::v1::NetworkPolicy;
use zeabur_model::WorkloadRef;
use zeabur_model::kernel::isolation::PROJECT_POLICY;
use zeabur_plan::json::{read, read_at};
use zeabur_plan::{Change, PlannedObject};

use super::preview::Preview;

mod edited;

/// How much a change can hurt.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum RiskLevel {
    /// Easy to take back, and the service stays up.
    Low,
    /// Neither low nor high.
    Normal,
    /// It loses data, takes the service down or cannot be reversed.
    High,
}

/// Why a change is high risk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RiskReason {
    /// A restart or a new volume that interrupts the service, as its rollout's `downtime` says.
    Interrupts,
    /// Scaling to zero stops the workload.
    ScaleToZero,
    /// It removes ConfigMap or Secret keys.
    DeletesKeys,
    /// A rollback.
    Rollback,
    /// A change of a volume the service has: a claim cannot shrink, and a moved mount hides its
    /// files.
    Storage,
    /// A YAML edit, written as typed.
    YamlEdit,
    /// It removes a domain.
    RemovesDomain,
    /// A NetworkPolicy or egress limit that shuts pods off.
    Isolates,
    /// The project's own NetworkPolicy, which keeps other projects out.
    IsolatesProject,
    /// It opens a port to the internet.
    OpensPort,
    /// It deletes an object or a project, which cannot be taken back.
    Deletes,
}

/// One reason of a high risk, with the workloads it names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RiskCause {
    /// The reason.
    pub reason: RiskReason,
    /// For `interrupts`, the workloads that are interrupted; for `scaleToZero`, the
    /// stopped workloads; empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workloads: Vec<WorkloadRef>,
}

/// The risk of a plan's changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Risk {
    /// The highest of the changes.
    pub level: RiskLevel,
    /// The reasons of the high-risk changes, each once, in the order of the changes.
    pub reasons: Vec<RiskCause>,
}

/// The risk of one change.
struct Weight {
    level: RiskLevel,
    reason: Option<RiskReason>,
    workload: Option<WorkloadRef>,
}

const fn weight(level: RiskLevel) -> Weight {
    Weight {
        level,
        reason: None,
        workload: None,
    }
}

const fn high(reason: RiskReason) -> Weight {
    Weight {
        level: RiskLevel::High,
        reason: Some(reason),
        workload: None,
    }
}

fn high_for(reason: RiskReason, workload: &WorkloadRef) -> Weight {
    Weight {
        workload: Some(workload.clone()),
        ..high(reason)
    }
}

/// The risk of `changes`, planned as `objects` with what `preview` says; see the module
/// documentation.
pub(crate) fn weigh_plan(changes: &[Change], objects: &[PlannedObject], preview: &Preview) -> Risk {
    let interrupted = preview.interrupted();
    let mut weights: Vec<_> = changes.iter().map(|c| weigh_one(c, &interrupted)).collect();
    for object in objects {
        if let Some(index) = object.change
            && matches!(changes.get(index), Some(Change::Create { .. }))
            && let Some(after) = &object.after
            && let Some(slot) = weights.get_mut(index)
        {
            *slot = weigh_create(after);
        }
    }
    weights.extend(edited::weigh(changes, objects, preview));
    weights.extend(edited::build_values(changes, objects));
    highest(&weights)
}

fn highest(weights: &[Weight]) -> Risk {
    let level = weights
        .iter()
        .map(|w| w.level)
        .max()
        .unwrap_or(RiskLevel::Normal);
    let mut reasons: Vec<RiskCause> = Vec::new();
    for one in weights {
        let Some(reason) = one.reason else { continue };
        let found = reasons.iter().position(|c| c.reason == reason);
        let at = found.unwrap_or_else(|| {
            reasons.push(RiskCause {
                reason,
                workloads: Vec::new(),
            });
            reasons.len() - 1
        });
        if let (Some(cause), Some(workload)) = (reasons.get_mut(at), &one.workload)
            && !cause.workloads.contains(workload)
        {
            cause.workloads.push(workload.clone());
        }
    }
    Risk { level, reasons }
}

fn weigh_one(change: &Change, interrupted: &[&WorkloadRef]) -> Weight {
    match change {
        Change::Restart { workload } => {
            if interrupted.contains(&workload) {
                high_for(RiskReason::Interrupts, workload)
            } else {
                weight(RiskLevel::Low)
            }
        }
        Change::AddVolume { workload, .. }
        | Change::KeepFile { workload, .. }
        | Change::StopKeepingFile { workload, .. }
            if interrupted.contains(&workload) =>
        {
            high_for(RiskReason::Interrupts, workload)
        }
        Change::Scale {
            workload,
            replicas: 0,
        } => high_for(RiskReason::ScaleToZero, workload),
        Change::Scale { .. }
        | Change::Adopt
        | Change::CreateProject { .. }
        | Change::Details { .. }
        | Change::BuildLimits { .. }
        | Change::WarnRestricted
        | Change::SkipSuggestion { .. }
        | Change::ChooseBuild { .. }
        | Change::Rebuild { .. }
        | Change::Upload { .. } => weight(RiskLevel::Low),
        Change::Data { changes, .. } if changes.iter().any(|edit| edit.value().is_none()) => {
            high(RiskReason::DeletesKeys)
        }
        Change::EgressLimit(limit) if limit.enabled => high(RiskReason::Isolates),
        Change::PublicPort(port) if !port.remove => high(RiskReason::OpensPort),
        Change::Rollback { .. } => high(RiskReason::Rollback),
        Change::ExpandVolume { .. }
        | Change::EditMount { .. }
        | Change::RemoveVolume { .. }
        | Change::SwapClaim { .. } => high(RiskReason::Storage),
        Change::Edit {
            spec_only: false, ..
        } => high(RiskReason::YamlEdit),
        Change::RemoveDomain { .. } => high(RiskReason::RemovesDomain),
        Change::Delete { .. }
        | Change::RemoveBuild { .. }
        | Change::DeleteProject
        | Change::ForceDeleteProject => high(RiskReason::Deletes),
        Change::Env { .. }
        | Change::KeepFile { .. }
        | Change::StopKeepingFile { .. }
        | Change::Data { .. }
        | Change::AddDomain(_)
        | Change::RenameDomain { .. }
        | Change::Redirect(_)
        | Change::BasicAuth(_)
        | Change::IpAllow(_)
        | Change::EgressLimit(_)
        | Change::ErrorPageHtml(_)
        | Change::PageServer(_)
        | Change::Template(_)
        | Change::UpgradeTemplate(_)
        | Change::ErrorPages(_)
        | Change::Maintenance(_)
        | Change::Certificate(_)
        | Change::EnvImport(_)
        | Change::PublicPort(_)
        | Change::AddVolume { .. }
        | Change::LabelVolume(_)
        | Change::Probe { .. }
        | Change::StartCommand { .. }
        | Change::Port { .. }
        | Change::SetServiceDisplayName { .. }
        | Change::SetRootDisplayName { .. }
        | Change::ConfigReload { .. }
        | Change::Image { .. }
        | Change::BuildOptions(_)
        | Change::AutoUpdate { .. }
        | Change::Group { .. }
        | Change::Resources { .. }
        | Change::SecurityProfile { .. }
        | Change::Servers(_)
        | Change::Edit { .. }
        | Change::Create { .. }
        | Change::CreateBuiltService(_)
        | Change::CreateImageService(_)
        | Change::Compose(_)
        | Change::CreateObjectStorage(_)
        | Change::SetBuild(_)
        | Change::CopyS3Keys(_)
        | Change::Unadopt
        | Change::ScheduleTask { .. }
        | Change::RunTask { .. }
        | Change::EditTask { .. }
        | Change::DebugContainer { .. }
        | Change::RestartRoot { .. }
        | Change::ClusterTools => weight(RiskLevel::Normal),
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn weigh_create(object: &serde_json::Value) -> Weight {
    if isolates(object) {
        high(RiskReason::Isolates)
    } else if isolates_project(object) {
        high(RiskReason::IsolatesProject)
    } else {
        weight(RiskLevel::Normal)
    }
}

/// Whether `object` is a NetworkPolicy that shuts its pods off: it limits what they send
/// (`Egress`), or it covers ingress and lets nothing in. A policy that only admits more is not:
/// Kubernetes adds the rules of every policy that selects a pod [k8s-network-policies]. An object
/// whose kind, or whose NetworkPolicy, does not read may shut pods off, so it counts.
///
/// [k8s-network-policies]: https://kubernetes.io/docs/concepts/services-networking/network-policies/
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn isolates(object: &serde_json::Value) -> bool {
    match read_at::<String>(object, "/kind") {
        Ok(Some(kind)) if kind == "NetworkPolicy" => {}
        Ok(_) => return false,
        Err(_) => return true,
    }
    let Ok(policy) = read::<NetworkPolicy>(object) else {
        return true;
    };
    let spec = policy.spec.unwrap_or_default();
    let types = spec.policy_types.as_deref();
    // Without policyTypes a policy covers ingress, and egress when it has egress rules.
    let egress = types.map_or_else(
        || spec.egress.is_some(),
        |t| t.iter().any(|t| t == "Egress"),
    );
    let ingress = types.is_none_or(|t| t.iter().any(|t| t == "Ingress"));
    egress || (ingress && spec.ingress.unwrap_or_default().is_empty())
}

/// Whether `object` is the project's own policy: it lets some pods in, but none of another project.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn isolates_project(object: &serde_json::Value) -> bool {
    let is = |pointer: &str, value: &str| {
        read_at::<String>(object, pointer).is_ok_and(|found| found.as_deref() == Some(value))
    };
    is("/kind", "NetworkPolicy") && is("/metadata/name", PROJECT_POLICY)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_model::WorkloadKind;
    use zeabur_model::kernel::isolation::{allow_from, project_policy};

    use super::*;

    fn api() -> WorkloadRef {
        WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "api".to_owned(),
        }
    }

    fn change(value: serde_json::Value) -> Change {
        serde_json::from_value(value).unwrap()
    }

    fn workload() -> serde_json::Value {
        json!({"kind": "Deployment", "name": "api"})
    }

    fn weigh(changes: &[Change], interrupted: &[&WorkloadRef]) -> Risk {
        let weights: Vec<Weight> = changes.iter().map(|c| weigh_one(c, interrupted)).collect();
        highest(&weights)
    }

    fn reasons(risk: &Risk) -> Vec<RiskReason> {
        risk.reasons.iter().map(|c| c.reason).collect()
    }

    #[test]
    fn a_restart_is_high_only_when_it_interrupts_the_service() {
        let restart = [change(json!({"op": "restart", "workload": workload()}))];
        assert_eq!(weigh(&restart, &[]).level, RiskLevel::Low);
        let interrupts = weigh(&restart, &[&api()]);
        assert_eq!(interrupts.level, RiskLevel::High);
        assert_eq!(
            interrupts.reasons,
            [RiskCause {
                reason: RiskReason::Interrupts,
                workloads: vec![api()],
            }]
        );
    }

    #[test]
    fn scaling_to_zero_is_high_and_names_the_workload() {
        let stop = weigh(
            &[change(
                json!({"op": "scale", "workload": workload(), "replicas": 0}),
            )],
            &[],
        );
        assert_eq!(stop.level, RiskLevel::High);
        assert_eq!(stop.reasons[0].workloads, [api()]);
        let up = weigh(
            &[change(
                json!({"op": "scale", "workload": workload(), "replicas": 3}),
            )],
            &[],
        );
        assert_eq!(up.level, RiskLevel::Low);
    }

    #[test]
    fn a_plan_takes_its_highest_change_and_each_reason_once_in_change_order() {
        let changes = [
            change(json!({"op": "env", "workload": workload(), "changes": []})),
            change(json!({"op": "rollback", "workload": workload(), "revision": 1})),
            change(json!({"op": "removeDomain",
                "route": {"kind": "Ingress", "name": "web"}, "hostname": "a.test"})),
            change(json!({"op": "rollback", "workload": workload(), "revision": 2})),
        ];
        let risk = weigh(&changes, &[]);
        assert_eq!(risk.level, RiskLevel::High);
        assert_eq!(
            reasons(&risk),
            [RiskReason::Rollback, RiskReason::RemovesDomain]
        );
        assert_eq!(weigh(&[], &[]).level, RiskLevel::Normal);
        assert_eq!(weigh(&changes[..1], &[]).level, RiskLevel::Normal);
    }

    #[test]
    fn removing_a_key_is_high_and_setting_one_is_normal() {
        let data = |edit: serde_json::Value| {
            change(json!({"op": "data", "kind": "ConfigMap", "name": "app", "changes": [edit]}))
        };
        assert_eq!(
            reasons(&weigh(&[data(json!({"op": "remove", "key": "A"}))], &[])),
            [RiskReason::DeletesKeys]
        );
        assert_eq!(
            weigh(&[data(json!({"op": "set", "key": "A", "value": "1"}))], &[]).level,
            RiskLevel::Normal
        );
    }

    #[test]
    fn a_yaml_edit_is_high_and_a_forms_spec_edit_is_not() {
        let edit = |spec_only: bool| {
            change(json!({"op": "edit",
                "resource": {"group": "apps", "version": "v1", "resource": "deployments"},
                "name": "api", "yaml": "{}", "specOnly": spec_only}))
        };
        assert_eq!(reasons(&weigh(&[edit(false)], &[])), [RiskReason::YamlEdit]);
        assert_eq!(weigh(&[edit(true)], &[]).level, RiskLevel::Normal);
    }

    #[test]
    fn a_policy_isolates_when_it_limits_egress_or_lets_nothing_in() {
        let policy = |spec: serde_json::Value| {
            json!({"apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                "metadata": {"name": "p"}, "spec": spec})
        };
        let selector = json!({"matchLabels": {"app": "api"}});
        assert!(isolates(&policy(json!({"podSelector": selector}))));
        assert!(isolates(&policy(
            json!({"podSelector": selector, "egress": [{}]})
        )));
        assert!(isolates(&policy(json!({"podSelector": selector,
            "policyTypes": ["Egress"], "egress": [{"to": []}]}))));
        // An allow rule only admits more.
        assert!(!isolates(&policy(json!({"podSelector": selector,
            "ingress": [{"from": [{"podSelector": {}}]}]}))));
        assert!(!isolates(
            &json!({"kind": "ConfigMap", "metadata": {"name": "p"}})
        ));
    }

    #[test]
    fn the_projects_own_policy_isolates_the_project_and_one_that_lets_a_project_in_does_not() {
        let create = |policy: NetworkPolicy| {
            highest(&[weigh_create(&serde_json::to_value(policy).unwrap())])
        };
        let own = create(project_policy("shop"));
        assert_eq!(own.level, RiskLevel::High);
        assert_eq!(reasons(&own), [RiskReason::IsolatesProject]);
        assert_eq!(reasons(&create(allow_from("shop", "blog"))), []);
    }

    #[test]
    fn a_policy_that_does_not_read_counts_as_isolating() {
        assert!(isolates(&json!({"apiVersion": "networking.k8s.io/v1",
            "kind": "NetworkPolicy", "spec": {"policyTypes": "Egress"}})));
        assert!(isolates(
            &json!({"apiVersion": "v1", "kind": ["NetworkPolicy"]})
        ));
        assert!(!isolates(&json!({"apiVersion": "v1", "kind": "ConfigMap"})));
    }

    #[test]
    fn opening_a_port_and_limiting_egress_are_high_and_their_inverses_normal() {
        let port = |remove: bool| {
            change(
                json!({"op": "publicPort", "workload": workload(), "service": "api",
                "port": 5432, "protocol": "TCP", "remove": remove}),
            )
        };
        assert_eq!(
            reasons(&weigh(&[port(false)], &[])),
            [RiskReason::OpensPort]
        );
        assert_eq!(weigh(&[port(true)], &[]).level, RiskLevel::Normal);
        let egress = |enabled: bool| {
            change(
                json!({"op": "egressLimit", "workload": workload(), "enabled": enabled,
                "cidrs": []}),
            )
        };
        assert_eq!(
            reasons(&weigh(&[egress(true)], &[])),
            [RiskReason::Isolates]
        );
        assert_eq!(weigh(&[egress(false)], &[]).level, RiskLevel::Normal);
    }

    #[test]
    fn a_new_volume_is_high_only_when_it_interrupts_the_service() {
        let add = [change(json!({"op": "addVolume", "workload": workload(),
            "volume": {"name": "data", "mountPath": "/data", "size": "1Gi"}}))];
        assert_eq!(weigh(&add, &[]).level, RiskLevel::Normal);
        let interrupts = weigh(&add, &[&api()]);
        assert_eq!(interrupts.level, RiskLevel::High);
        assert_eq!(reasons(&interrupts), [RiskReason::Interrupts]);
    }

    #[test]
    fn deletions_storage_and_project_changes_weigh_as_the_rules_say() {
        let delete = change(json!({"op": "delete",
            "resource": {"group": "", "version": "v1", "resource": "configmaps"}, "name": "a"}));
        assert_eq!(reasons(&weigh(&[delete], &[])), [RiskReason::Deletes]);
        let expand = change(json!({"op": "expandVolume", "claim": "data", "size": "2Gi"}));
        assert_eq!(reasons(&weigh(&[expand], &[])), [RiskReason::Storage]);
        assert_eq!(
            weigh(&[change(json!({"op": "adopt"}))], &[]).level,
            RiskLevel::Low
        );
        assert_eq!(
            weigh(&[change(json!({"op": "unadopt"}))], &[]).level,
            RiskLevel::Normal
        );
        assert_eq!(
            reasons(&weigh(&[change(json!({"op": "deleteProject"}))], &[])),
            [RiskReason::Deletes]
        );
    }
}
