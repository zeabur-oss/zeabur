//! The project document's owners on a real cluster, read as the person: a K8up `Schedule` that
//! owns a `Backup` that owns a Job comes back as two owners and a Job with its owner references,
//! and a `Prune` the person may not read comes back without readiness, its Job still listed.
//!
//! The bare profile has no K8up, so stand-ins for its CRDs are made and deleted with the sandbox.

use std::time::Duration;

use axum::http::StatusCode;
use kube::api::{Api, DynamicObject, PostParams};
use kube::core::GroupVersionKind;
use kube::discovery::ApiResource;
use serde_json::{Value, json};
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_test_support::sandbox::{Sandbox, create};
use zeabur_test_support::wait::until;

use crate::common::{app, send};
use crate::waits::served;

const GROUP: &str = "k8up.io";

fn api(group: &str, kind: &str) -> ApiResource {
    ApiResource::from_gvk(&GroupVersionKind::gvk(group, "v1", kind))
}

/// Makes a stand-in CRD for K8up's `kind` when the cluster does not serve it.
async fn k8up_kind(sandbox: &Sandbox, kind: &str) {
    let admin = sandbox.admin().clone();
    let plural = format!("{}s", kind.to_lowercase());
    if admin
        .list_api_group_resources(&format!("{GROUP}/v1"))
        .await
        .is_ok_and(|list| list.resources.iter().any(|r| r.name == plural))
    {
        return;
    }
    let name = format!("{plural}.{GROUP}");
    let crds = Api::<DynamicObject>::all_with(
        admin.clone(),
        &ApiResource::from_gvk(&GroupVersionKind::gvk(
            "apiextensions.k8s.io",
            "v1",
            "CustomResourceDefinition",
        )),
    );
    let crd: DynamicObject = serde_json::from_value(json!({
        "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
        "metadata": {"name": name},
        "spec": {"group": GROUP, "scope": "Namespaced",
                 "names": {"plural": plural, "singular": kind.to_lowercase(), "kind": kind},
                 "versions": [{"name": "v1", "served": true, "storage": true,
                               "schema": {"openAPIV3Schema": {"type": "object",
                                   "x-kubernetes-preserve-unknown-fields": true}}}]}
    }))
    .unwrap();
    if crds.create(&PostParams::default(), &crd).await.is_ok() {
        sandbox.delete_crd(&name);
    }
    served(&admin, GROUP, &plural).await;
}

fn owned_by(kind: &str, object: &DynamicObject) -> Value {
    json!([{"apiVersion": "k8up.io/v1", "kind": kind,
            "name": object.metadata.name, "uid": object.metadata.uid,
            "controller": true, "blockOwnerDeletion": true}])
}

async fn k8up(sandbox: &Sandbox, kind: &str, name: &str, owner: Option<Value>) -> DynamicObject {
    let objects = Api::<DynamicObject>::namespaced_with(
        sandbox.admin().clone(),
        sandbox.namespace(),
        &api(GROUP, kind),
    );
    let object = serde_json::from_value(json!({
        "apiVersion": "k8up.io/v1", "kind": kind,
        "metadata": {"name": name, "ownerReferences": owner}, "spec": {}
    }))
    .unwrap();
    objects
        .create(&PostParams::default(), &object)
        .await
        .unwrap()
}

/// A Job that never starts a pod, controlled by `owner`.
async fn job(sandbox: &Sandbox, name: &str, owner: Value) {
    create(
        &sandbox.admin_api::<Job>(),
        json!({"metadata": {"name": name, "ownerReferences": owner},
               "spec": {"suspend": true, "template": {"spec": {"restartPolicy": "Never",
                   "containers": [{"name": "run", "image": "busybox:1.37"}]}}}}),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn owners_come_back_up_to_the_root_and_an_unreadable_one_without_readiness() {
    let sandbox = Sandbox::new(
        "zeabur-owners",
        json!([
            {"apiGroups": ["", "apps", "batch", "networking.k8s.io", "events.k8s.io"],
             "resources": ["*"], "verbs": ["get", "list"]},
            {"apiGroups": [GROUP], "resources": ["schedules", "backups"],
             "verbs": ["get", "list"]}
        ]),
    )
    .await;
    for kind in ["Schedule", "Backup", "Prune"] {
        k8up_kind(&sandbox, kind).await;
    }
    let schedule = k8up(&sandbox, "Schedule", "nightly", None).await;
    let backup = k8up(
        &sandbox,
        "Backup",
        "nightly-1",
        Some(owned_by("Schedule", &schedule)),
    )
    .await;
    let prune = k8up(
        &sandbox,
        "Prune",
        "nightly-prune",
        Some(owned_by("Schedule", &schedule)),
    )
    .await;
    job(&sandbox, "nightly-1-backup", owned_by("Backup", &backup)).await;
    job(&sandbox, "nightly-prune-job", owned_by("Prune", &prune)).await;

    let app = app(sandbox.user());
    let ns = sandbox.namespace();
    let (status, project) = send(&app, "GET", &format!("/api/v1/projects/{ns}"), None).await;
    assert_eq!(status, StatusCode::OK, "{project}");

    let owners = project["owners"].as_array().unwrap();
    let owner = |kind: &str| {
        owners
            .iter()
            .find(|o| o["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind} in {owners:?}"))
    };
    let mut kinds: Vec<&str> = owners.iter().filter_map(|o| o["kind"].as_str()).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["Backup", "Prune", "Schedule"]);
    assert_eq!(
        owner("Schedule")["id"],
        format!("projects/{ns}/objects/k8up.io/v1/schedules/nightly")
    );
    assert_eq!(owner("Schedule")["readiness"]["status"], "current");
    assert_eq!(
        owner("Backup")["metadata"]["ownerReferences"][0]["name"],
        "nightly"
    );
    assert_eq!(owner("Backup")["readiness"]["status"], "current");
    assert!(owner("Prune").get("readiness").is_none(), "{owners:?}");
    assert_eq!(owner("Prune")["metadata"]["name"], "nightly-prune");

    let services = project["services"].as_array().unwrap();
    let service = |name: &str| {
        services
            .iter()
            .find(|s| s["name"] == name)
            .unwrap_or_else(|| panic!("no {name} in {services:?}"))
    };
    assert_eq!(
        service("nightly-1-backup")["ownerReferences"][0]["kind"],
        "Backup"
    );
    assert_eq!(
        service("nightly-prune-job")["ownerReferences"][0]["kind"],
        "Prune"
    );
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn completed_folder_restore_reads_the_job_log_as_the_person() {
    let sandbox = Sandbox::new("zeabur-restore", json!([
        {"apiGroups":["","apps","batch",GROUP],
         "resources":["pods","pods/log","jobs","persistentvolumeclaims","statefulsets","restores","snapshots","schedules"],
         "verbs":["get","list"]}
    ])).await;
    k8up_kind(&sandbox, "Restore").await;
    let ns = sandbox.namespace();
    let objects =
        Api::<DynamicObject>::namespaced_with(sandbox.admin().clone(), ns, &api(GROUP, "Restore"));
    let restore = objects
        .create(
            &PostParams::default(),
            &serde_json::from_value(json!({
                "apiVersion":"k8up.io/v1","kind":"Restore",
                "metadata":{"name":"copy","labels":{"zeabur.com/backup-volume":"data"}},
                "spec":{"snapshot":"aaaaaaaa","restoreMethod":{"folder":{"claimName":"new"}}},
                "status":{"conditions":[{"type":"Completed","status":"True","reason":"Succeeded",
                    "message":"done","lastTransitionTime":"2026-10-25T04:01:00Z"}]}
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    create(
        &sandbox.admin_api::<Job>(),
        json!({
            "metadata":{"name":"restore-copy","ownerReferences":owned_by("Restore",&restore)},
            "spec":{"template":{"spec":{"restartPolicy":"OnFailure","containers":[{
                "name":"restore","image":"busybox:1.37",
                "command":["echo","Summary: Restored 2 files/dirs (312 B) in 0:01"]
            }]}}}
        }),
    )
    .await;
    let app = app(sandbox.user());
    let path = format!("/api/v1/projects/{ns}/volumes/data/restores");
    until(
        "restic summary in the finished pod",
        Duration::from_mins(2),
        async || {
            let (status, body) = send(&app, "GET", &path, None).await;
            if status == StatusCode::OK && body["restores"][0]["outcome"] == "succeeded" {
                Ok(())
            } else {
                Err(format!("{status} {body}"))
            }
        },
    )
    .await;
}
