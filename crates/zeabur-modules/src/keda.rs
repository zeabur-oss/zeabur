//! KEDA: replicas that follow a schedule, a queue or another event, down to zero [keda].
//!
//! A `ScaledObject` in the project's namespace names a workload, a range of replicas and its
//! triggers. KEDA writes the `HorizontalPodAutoscaler` that sets the replicas inside the range, and
//! scales to zero itself.
//!
//! The fields written and read are in [`crd`].
//!
//! [keda]: https://keda.sh/docs/2.21/concepts/scaling-deployments/

pub mod crd;
mod queue;

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_model::{WorkloadKind, WorkloadRef};

use self::crd::{ScaleTrigger, ScaledObject};
pub use self::queue::waiting;
use crate::{Module, Read};

/// The module.
pub static MODULE: Module = Module {
    id: "keda",
    component: Some("keda"),
    capability: "event-autoscaling",
    reads: &[SCALED_OBJECTS],
    http: &[],
};

/// `keda.sh/v1alpha1` `ScaledObject`, in the project's namespace.
pub const SCALED_OBJECTS: Read = Read {
    group: "keda.sh",
    version: "v1alpha1",
    resource: "scaledobjects",
    kind: "ScaledObject",
};

/// Whether KEDA scales a workload by its rule now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ScalingState)]
pub enum State {
    /// The operator has not looked at it yet.
    Pending,
    /// A trigger asks for replicas.
    Active,
    /// No trigger asks for replicas, so the workload has the fewest it may.
    Idle,
    /// A person paused it.
    Paused,
    /// It does not work; the rule's `message` says why.
    Failed,
}

/// How KEDA scales one workload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ScalingRule)]
pub struct Rule {
    /// The workload.
    pub workload: WorkloadRef,
    /// The `ScaledObject`'s name.
    pub name: String,
    /// The fewest replicas while a trigger is active.
    pub minimum: i32,
    /// The most replicas.
    pub maximum: i32,
    /// The replicas while no trigger is active, when they are not `minimum`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle: Option<i32>,
    /// What asks for replicas, as the object has them.
    pub triggers: Vec<ScaleTrigger>,
    /// Whether a trigger counts the work that waits in a queue.
    pub queue: bool,
    /// The work that waits in its queues; absent when it is not known, such as at zero replicas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<u64>,
    /// Whether it works.
    pub state: State,
    /// Why it does not, in KEDA's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// The workload `object` scales; `None` for a target that is not a workload Zeabur shows.
#[must_use]
pub fn target(object: &ScaledObject) -> Option<WorkloadRef> {
    let target = &object.spec.scale_target_ref;
    if target
        .api_version
        .as_deref()
        .is_some_and(|v| v != "apps/v1")
    {
        return None;
    }
    let kind = target.kind.as_deref().unwrap_or("Deployment");
    let kind = [WorkloadKind::Deployment, WorkloadKind::StatefulSet]
        .into_iter()
        .find(|k| k.as_str() == kind)?;
    Some(WorkloadRef {
        kind,
        name: target.name.clone(),
    })
}

/// The rule `object` holds, without the waiting work; `None` when its target is not a workload
/// Zeabur shows.
#[must_use]
pub fn rule(object: &ScaledObject) -> Option<Rule> {
    let workload = target(object)?;
    let spec = &object.spec;
    let ready = object.condition("Ready").filter(|c| c.status != "Unknown");
    let state = if object.holds("Paused") {
        State::Paused
    } else if ready.is_none() {
        State::Pending
    } else if !object.holds("Ready") {
        State::Failed
    } else if object.holds("Active") {
        State::Active
    } else {
        State::Idle
    };
    Some(Rule {
        workload,
        name: object.metadata.name.clone().unwrap_or_default(),
        minimum: spec.min_replica_count.unwrap_or(0),
        maximum: spec.max_replica_count.unwrap_or(100),
        idle: spec.idle_replica_count,
        triggers: spec.triggers.clone(),
        queue: queue::scales_on_queue(object),
        waiting: None,
        state,
        message: ready
            .filter(|_| state == State::Failed)
            .and_then(|c| c.message.clone()),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn scaled(target: &Value, conditions: &[(&str, &str)]) -> ScaledObject {
        let conditions: Vec<_> = conditions
            .iter()
            .map(|(type_, status)| {
                json!({"type": type_, "status": status, "reason": "", "message": "said"})
            })
            .collect();
        serde_json::from_value(json!({
            "apiVersion": "keda.sh/v1alpha1", "kind": "ScaledObject", "metadata": {"name": "web"},
            "spec": {"scaleTargetRef": target, "triggers": [{"type": "cron", "metadata": {}}]},
            "status": {"conditions": conditions}
        }))
        .unwrap()
    }

    #[test]
    fn what_the_object_leaves_out_is_what_keda_takes() {
        let rule = rule(&scaled(&json!({"name": "web"}), &[])).unwrap();
        assert_eq!(rule.workload.kind, WorkloadKind::Deployment);
        assert_eq!((rule.minimum, rule.maximum), (0, 100));
        assert_eq!(rule.state, State::Pending);
    }

    #[test]
    fn the_state_says_whether_replicas_follow_the_rule() {
        let state = |conditions: &[(&str, &str)]| {
            let rule = rule(&scaled(&json!({"name": "web"}), conditions)).unwrap();
            (rule.state, rule.message)
        };
        assert_eq!(state(&[("Ready", "Unknown")]), (State::Pending, None));
        assert_eq!(
            state(&[("Ready", "True"), ("Active", "True")]),
            (State::Active, None)
        );
        assert_eq!(
            state(&[("Ready", "True"), ("Active", "False")]),
            (State::Idle, None)
        );
        assert_eq!(
            state(&[("Ready", "True"), ("Paused", "True")]),
            (State::Paused, None)
        );
        assert_eq!(
            state(&[("Ready", "False")]),
            (State::Failed, Some("said".to_owned()))
        );
    }

    #[test]
    fn a_target_that_is_no_service_has_no_rule() {
        let argo = json!({"apiVersion": "argoproj.io/v1alpha1", "kind": "Rollout", "name": "web"});
        assert_eq!(rule(&scaled(&argo, &[])), None);
        assert_eq!(
            rule(&scaled(&json!({"kind": "ReplicaSet", "name": "web"}), &[])),
            None
        );
    }
}
