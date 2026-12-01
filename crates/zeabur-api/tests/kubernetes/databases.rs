//! A database's members on a real cluster, read as the person: a CloudNativePG `Cluster` lists
//! every pod and volume claim whose owner references lead to it, labelled or not, and not a pod
//! that only carries its label.

use axum::http::StatusCode;
use kube::api::{DynamicObject, PostParams};
use serde_json::{Value, json};
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, Pod};
use zeabur_test_support::sandbox::{Sandbox, create};

use crate::cnpg::{self, GROUP};
use crate::common::{app, send};

fn owned_by(kind: &str, object: &DynamicObject) -> Value {
    json!([{"apiVersion": format!("{GROUP}/v1"), "kind": kind,
            "name": object.metadata.name, "uid": object.metadata.uid,
            "controller": true, "blockOwnerDeletion": true}])
}

fn pod(name: &str, labels: &Value, owner: &Value) -> Value {
    json!({"metadata": {"name": name, "labels": labels, "ownerReferences": owner},
           "spec": {"containers": [{"name": "run", "image": "busybox:1.37",
                                    "command": ["sleep", "3600"]}]}})
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn a_cloudnative_pg_cluster_lists_every_pod_and_claim_it_owns() {
    let sandbox = Sandbox::new(
        "zeabur-db-members",
        json!([
            {"apiGroups": ["", "apps", "batch"], "resources": ["*"], "verbs": ["get", "list"]},
            {"apiGroups": [GROUP], "resources": ["clusters", "scheduledbackups", "backups"],
             "verbs": ["get", "list"]}
        ]),
    )
    .await;
    cnpg::stand_ins(&sandbox, &["Cluster", "ScheduledBackup", "Backup"]).await;
    let cluster: DynamicObject = serde_json::from_value(json!({
        "apiVersion": format!("{GROUP}/v1"), "kind": "Cluster",
        "metadata": {"name": "db"},
        "spec": {"instances": 2, "storage": {"size": "1Gi"}}
    }))
    .unwrap();
    let cluster = cnpg::objects(&sandbox, "Cluster")
        .create(&PostParams::default(), &cluster)
        .await
        .unwrap();

    let pods = sandbox.admin_api::<Pod>();
    let labelled = json!({"cnpg.io/cluster": "db"});
    create(
        &pods,
        pod("db-1", &labelled, &owned_by("Cluster", &cluster)),
    )
    .await;
    create(
        &pods,
        pod("db-2", &json!({}), &owned_by("Cluster", &cluster)),
    )
    .await;
    create(&pods, pod("stray", &labelled, &Value::Null)).await;
    let claims = sandbox.admin_api::<PersistentVolumeClaim>();
    for (name, owner) in [
        ("db-1", owned_by("Cluster", &cluster)),
        ("db-2-wal", owned_by("Cluster", &cluster)),
        ("loose", Value::Null),
    ] {
        create(
            &claims,
            json!({"metadata": {"name": name, "ownerReferences": owner},
                   "spec": {"accessModes": ["ReadWriteOnce"], "storageClassName": "none",
                            "resources": {"requests": {"storage": "1Gi"}}}}),
        )
        .await;
    }

    let app = app(sandbox.user());
    let ns = sandbox.namespace();
    let (status, answer) = send(
        &app,
        "GET",
        &format!("/api/v1/projects/{ns}/databases"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let database = answer["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["kind"] == "Cluster" && d["name"] == "db")
        .unwrap_or_else(|| panic!("no Cluster db in {answer}"));
    let names = |field: &str| -> Vec<&str> {
        database[field]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().or_else(|| v["name"].as_str()))
            .collect()
    };
    assert_eq!(names("pods"), ["db-1", "db-2"], "{database}");
    assert_eq!(names("claims"), ["db-1", "db-2-wal"], "{database}");
}
