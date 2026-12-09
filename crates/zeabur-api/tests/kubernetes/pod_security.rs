//! Pod Security warnings on a real cluster: in a namespace with the labels a new project gets
//! (enforce `baseline`, warn `restricted`), the plan's dry run returns kube-apiserver's warning
//! for a workload that breaks `restricted`, on a create and on an update, and none for one that
//! meets it.

use axum::Router;
use axum::http::StatusCode;
use kube::api::{Api, Patch, PatchParams};
use serde_json::{Value, json};
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
use zeabur_model::PodSecurityLevel;
use zeabur_test_support::sandbox::{Sandbox, create};

use crate::common::{app, send};

const VIOLATES: &str = "would violate PodSecurity \"restricted:latest\"";

fn rules() -> Value {
    json!([
        {"apiGroups": ["apps"], "resources": ["deployments"],
         "verbs": ["get", "list", "create", "patch"]},
        {"apiGroups": [""], "resources": ["pods"], "verbs": ["create"]},
        {"apiGroups": ["", "apps", "batch", "events.k8s.io"], "resources": ["*"],
         "verbs": ["get", "list"]}
    ])
}

fn deployment(name: &str, container: &Value) -> Value {
    json!({
        "apiVersion": "apps/v1", "kind": "Deployment",
        "metadata": {"name": name},
        "spec": {"replicas": 0, "selector": {"matchLabels": {"app": name}},
                 "template": {"metadata": {"labels": {"app": name}},
                              "spec": {"containers": [container]}}}
    })
}

/// The warnings of the plan's `kind`/`name`, from a `200` plan of `changes`.
async fn warnings(app: &Router, ns: &str, changes: Value, name: &str) -> Vec<String> {
    let (status, planned) = send(
        app,
        "POST",
        &format!("/api/v1/projects/{ns}/plan"),
        Some(&json!({"changes": changes})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{planned}");
    let object = planned["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["target"]["kind"] == "Deployment" && o["target"]["name"] == name)
        .unwrap_or_else(|| panic!("no Deployment {name} in {planned}"));
    serde_json::from_value(object["warnings"].clone()).unwrap_or_default()
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn a_workload_that_breaks_restricted_is_planned_with_the_servers_warning() {
    let sandbox = Sandbox::new("zeabur-pod-security", rules()).await;
    let ns = sandbox.namespace().to_owned();
    let made = zeabur_plan::project_namespace(
        &zeabur_plan::Conventions::ZEABUR,
        &ns,
        None,
        PodSecurityLevel::Baseline,
    );
    let labels = &made["metadata"]["labels"];
    assert_eq!(labels[PodSecurityLevel::ENFORCE], "baseline");
    Api::<Namespace>::all(sandbox.admin().clone())
        .patch(
            &ns,
            &PatchParams::default(),
            &Patch::Merge(json!({"metadata": {"labels": labels}})),
        )
        .await
        .unwrap();
    let app = app(sandbox.user());

    // A create: an image with no security settings breaks restricted, and baseline admits it.
    let plain = deployment("plain", &json!({"name": "app", "image": "busybox:1.37"}));
    // JSON is YAML.
    let created = warnings(
        &app,
        &ns,
        json!([{"op": "create", "yaml": plain.to_string()}]),
        "plain",
    )
    .await;
    assert!(
        created
            .iter()
            .any(|w| w.contains(VIOLATES) && w.contains("runAsNonRoot != true")),
        "{created:?}"
    );

    // An update: Strict writes the level's settings, so only what it leaves, user 0, is warned
    // about; without user 0 there is no Pod Security warning.
    create(
        &sandbox.admin_api::<Deployment>(),
        deployment(
            "root",
            &json!({"name": "app", "image": "busybox:1.37", "securityContext": {"runAsUser": 0}}),
        ),
    )
    .await;
    create(&sandbox.admin_api::<Deployment>(), plain).await;
    let strict = |name: &str| {
        json!([{"op": "securityProfile", "workload": {"kind": "Deployment", "name": name},
                "profile": "restricted"}])
    };
    let root = warnings(&app, &ns, strict("root"), "root").await;
    assert!(
        root.iter()
            .any(|w| w.contains(VIOLATES) && w.contains("runAsUser=0")),
        "{root:?}"
    );
    assert!(
        !root.iter().any(|w| w.contains("runAsNonRoot != true")),
        "{root:?}"
    );
    let met = warnings(&app, &ns, strict("plain"), "plain").await;
    assert!(!met.iter().any(|w| w.contains("PodSecurity")), "{met:?}");
}
