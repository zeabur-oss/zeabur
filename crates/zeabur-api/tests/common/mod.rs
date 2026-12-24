//! What the API's test binaries share: the router over one cluster, one request, and plan then
//! apply.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use tower::ServiceExt as _;
use zeabur_api::access::SingleCluster;
use zeabur_api::cluster::catalog::Fixture;
use zeabur_kube::Cluster;

/// The API over `cluster`, with the default settings and the catalog fixture.
pub(crate) fn app<C: Cluster + Clone + 'static>(cluster: &C) -> Router {
    zeabur_api::router_with(
        Arc::new(SingleCluster(Arc::new(cluster.clone()))),
        zeabur_api::Options {
            catalog: Some(Arc::new(Fixture::default())),
            ..zeabur_api::Options::default()
        },
    )
}

/// Sends one request, with `body` as JSON; the status and the answer as JSON (`null` when it is
/// not JSON).
pub(crate) async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<&Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(serde_json::to_vec(b).unwrap())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The apply request a person sends for the plan `planned` of `changes`: the changes and the
/// planned writes, unchanged.
pub(crate) fn apply_body(changes: &Value, planned: &Value) -> Value {
    let writes: Vec<Value> = planned["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| {
            json!({
                "target": o["target"],
                "write": o["write"],
                "fills": o.get("fills").cloned().unwrap_or_else(|| json!([])),
                "change": o["change"],
            })
        })
        .collect();
    json!({"changes": changes, "writes": writes})
}

/// Plans `changes` for `project`, then applies the plan: the status and answer of the apply, or
/// of the plan when planning failed.
pub(crate) async fn plan_and_apply(
    app: &Router,
    project: &str,
    changes: Value,
) -> (StatusCode, Value) {
    let (status, planned) = send(
        app,
        "POST",
        &format!("/api/v1/projects/{project}/plan"),
        Some(&json!({"changes": changes})),
    )
    .await;
    if status != StatusCode::OK {
        return (status, planned);
    }
    send(
        app,
        "POST",
        &format!("/api/v1/projects/{project}/apply"),
        Some(&apply_body(&changes, &planned)),
    )
    .await
}

/// Plans and applies `changes` for `project`, both answered `200`; the plan that applied.
///
/// A controller can write a status between the plan and its apply. The plan is then stale and the
/// apply answers `409`, so the changes are planned again, as a person does.
pub(crate) async fn planned_and_applied(app: &Router, project: &str, changes: Value) -> Value {
    let mut tries = 0;
    loop {
        tries += 1;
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
        if status == StatusCode::CONFLICT && tries < 5 {
            continue;
        }
        assert_eq!(status, StatusCode::OK, "{applied}");
        return planned;
    }
}
