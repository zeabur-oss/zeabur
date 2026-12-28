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
    app_at(cluster, zeabur_kube::k8s_openapi::jiff::Timestamp::now)
}

pub(crate) fn app_at<C: Cluster + Clone + 'static>(
    cluster: &C,
    clock: fn() -> zeabur_kube::k8s_openapi::jiff::Timestamp,
) -> Router {
    zeabur_api::router_with(
        Arc::new(SingleCluster(Arc::new(cluster.clone()))),
        zeabur_api::Options {
            clock,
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

/// All callers reach the barrier before any of them sends the reviewed write.
pub(crate) async fn apply_together(
    app: &Router,
    uri: &str,
    body: &Value,
    callers: usize,
) -> Vec<(StatusCode, Value)> {
    let barrier = Arc::new(tokio::sync::Barrier::new(callers));
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..callers {
        let (app, uri, body) = (app.clone(), uri.to_owned(), body.clone());
        let barrier = Arc::clone(&barrier);
        tasks.spawn(async move {
            barrier.wait().await;
            send(&app, "POST", &uri, Some(&body)).await
        });
    }
    tasks.join_all().await
}

/// One write succeeds. All other callers see a stale plan.
pub(crate) fn winner(answers: Vec<(StatusCode, Value)>) -> Value {
    let mut won = None;
    for (status, answer) in answers {
        if status == StatusCode::OK {
            assert!(won.replace(answer).is_none(), "a second write succeeded");
        } else {
            assert_eq!(status, StatusCode::CONFLICT, "{answer}");
        }
    }
    won.expect("no write succeeded")
}
