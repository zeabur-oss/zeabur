//! Waits that more than one file needs.

use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use kube::Client;
use serde_json::Value;
use zeabur_test_support::wait::until;

use crate::common::send;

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
