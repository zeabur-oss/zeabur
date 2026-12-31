//! Deleting a service on a real cluster while a controller writes its status, as during a rollout.

use std::time::Duration;

use axum::http::StatusCode;
use kube::api::{Api, DeleteParams};
use serde_json::{Value, json};
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::core::v1::Service;
use zeabur_test_support::sandbox::{Sandbox, create};
use zeabur_test_support::wait::until;

use crate::common::{app, apply_body, send};
use crate::waits::write_status;

/// Deploys `web` with no pods, so that only the test and the Deployment's own controller write it.
async fn deploy(deployments: &Api<Deployment>) {
    create(
        deployments,
        json!({
            "metadata": {"name": "web"},
            "spec": {"replicas": 0, "selector": {"matchLabels": {"app": "web"}},
                "template": {"metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{"name": "web", "image": "busybox:1.37"}]}}}
        }),
    )
    .await;
}

/// Given a reviewed deletion of a service, when its status is written, then the apply deletes the
/// service. A service made again under its name since the review stays.
#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn a_service_is_deleted_during_its_rollout_but_not_one_made_again() {
    let sandbox = Sandbox::new(
        "zeabur-delete-service",
        json!([
            {"apiGroups": ["*"], "resources": ["*"], "verbs": ["get", "list"]},
            {"apiGroups": ["", "apps"], "resources": ["services", "deployments"],
             "verbs": ["delete"]}
        ]),
    )
    .await;
    let ns = sandbox.namespace().to_owned();
    let deployments = Api::<Deployment>::namespaced(sandbox.admin().clone(), &ns);
    let services = Api::<Service>::namespaced(sandbox.admin().clone(), &ns);
    let app = app(sandbox.user());
    let project = format!("/api/v1/projects/{ns}");
    let changes = json!([{"op": "delete", "name": "web", "owned": true,
        "with": [{"kind": "Service", "name": "web"}],
        "resource": {"group": "apps", "version": "v1", "resource": "deployments"}}]);
    let plan = async || -> Value {
        let request = json!({"changes": changes});
        let (status, planned) =
            send(&app, "POST", &format!("{project}/plan"), Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        apply_body(&changes, &planned)
    };
    let apply = async |reviewed: &Value| {
        send(&app, "POST", &format!("{project}/apply"), Some(reviewed)).await
    };
    deploy(&deployments).await;
    create(
        &services,
        json!({"metadata": {"name": "web"},
            "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}}),
    )
    .await;

    let reviewed = plan().await;
    deployments
        .delete("web", &DeleteParams::default())
        .await
        .unwrap();
    until(
        "the first Deployment to go",
        Duration::from_secs(30),
        async || match deployments.get_opt("web").await.unwrap() {
            None => Ok(()),
            Some(found) => Err(format!("{:?}", found.metadata)),
        },
    )
    .await;
    deploy(&deployments).await;
    let (status, problem) = apply(&reviewed).await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    assert!(deployments.get_opt("web").await.unwrap().is_some());

    let reviewed = plan().await;
    write_status(&deployments, "web").await;
    let (status, applied) = apply(&reviewed).await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    assert!(deployments.get_opt("web").await.unwrap().is_none());
    assert!(services.get_opt("web").await.unwrap().is_none());
}
