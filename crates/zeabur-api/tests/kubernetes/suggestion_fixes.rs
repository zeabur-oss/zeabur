//! The fixes of a project's suggestions against a real kube-apiserver: a plan of a fix with
//! values is accepted for every kind of workload, and what the server says to change elsewhere
//! is what a plan cannot change.

use axum::Router;
use axum::http::StatusCode;
use serde_json::{Value, json};
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use zeabur_kube::k8s_openapi::api::core::v1::Service;
use zeabur_model::WorkloadKind;
use zeabur_test_support::sandbox::{Sandbox, create};

use crate::common::{app, send};

/// A workload whose pods never start: no node has the label.
async fn workload(sandbox: &Sandbox, kind: WorkloadKind, name: &str, labels: Value) {
    let meta = json!({"name": name, "labels": labels});
    let pods = |restart: &str| {
        json!({"metadata": {"labels": {"app": name}},
            "spec": {"restartPolicy": restart, "nodeSelector": {"zeabur.test/none": "true"},
                "containers": [{"name": "app", "image": "busybox:1.37"}]}})
    };
    let served = json!({"selector": {"matchLabels": {"app": name}}, "template": pods("Always")});
    let run = json!({"template": pods("Never")});
    match kind {
        WorkloadKind::CronJob => {
            let spec = json!({"schedule": "0 0 1 1 *", "jobTemplate": {"spec": run}});
            create(
                &sandbox.admin_api::<CronJob>(),
                json!({"metadata": meta, "spec": spec}),
            )
            .await;
        }
        WorkloadKind::DaemonSet => {
            create(
                &sandbox.admin_api::<DaemonSet>(),
                json!({"metadata": meta, "spec": served}),
            )
            .await;
        }
        WorkloadKind::Deployment => {
            create(
                &sandbox.admin_api::<Deployment>(),
                json!({"metadata": meta, "spec": served}),
            )
            .await;
        }
        WorkloadKind::Job => {
            create(
                &sandbox.admin_api::<Job>(),
                json!({"metadata": meta, "spec": run}),
            )
            .await;
        }
        WorkloadKind::StatefulSet => {
            create(
                &sandbox.admin_api::<StatefulSet>(),
                json!({"metadata": meta, "spec": served}),
            )
            .await;
        }
    }
    create(
        &sandbox.admin_api::<Service>(),
        json!({"metadata": {"name": name},
            "spec": {"selector": {"app": name}, "ports": [{"port": 80}]}}),
    )
    .await;
}

async fn plan(app: &Router, ns: &str, change: &Value) -> (StatusCode, Value) {
    let path = format!("/api/v1/projects/{ns}/plan");
    send(app, "POST", &path, Some(&json!({"changes": [change]}))).await
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn a_fix_with_values_is_one_that_a_plan_can_make() {
    let sandbox = Sandbox::new(
        "zeabur-fixes",
        json!([
            {"apiGroups": ["", "apps", "batch", "networking.k8s.io", "events.k8s.io"],
             "resources": ["*"], "verbs": ["get", "list"]},
            {"apiGroups": ["apps", "batch"], "resources": ["*"], "verbs": ["patch"]}
        ]),
    )
    .await;
    let ns = sandbox.namespace().to_owned();
    for kind in WorkloadKind::ALL {
        let name = kind.as_str().to_lowercase();
        workload(&sandbox, kind, &name, json!({})).await;
        let helm = json!({"app.kubernetes.io/managed-by": "Helm"});
        workload(&sandbox, kind, &format!("{name}-helm"), helm).await;
    }
    let app = app(sandbox.user());
    let (status, gaps) = send(&app, "GET", &format!("/api/v1/projects/{ns}/gaps"), None).await;
    assert_eq!(status, StatusCode::OK, "{gaps}");

    let mut elsewhere = Vec::new();
    let mut planned = Vec::new();
    for gap in gaps["items"].as_array().unwrap() {
        let fix = &gap["fix"];
        let (workload, values) = (&fix["workload"], &fix["values"]);
        let name = workload["name"].as_str().unwrap_or_default();
        match fix["type"].as_str().unwrap() {
            "setResources" => {
                let change = json!({"op": "resources", "workload": workload,
                    "container": values["container"], "requests": values["requests"],
                    "limits": values["limits"]});
                let (status, body) = plan(&app, &ns, &change).await;
                assert_eq!(status, StatusCode::OK, "{gap}: {body}");
                planned.push(format!("resources {name}"));
            }
            "addReadinessCheck" => {
                let change = json!({"op": "probe", "workload": workload,
                    "container": values["container"], "probe": "readiness",
                    "set": {"handler": "TCPSocket", "port": values["port"],
                        "periodSeconds": values["periodSeconds"]}});
                let (status, body) = plan(&app, &ns, &change).await;
                assert_eq!(status, StatusCode::OK, "{gap}: {body}");
                planned.push(format!("readiness {name}"));
            }
            "editInTool" | "recreateJob" if gap["rule"] == "resource-limits" => {
                let change = json!({"op": "resources", "workload": workload, "container": "app",
                    "requests": {"cpu": "100m", "memory": "128Mi"},
                    "limits": {"memory": "256Mi"}});
                let (status, body) = plan(&app, &ns, &change).await;
                assert!(status.is_client_error(), "{gap}: {status} {body}");
                elsewhere.push(name.to_owned());
            }
            _ => {}
        }
    }
    planned.sort();
    elsewhere.sort();
    assert_eq!(
        planned,
        [
            "readiness daemonset",
            "readiness deployment",
            "readiness statefulset",
            "resources cronjob",
            "resources daemonset",
            "resources deployment",
            "resources statefulset",
        ]
    );
    assert_eq!(
        elsewhere,
        [
            "cronjob-helm",
            "daemonset-helm",
            "deployment-helm",
            "job",
            "job-helm",
            "statefulset-helm",
        ]
    );
}
