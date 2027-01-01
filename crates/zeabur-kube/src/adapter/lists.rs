//! What each list sends to kube-apiserver, seen by an HTTP service below `kube::Client`.

use std::sync::{Arc, Mutex};

use http::header::ACCEPT;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::{Pod, Secret};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, LabelSelectorRequirement};
use serde_json::json;

use crate::port::{Cluster as _, ClusterExt as _, ListRequest};
use crate::{ResourceRef, UserClient};

const METADATA: &str = " application/json;as=PartialObjectMetadataList;g=meta.k8s.io;v=v1";
const TABLE: &str = " application/json;as=Table;v=v1;g=meta.k8s.io";

/// The requests a server got, each as its path and query, decoded, and its `Accept` header.
type Seen = Arc<Mutex<Vec<String>>>;

/// A server whose lists have a second page when the request has a limit, and that refuses or does
/// not serve the kinds of two groups.
fn server() -> (UserClient, Seen) {
    let seen = Seen::default();
    let log = Arc::clone(&seen);
    let service = tower::service_fn(move |request: http::Request<kube::client::Body>| {
        let uri = request.uri().to_string();
        let accept = request.headers().get(ACCEPT);
        let accept = accept.map_or("", |v| v.to_str().unwrap()).to_owned();
        let (status, body) = if uri.contains("refused.example.com") {
            (
                403,
                json!({"kind": "Status", "code": 403, "reason": "Forbidden"}),
            )
        } else if uri.contains("gone.example.com") {
            (
                404,
                json!({"kind": "Status", "code": 404, "reason": "NotFound"}),
            )
        } else if accept.contains("as=Table") {
            (200, json!({"columnDefinitions": [], "rows": []}))
        } else {
            let more = uri.contains("limit=") && !uri.contains("continue=");
            let (name, next) = if more { ("a", "2") } else { ("b", "") };
            let item = json!({"metadata": {"name": name, "namespace": "shop"}});
            (
                200,
                json!({"metadata": {"continue": next}, "items": [item]}),
            )
        };
        let query = request.uri().query().unwrap_or_default().as_bytes();
        let pairs = form_urlencoded::parse(query).filter(|(key, _)| !key.is_empty());
        let query: Vec<_> = pairs.map(|(key, value)| format!("{key}={value}")).collect();
        let sent = format!("{}?{} {accept}", request.uri().path(), query.join("&"));
        log.lock().unwrap().push(sent.trim_end().to_owned());
        let body = kube::client::Body::from(body.to_string().into_bytes());
        let answer = http::Response::builder().status(status).body(body);
        std::future::ready(Ok::<_, std::io::Error>(answer.unwrap()))
    });
    let client = UserClient {
        client: kube::Client::new(service, "default"),
        name: None,
        deadline: crate::DEADLINE,
    };
    (client, seen)
}

/// What `read` sent since the last look.
fn sent(seen: &Seen) -> Vec<String> {
    std::mem::take(&mut *seen.lock().unwrap())
}

#[tokio::test]
async fn whole_objects_are_asked_for_with_their_selectors_and_no_accept_header() {
    let (client, seen) = server();
    client.list::<Pod>(Some("shop")).await.unwrap();
    assert_eq!(sent(&seen), ["/api/v1/namespaces/shop/pods?"]);

    let selector = LabelSelector {
        match_labels: Some([("app".to_owned(), "web".to_owned())].into()),
        match_expressions: Some(vec![LabelSelectorRequirement {
            key: "tier".to_owned(),
            operator: "In".to_owned(),
            values: Some(vec!["a".to_owned(), "b".to_owned()]),
        }]),
    };
    let selected = client.list_selected::<Deployment>(None, &selector);
    selected.await.unwrap();
    assert_eq!(
        sent(&seen),
        ["/apis/apps/v1/deployments?labelSelector=app=web,tier in (a,b)"]
    );

    let pods = ResourceRef::of::<Pod>();
    let request = ListRequest::new(&pods, Some("shop")).fields("reason=Failed,type!=Normal");
    client.list_page(&request).await.unwrap();
    assert_eq!(
        sent(&seen),
        ["/api/v1/namespaces/shop/pods?fieldSelector=reason=Failed,type!=Normal"]
    );
}

#[tokio::test]
async fn metadata_is_asked_for_as_a_partial_object_metadata_list() {
    let (client, seen) = server();
    let secrets = ResourceRef::of::<Secret>();
    let path = "/api/v1/namespaces/shop/secrets";
    let namespace = Some("shop");

    let labelled = client.list_labelled(&secrets, namespace, "owner", "helm");
    labelled.await.unwrap();
    let query = "labelSelector=owner=helm";
    assert_eq!(sent(&seen), [format!("{path}?{query}{METADATA}")]);

    let named = client.named_metadata(&secrets, namespace, "key");
    named.await.unwrap();
    let query = "fieldSelector=metadata.name=key";
    assert_eq!(sent(&seen), [format!("{path}?{query}{METADATA}")]);

    client.list_served_metadata(&secrets, "shop").await.unwrap();
    let query = "resourceVersion=0&resourceVersionMatch=NotOlderThan";
    assert_eq!(sent(&seen), [format!("{path}?{query}{METADATA}")]);

    let listed = client.list_metadata(&secrets, namespace).await.unwrap();
    let names: Vec<_> = listed.unwrap().into_iter().map(|m| m.name).collect();
    assert_eq!(names, [Some("a".to_owned()), Some("b".to_owned())]);
    assert_eq!(
        sent(&seen),
        [
            format!("{path}?limit=500{METADATA}"),
            format!("{path}?limit=500&continue=2{METADATA}"),
        ]
    );
}

#[tokio::test]
async fn a_table_is_asked_for_with_the_metadata_of_its_objects() {
    let (client, seen) = server();
    let widgets = ResourceRef::new("example.com", "v1", "widgets", "Widget");
    client.list_table(&widgets, None).await.unwrap().unwrap();
    assert_eq!(
        sent(&seen),
        [format!(
            "/apis/example.com/v1/widgets?includeObject=Metadata{TABLE}"
        )]
    );

    client.namespace_objects("shop").await.unwrap();
    let secrets = format!("/api/v1/namespaces/shop/secrets?includeObject=Metadata{TABLE}");
    let sets = format!("/apis/apps/v1/namespaces/shop/replicasets?{METADATA}");
    let sent = sent(&seen);
    assert!(sent.contains(&secrets) && sent.contains(&sets), "{sent:?}");
}

#[tokio::test]
async fn a_list_in_pages_keeps_its_selector_and_stops_at_the_limit() {
    let (client, seen) = server();
    let first = "/api/v1/pods?fieldSelector=status.phase!=Succeeded,status.phase!=Failed&limit=500";
    let read = client.cluster_pods(10).await.unwrap();
    assert!(!read.truncated);
    assert_eq!(
        sent(&seen),
        [first.to_owned(), format!("{first}&continue=2")]
    );

    let read = client.cluster_pods(1).await.unwrap();
    assert!(read.truncated);
    assert_eq!(sent(&seen), [first]);
}

#[tokio::test]
async fn only_a_refusal_asks_discovery_whether_the_api_is_installed() {
    let (client, seen) = server();
    let gone = ResourceRef::new("gone.example.com", "v1", "widgets", "Widget");
    assert_eq!(client.list_objects(&gone, None).await, Ok(None));
    assert_eq!(sent(&seen), ["/apis/gone.example.com/v1/widgets?"]);

    let refused = ResourceRef::new("refused.example.com", "v1", "widgets", "Widget");
    let error = client.list_objects(&refused, None).await.unwrap_err();
    assert_eq!(error.code(), Some(403));
    assert_eq!(
        sent(&seen),
        [
            "/apis/refused.example.com/v1/widgets?",
            "/apis/refused.example.com/v1?",
        ]
    );
}
