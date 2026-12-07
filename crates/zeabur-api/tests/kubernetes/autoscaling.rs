//! A `HorizontalPodAutoscaler` and a `PodDisruptionBudget` on a real cluster, read as the person:
//! both belong to the Deployment they name or select, and a kind the person may not list is
//! reported in `unreadable` while the other kinds are still read.

use zeabur_api::projects::snapshot;
use zeabur_kube::Cluster as _;
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use zeabur_kube::k8s_openapi::api::policy::v1::PodDisruptionBudget;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::{Ownership, WorkloadKind, WorkloadRef};
use zeabur_test_support::sandbox::{Sandbox, create};

async fn prepare(sandbox: &Sandbox) {
    create(
        &sandbox.admin_api::<Deployment>(),
        serde_json::json!({
            "metadata": {"name": "web"},
            "spec": {"replicas": 0,
                     "selector": {"matchLabels": {"app": "web"}},
                     "template": {"metadata": {"labels": {"app": "web"}},
                         "spec": {"containers": [{"name": "run", "image": "busybox:1.37"}]}}}
        }),
    )
    .await;
    create(
        &sandbox.admin_api::<HorizontalPodAutoscaler>(),
        serde_json::json!({
            "metadata": {"name": "web-scale"},
            "spec": {"scaleTargetRef": {"apiVersion": "apps/v1", "kind": "Deployment",
                                        "name": "web"},
                     "minReplicas": 1, "maxReplicas": 3}
        }),
    )
    .await;
    create(
        &sandbox.admin_api::<PodDisruptionBudget>(),
        serde_json::json!({
            "metadata": {"name": "web-budget"},
            "spec": {"minAvailable": 1, "selector": {"matchLabels": {"app": "web"}}}
        }),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn an_autoscaler_and_a_budget_belong_to_the_deployment_they_name() {
    let sandbox = Sandbox::new(
        "zeabur-hpa-pdb",
        serde_json::json!([
            {"apiGroups": ["", "apps", "batch", "networking.k8s.io", "gateway.networking.k8s.io",
                           "autoscaling", "policy"],
             "resources": ["*"], "verbs": ["get", "list"]}
        ]),
    )
    .await;
    prepare(&sandbox).await;

    let objects = sandbox
        .user()
        .namespace_objects(sandbox.namespace())
        .await
        .unwrap();
    let (snapshot, unreadable) = snapshot(objects, Timestamp::now());
    assert!(unreadable.is_empty(), "{unreadable:?}");

    let attribution = zeabur_graph::attribution(&snapshot);
    let web = vec![WorkloadRef {
        kind: WorkloadKind::Deployment,
        name: "web".to_owned(),
    }];
    let autoscaler = attribution
        .of::<HorizontalPodAutoscaler>("web-scale")
        .expect("the autoscaler is attributed");
    assert_eq!(autoscaler.ownership, Ownership::Owned);
    assert_eq!(autoscaler.owners, web);
    let budget = attribution
        .of::<PodDisruptionBudget>("web-budget")
        .expect("the budget is attributed");
    assert_eq!(budget.ownership, Ownership::Owned);
    assert_eq!(budget.owners, web);
    assert_eq!(snapshot.others.len(), 0);
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn a_kind_the_person_cannot_list_is_unreadable_and_the_rest_is_read() {
    let sandbox = Sandbox::new(
        "zeabur-hpa-refused",
        serde_json::json!([
            {"apiGroups": ["", "apps", "batch", "networking.k8s.io", "gateway.networking.k8s.io",
                           "autoscaling"],
             "resources": ["*"], "verbs": ["get", "list"]}
        ]),
    )
    .await;
    prepare(&sandbox).await;

    let objects = sandbox
        .user()
        .namespace_objects(sandbox.namespace())
        .await
        .unwrap();
    let (snapshot, unreadable) = snapshot(objects, Timestamp::now());
    let refused: Vec<String> = unreadable
        .iter()
        .map(zeabur_core::problem::Status::resource)
        .collect();
    assert_eq!(refused, ["poddisruptionbudgets.policy"]);
    assert_eq!(snapshot.horizontal_pod_autoscalers.len(), 1);
    assert_eq!(snapshot.pod_disruption_budgets.len(), 0);
    assert_eq!(snapshot.deployments.len(), 1);
}
