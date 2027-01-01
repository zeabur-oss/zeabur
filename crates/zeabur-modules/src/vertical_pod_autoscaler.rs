//! The Vertical Pod Autoscaler's recommender: suggested CPU and memory requests from measured
//! use [vpa].
//!
//! The catalogue's component runs only the recommender; the updater and the admission controller
//! stay off, so nothing changes a pod by itself. The recommender keeps a suggestion only for a
//! workload that a `VerticalPodAutoscaler` names. Zeabur writes one for each service, with
//! `updateMode: Off`, and shows its suggestion next to the service's requests.
//!
//! The fields written and read are in [`crd`].
//!
//! [vpa]: https://github.com/kubernetes/autoscaler/tree/master/vertical-pod-autoscaler

pub mod crd;

use zeabur_model::kernel::names::LABEL_SERVICE;
use zeabur_model::kernel::quantity;
use zeabur_model::{WorkloadKind, WorkloadRef};

use self::crd::{
    TargetRef, UpdateMode, UpdatePolicy, VerticalPodAutoscaler, VerticalPodAutoscalerSpec,
};
use crate::{Module, Read};

/// The module.
pub static MODULE: Module = Module {
    id: "vertical-pod-autoscaler",
    component: Some("vertical-pod-autoscaler"),
    capability: "resource-recommendations",
    reads: &[AUTOSCALERS],
    http: &[],
};

/// `autoscaling.k8s.io/v1` `VerticalPodAutoscaler`, in the project's namespace.
pub const AUTOSCALERS: Read = Read {
    group: "autoscaling.k8s.io",
    version: "v1",
    resource: "verticalpodautoscalers",
    kind: "VerticalPodAutoscaler",
};

/// The label that ties an autoscaler to its service, as on the service's other objects. Zeabur
/// also writes [`LABEL_SERVICE`], which tells that Zeabur made it.
pub const SERVICE_LABEL: &str = "app.kubernetes.io/name";

/// The autoscaler Zeabur writes for the service whose workload is `workload`.
///
/// It is named after the workload and labelled with the service. Its `updateMode` is `Off`, so
/// the recommender only writes its suggestion and nothing changes the pods.
#[must_use]
pub fn for_workload(workload: &WorkloadRef) -> VerticalPodAutoscaler {
    let mut autoscaler = VerticalPodAutoscaler::new(
        &workload.name,
        VerticalPodAutoscalerSpec {
            target_ref: TargetRef {
                api_version: Some(api_version(workload.kind).to_owned()),
                kind: workload.kind.as_str().to_owned(),
                name: workload.name.clone(),
            },
            update_policy: Some(UpdatePolicy {
                update_mode: Some(UpdateMode::Off),
            }),
        },
    );
    autoscaler.metadata.labels = Some(
        [
            (SERVICE_LABEL.to_owned(), workload.name.clone()),
            (LABEL_SERVICE.to_owned(), workload.name.clone()),
        ]
        .into(),
    );
    autoscaler
}

/// The `apiVersion` of a workload of `kind`.
const fn api_version(kind: WorkloadKind) -> &'static str {
    match kind {
        WorkloadKind::CronJob | WorkloadKind::Job => "batch/v1",
        WorkloadKind::DaemonSet | WorkloadKind::Deployment | WorkloadKind::StatefulSet => "apps/v1",
    }
}

/// The workload `autoscaler` measures; `None` for a target that is not a workload Zeabur shows.
#[must_use]
pub fn target(autoscaler: &VerticalPodAutoscaler) -> Option<WorkloadRef> {
    let target = &autoscaler.spec.target_ref;
    let kind = WorkloadKind::ALL.iter().copied().find(|kind| {
        kind.as_str() == target.kind
            && target
                .api_version
                .as_deref()
                .is_none_or(|version| version == api_version(*kind))
    })?;
    Some(WorkloadRef {
        kind,
        name: target.name.clone(),
    })
}

/// The requests the recommender suggests for one container, rounded up: CPU in whole
/// millicores (`25m`), memory in whole mebibytes (`64Mi`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// The container.
    pub container: String,
    /// The CPU request; `None` when the recommender gives none.
    pub cpu: Option<String>,
    /// The memory request; `None` when the recommender gives none.
    pub memory: Option<String>,
}

/// What the recommender suggests for each container of the workload `autoscaler` measures; empty
/// until it has measured the pods.
#[must_use]
pub fn suggestions(autoscaler: &VerticalPodAutoscaler) -> Vec<Suggestion> {
    let Some(recommendation) = autoscaler
        .status
        .as_ref()
        .and_then(|status| status.recommendation.as_ref())
    else {
        return Vec::new();
    };
    recommendation
        .container_recommendations
        .iter()
        .map(|c| Suggestion {
            container: c.container_name.clone(),
            cpu: c
                .target
                .get("cpu")
                .and_then(|q| quantity::millicores(&q.0))
                .map(|m| format!("{}m", m.max(1))),
            memory: c
                .target
                .get("memory")
                .and_then(|q| quantity::bytes(&q.0))
                .map(|b| format!("{}Mi", b.div_ceil(MEBIBYTE).max(1))),
        })
        .filter(|s| s.cpu.is_some() || s.memory.is_some())
        .collect()
}

const MEBIBYTE: u64 = 1024 * 1024;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn web() -> WorkloadRef {
        WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        }
    }

    #[test]
    fn a_service_gets_an_autoscaler_that_changes_nothing() {
        let object = serde_json::to_value(for_workload(&web())).unwrap();
        assert_eq!(
            object,
            json!({
                "apiVersion": "autoscaling.k8s.io/v1",
                "kind": "VerticalPodAutoscaler",
                "metadata": {"name": "web", "labels": {
                    "app.kubernetes.io/name": "web", "zeabur.com/service": "web"}},
                "spec": {
                    "targetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"},
                    "updatePolicy": {"updateMode": "Off"},
                },
            })
        );
        assert_eq!(target(&for_workload(&web())), Some(web()));
    }

    /// The recommender writes CPU in millicores and memory in bytes or `k`; the suggestion rounds
    /// both up to what a person types.
    #[test]
    fn a_suggestion_rounds_up_to_millicores_and_mebibytes() {
        let autoscaler: VerticalPodAutoscaler = serde_json::from_value(json!({
            "apiVersion": "autoscaling.k8s.io/v1", "kind": "VerticalPodAutoscaler",
            "metadata": {"name": "web"},
            "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"},
                     "updatePolicy": {"updateMode": "Recreate"}, "recommenders": []},
            "status": {"recommendation": {"containerRecommendations": [
                {"containerName": "app", "target": {"cpu": "15m", "memory": "262144k"},
                 "lowerBound": {"cpu": "10m"}, "upperBound": {"cpu": "1"}},
                {"containerName": "proxy", "target": {"cpu": "0.0004", "memory": "1"}},
                {"containerName": "idle", "target": {}},
            ]}},
        }))
        .unwrap();
        assert_eq!(
            suggestions(&autoscaler),
            [
                Suggestion {
                    container: "app".to_owned(),
                    cpu: Some("15m".to_owned()),
                    memory: Some("250Mi".to_owned()),
                },
                Suggestion {
                    container: "proxy".to_owned(),
                    cpu: Some("1m".to_owned()),
                    memory: Some("1Mi".to_owned()),
                },
            ]
        );
    }

    #[test]
    fn an_autoscaler_not_measured_yet_suggests_nothing() {
        assert_eq!(suggestions(&for_workload(&web())), []);
    }

    #[test]
    fn a_mode_added_later_still_reads() {
        let autoscaler: VerticalPodAutoscaler = serde_json::from_value(json!({
            "apiVersion": "autoscaling.k8s.io/v1", "kind": "VerticalPodAutoscaler",
            "metadata": {"name": "web"},
            "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"},
                     "updatePolicy": {"updateMode": "Someday"}},
        }))
        .unwrap();
        assert_eq!(
            autoscaler.spec.update_policy.unwrap().update_mode,
            Some(UpdateMode::Other("Someday".to_owned()))
        );
    }

    #[test]
    fn a_target_without_an_api_version_is_the_workload_of_its_kind() {
        let autoscaler: VerticalPodAutoscaler = serde_json::from_value(json!({
            "apiVersion": "autoscaling.k8s.io/v1", "kind": "VerticalPodAutoscaler",
            "metadata": {"name": "web"},
            "spec": {"targetRef": {"kind": "Deployment", "name": "web"}},
        }))
        .unwrap();
        assert_eq!(target(&autoscaler), Some(web()));
    }

    #[test]
    fn a_target_that_is_not_a_workload_is_none() {
        let mut autoscaler = for_workload(&web());
        autoscaler.spec.target_ref.api_version = Some("argoproj.io/v1alpha1".to_owned());
        autoscaler.spec.target_ref.kind = "Rollout".to_owned();
        assert_eq!(target(&autoscaler), None);
    }
}
