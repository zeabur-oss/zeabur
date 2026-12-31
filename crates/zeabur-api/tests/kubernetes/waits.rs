//! Waits that more than one file needs.

use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use kube::Client;
use kube::api::{Api, Patch, PatchParams};
use serde_json::{Value, json};
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_test_support::wait::until;

use crate::common::{apply_body, send};

/// Reads `uri` as the person until `done` holds of its answer.
pub(crate) async fn answered(
    app: &Router,
    uri: &str,
    limit: Duration,
    done: impl Fn(&Value) -> bool,
) -> Value {
    until(uri, limit, async || {
        let (status, body) = send(app, "GET", uri, None).await;
        if status == StatusCode::OK && done(&body) {
            Ok(body)
        } else {
            Err(format!("{status}: {body}"))
        }
    })
    .await
}

/// Waits until discovery lists the custom resource `plural` of `group`, version `v1`.
pub(crate) async fn served(admin: &Client, group: &str, plural: &str) {
    until(
        &format!("{plural}.{group} to be served"),
        Duration::from_secs(60),
        async || {
            let served = admin
                .list_api_group_resources(&format!("{group}/v1"))
                .await
                .map_err(|error| error.to_string())?;
            let names: Vec<String> = served.resources.into_iter().map(|r| r.name).collect();
            if names.iter().any(|name| name == plural) {
                Ok(())
            } else {
                Err(format!("{names:?}"))
            }
        },
    )
    .await;
}

/// Writes the status of the Deployment `name`, as its controller does during a rollout: the object
/// gets another `resourceVersion` and keeps its `generation`.
pub(crate) async fn write_status(deployments: &Api<Deployment>, name: &str) {
    let before = deployments.get(name).await.unwrap().metadata;
    let status = json!({"status": {"conditions": [
        {"type": "e2e.zeabur.test/Seen", "status": "True"}]}});
    let after = deployments
        .patch_status(name, &PatchParams::default(), &Patch::Strategic(status))
        .await
        .unwrap()
        .metadata;
    assert_ne!(after.resource_version, before.resource_version);
    assert_eq!(after.generation, before.generation);
}

/// Plans and applies `changes` for `project`, both answered `200`; the plan that applied.
///
/// A write that names the `resourceVersion` it was planned at, such as an upgrade that takes a
/// field over, is refused with `409` when a controller wrote the status since. The changes are then
/// planned again, as a person does.
pub(crate) async fn planned_and_applied(app: &Router, project: &str, changes: Value) -> Value {
    until(
        "a plan that is not stale when it is applied",
        Duration::from_secs(60),
        async || {
            let (status, planned) = send(
                app,
                "POST",
                &format!("/api/v1/projects/{project}/plan"),
                Some(&json!({"changes": changes})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{planned}");
            let (status, applied) = send(
                app,
                "POST",
                &format!("/api/v1/projects/{project}/apply"),
                Some(&apply_body(&changes, &planned)),
            )
            .await;
            if status == StatusCode::CONFLICT {
                return Err(applied.to_string());
            }
            assert_eq!(status, StatusCode::OK, "{applied}");
            Ok(planned)
        },
    )
    .await
}
