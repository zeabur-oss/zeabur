//! A database on a real cluster, as the person: a CloudNativePG `Cluster` lists every pod and
//! volume claim whose owner references lead to it, labelled or not, and not a pod that only
//! carries its label. Restarting it sets the restart annotation on the `Cluster`; deleting it
//! takes what it owns, through the garbage collector, and what Zeabur made for it.

use std::time::Duration;

use axum::http::StatusCode;
use kube::api::{DynamicObject, PostParams};
use serde_json::{Value, json};
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, Pod, Secret};
use zeabur_test_support::sandbox::{Sandbox, create};
use zeabur_test_support::wait::until;

use crate::cnpg::{self, GROUP};
use crate::common::{app, app_at, plan_and_apply, send};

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

/// A CloudNativePG `Cluster` named `db`, made as the admin.
async fn database(sandbox: &Sandbox) -> DynamicObject {
    let cluster: DynamicObject = serde_json::from_value(json!({
        "apiVersion": format!("{GROUP}/v1"), "kind": "Cluster",
        "metadata": {"name": "db"},
        "spec": {"instances": 1, "storage": {"size": "1Gi"}}
    }))
    .unwrap();
    cnpg::objects(sandbox, "Cluster")
        .create(&PostParams::default(), &cluster)
        .await
        .unwrap()
}

/// Plans and applies `changes` as the person, until RBAC follows the sandbox's Role.
async fn applied(app: &axum::Router, sandbox: &Sandbox, changes: &Value) -> Value {
    until("the Role to count", Duration::from_secs(30), async || {
        let (status, body) = plan_and_apply(app, sandbox.namespace(), changes.clone()).await;
        if status == StatusCode::OK {
            Ok(body)
        } else {
            Err(format!("{status}: {body}"))
        }
    })
    .await
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn restarting_a_cloudnative_pg_database_sets_the_restart_annotation_on_its_cluster() {
    let sandbox = Sandbox::new(
        "zeabur-db-restart",
        json!([
            {"apiGroups": ["", "apps", "batch"], "resources": ["*"], "verbs": ["get", "list"]},
            {"apiGroups": [GROUP], "resources": ["clusters"], "verbs": ["get", "list", "patch"]}
        ]),
    )
    .await;
    cnpg::stand_ins(&sandbox, &["Cluster"]).await;
    database(&sandbox).await;
    let restart = json!([{"op": "restartRoot", "name": "db",
        "resource": {"group": GROUP, "version": "v1", "resource": "clusters"}}]);
    let restarted_at = || async {
        cnpg::objects(&sandbox, "Cluster")
            .get("db")
            .await
            .unwrap()
            .metadata
            .annotations
            .unwrap_or_default()
            .get("kubectl.kubernetes.io/restartedAt")
            .cloned()
    };

    assert_eq!(restarted_at().await, None);
    let first = app_at(sandbox.user(), || "2026-10-26T09:00:00Z".parse().unwrap());
    applied(&first, &sandbox, &restart).await;
    assert_eq!(
        restarted_at().await.as_deref(),
        Some("2026-10-26T09:00:00Z")
    );
    let second = app_at(sandbox.user(), || "2026-10-26T09:00:01Z".parse().unwrap());
    applied(&second, &sandbox, &restart).await;
    assert_eq!(
        restarted_at().await.as_deref(),
        Some("2026-10-26T09:00:01Z")
    );
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn deleting_a_cloudnative_pg_database_takes_what_it_owns_and_what_zeabur_made_for_it() {
    let sandbox = Sandbox::new(
        "zeabur-db-delete",
        json!([
            {"apiGroups": ["", "apps", "batch"], "resources": ["*"], "verbs": ["get", "list"]},
            {"apiGroups": [""], "resources": ["secrets"], "verbs": ["delete"]},
            {"apiGroups": [GROUP], "resources": ["clusters", "scheduledbackups"],
             "verbs": ["get", "list", "delete"]}
        ]),
    )
    .await;
    cnpg::stand_ins(&sandbox, &["Cluster", "ScheduledBackup"]).await;
    let cluster = database(&sandbox).await;
    let pods = sandbox.admin_api::<Pod>();
    create(
        &pods,
        json!({"metadata": {"name": "db-1", "ownerReferences": owned_by("Cluster", &cluster)},
               "spec": {"terminationGracePeriodSeconds": 1,
                        "containers": [{"name": "run", "image": "busybox:1.37",
                                        "command": ["sleep", "3600"]}]}}),
    )
    .await;
    let made = json!({"zeabur.com/database": "db"});
    let schedule: DynamicObject = serde_json::from_value(json!({
        "apiVersion": format!("{GROUP}/v1"), "kind": "ScheduledBackup",
        "metadata": {"name": "db-daily", "labels": made},
        "spec": {"schedule": "0 0 3 * * *", "cluster": {"name": "db"}}
    }))
    .unwrap();
    cnpg::objects(&sandbox, "ScheduledBackup")
        .create(&PostParams::default(), &schedule)
        .await
        .unwrap();
    let secrets = sandbox.admin_api::<Secret>();
    create(
        &secrets,
        json!({"metadata": {"name": "db-backups-s3", "labels": made}}),
    )
    .await;
    create(&secrets, json!({"metadata": {"name": "other"}})).await;

    let app = app(sandbox.user());
    let request = json!({"changes": [{"op": "delete", "name": "db", "owned": true,
        "resource": {"group": GROUP, "version": "v1", "resource": "clusters"}}]});
    let (status, planned) = send(
        &app,
        "POST",
        &format!("/api/v1/projects/{}/plan", sandbox.namespace()),
        Some(&request),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{planned}");
    let warnings = planned["warnings"].as_array().unwrap();
    assert!(
        warnings.contains(&json!({"type": "deletesDependents",
            "target": {"kind": "Cluster", "name": "db"},
            "dependents": [{"kind": "Pod", "name": "db-1"}]})),
        "{planned}"
    );
    let named = |object: &Value| object["name"].as_str().unwrap_or_default().to_owned();
    let owned: Vec<String> = warnings
        .iter()
        .find(|w| w["type"] == "deletesOwned")
        .map_or_else(Vec::new, |w| {
            w["objects"].as_array().unwrap().iter().map(named).collect()
        });
    assert_eq!(owned, ["db-backups-s3", "db-daily"], "{planned}");

    applied(&app, &sandbox, &request["changes"]).await;
    until(
        "the Cluster's pod to be collected",
        Duration::from_secs(120),
        async || match pods.get_opt("db-1").await.unwrap() {
            None => Ok(()),
            Some(pod) => Err(format!("{:?}", pod.metadata)),
        },
    )
    .await;
    assert!(
        cnpg::objects(&sandbox, "Cluster")
            .get_opt("db")
            .await
            .unwrap()
            .is_none()
    );
    let schedules = cnpg::objects(&sandbox, "ScheduledBackup");
    assert!(schedules.get_opt("db-daily").await.unwrap().is_none());
    assert!(secrets.get_opt("db-backups-s3").await.unwrap().is_none());
    assert!(secrets.get_opt("other").await.unwrap().is_some());
}
