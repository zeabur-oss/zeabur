//! Waits that more than one file needs.

use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use kube::Client;
use serde_json::{Value, json};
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

/// Plans and applies `changes` for `project`, both answered `200`; the plan that applied.
///
/// A controller can write a status between the plan and its apply. The plan is then stale and the
/// apply answers `409`, so the changes are planned again, as a person does. A rollout writes
/// several statuses in a second, so the tries go on until it is quiet.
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
