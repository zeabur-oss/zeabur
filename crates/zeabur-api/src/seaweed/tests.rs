use zeabur_kube::{ClusterEndpoint, UserClient};

use super::*;

#[test]
fn rollout_and_every_webhook_must_cover_the_current_watch() {
    let expected = BTreeSet::from(["red".to_owned(), "blue".to_owned()]);
    let selector = json!({"namespaceSelector":{"matchExpressions":[{"key":"kubernetes.io/metadata.name","operator":"In","values":["blue","red"]}]}});
    assert!(selected(
        &json!({"webhooks":[selector,selector]}),
        &expected
    ));
    assert!(!selected(&json!({"webhooks":[selector,{}]}), &expected));
    let mut deployment = json!({"spec":{"replicas":1,"template":{"spec":{"containers":[{"args":["--watch-namespaces=red,blue"]}]}}},"status":{"observedGeneration":2,"replicas":1,"updatedReplicas":1,"availableReplicas":1}});
    assert!(deployed(&deployment, Some(2), &expected));
    assert!(!deployed(&deployment, Some(3), &expected));
    deployment["status"]["replicas"] = json!(2);
    assert!(!deployed(&deployment, Some(2), &expected));
}

#[tokio::test]
#[ignore = "requires an isolated SeaweedFS cluster and project tokens"]
async fn scoped_projects() {
    let dir = std::path::PathBuf::from(std::env::var("SEAWEED_TEST_DIR").unwrap());
    let endpoint = ClusterEndpoint::from_config(kube::Config::infer().await.unwrap());
    let client = |name: &str| UserClient::with_token_file(&endpoint, &dir.join(name)).unwrap();
    let server = client("server");
    let admin = UserClient::from_kubeconfig(None).await.unwrap();
    let mut given = Values::new();
    plan(&admin, &mut given).await.unwrap();
    assert!(
        names(&given[ID].releases[ID][WATCH])
            .unwrap()
            .contains("red")
    );
    let blue = client("blue");
    let green = client("green");
    let writes = store_writes();
    assert!(
        ensure(Some(&server), &blue, "unrelated", &writes)
            .await
            .is_err()
    );
    let (a, b) = tokio::join!(
        ensure(Some(&server), &blue, "blue", &writes),
        ensure(Some(&server), &green, "green", &writes)
    );
    a.unwrap();
    b.unwrap();
    let before = config(&server).await.unwrap().unwrap();
    ensure(Some(&server), &blue, "blue", &writes).await.unwrap();
    let after = config(&server).await.unwrap().unwrap();
    assert_eq!(
        before.metadata.resource_version,
        after.metadata.resource_version
    );
    assert_eq!(
        after.data["spec"]["values"][WATCH],
        json!(["blue", "green", "red"])
    );
}

#[tokio::test]
#[ignore = "run after scoped_projects and recreating green in the disposable cluster"]
async fn recreated_namespace_does_not_inherit_access() {
    let dir = std::path::PathBuf::from(std::env::var("SEAWEED_TEST_DIR").unwrap());
    let endpoint = ClusterEndpoint::from_config(kube::Config::infer().await.unwrap());
    let server = UserClient::with_token_file(&endpoint, &dir.join("server")).unwrap();
    let scope = reconcile(&server, None, false).await.unwrap().unwrap();
    assert_eq!(
        scope.keys().map(String::as_str).collect::<Vec<_>>(),
        ["blue", "red"]
    );
    let admin = UserClient::from_kubeconfig(None).await.unwrap();
    let mut given = Values::new();
    given
        .entry(ID.into())
        .or_default()
        .releases
        .entry(ID.into())
        .or_default()
        .insert(WATCH.into(), json!(["zeabur"]));
    plan(&admin, &mut given).await.unwrap();
    assert_eq!(
        given[ID].releases[ID][WATCH],
        json!(["blue", "red", "zeabur"])
    );
}

/// Exercise both endpoints with the actual web model's createObjectStorage changes.
#[tokio::test]
#[ignore = "requires SEAWEED_TEST_DIR with amber, server and changes"]
async fn member_creates_first_store() {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tower::ServiceExt as _;

    use crate::projects::writes::{PlanResponse, reviewed};
    let dir = std::path::PathBuf::from(std::env::var("SEAWEED_TEST_DIR").unwrap());
    let endpoint = ClusterEndpoint::from_config(kube::Config::infer().await.unwrap());
    let client =
        |name: &str| Arc::new(UserClient::with_token_file(&endpoint, &dir.join(name)).unwrap());
    let app = crate::router_with(
        Arc::new(crate::access::SingleCluster(client("amber"))),
        crate::Options {
            terminals: Some(client("server")),
            ..crate::Options::default()
        },
    );
    let post = |op: &str, body: Value| {
        let req = Request::post(format!("/api/v1/projects/amber/{op}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let answer = app.clone().oneshot(req);
        async move {
            let response = answer.await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
                .await
                .unwrap();
            assert!(
                status.is_success(),
                "{status} {}",
                String::from_utf8_lossy(&bytes)
            );
            bytes
        }
    };
    let changes: Value =
        serde_json::from_slice(&std::fs::read(dir.join("changes")).unwrap()).unwrap();
    let plan: PlanResponse =
        serde_json::from_slice(&post("plan", json!({"changes":changes})).await).unwrap();
    post(
        "apply",
        json!({"changes":changes,"writes":reviewed(&plan.plan)}),
    )
    .await;
}

#[tokio::test]
async fn upgrade_includes_manual_resources_and_refuses_incomplete_discovery() {
    use zeabur_kube::ServedResource;
    use zeabur_kube::memory::{MemoryCluster, State};
    let cluster=MemoryCluster::new(State{
    namespaces:["manual","explicit"].map(|name|serde_json::from_value(json!({"metadata":{"name":name,"uid":format!("uid-{name}")}})).unwrap()).to_vec(),
    served:vec![ServedResource::readable("apiextensions.k8s.io","v1","customresourcedefinitions","CustomResourceDefinition",false)],
    dynamic:vec![
        serde_json::from_value(json!({"apiVersion":"apiextensions.k8s.io/v1","kind":"CustomResourceDefinition","metadata":{"name":"seaweeds.seaweed.seaweedfs.com"}})).unwrap(),
        serde_json::from_value(json!({"apiVersion":"seaweed.seaweedfs.com/v1","kind":"Seaweed","metadata":{"name":"lake","namespace":"manual"}})).unwrap()
    ],
    ..State::default()
 });
    let mut values = Values::new();
    values
        .entry(ID.into())
        .or_default()
        .releases
        .entry(ID.into())
        .or_default()
        .insert(WATCH.into(), json!(["explicit"]));
    assert!(plan(&cluster, &mut values).await.is_err());
    cluster.update(|s| {
        s.served.push(ServedResource::readable(
            GROUP, "v1", "seaweeds", "Seaweed", true,
        ));
    });
    plan(&cluster, &mut values).await.unwrap();
    let layer = &values[ID].releases[ID];
    assert_eq!(layer[WATCH], json!(["explicit", "manual"]));
    assert_eq!(layer["rbac"]["clusterWide"], false);
    cluster.update(|s| {
        s.forbidden_resources.insert(format!("seaweeds.{GROUP}"));
    });
    assert!(plan(&cluster, &mut values).await.is_err());
}

#[tokio::test]
#[ignore = "requires the catalog API built from the coordinated chart upgrade"]
async fn component_plan_shows_the_preserved_watch() {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tower::ServiceExt as _;

    use crate::cluster::catalog::{Fetch, Fetched};
    struct LocalCatalog;
    impl Fetch for LocalCatalog {
        fn get(
            &self,
            url: String,
            _etag: Option<String>,
        ) -> futures_util::future::BoxFuture<'_, Result<Fetched, String>> {
            Box::pin(async move {
                let dir = std::path::PathBuf::from(std::env::var("SEAWEED_TEST_DIR").unwrap());
                let name = url
                    .split_once("/v3/")
                    .map_or(url.as_str(), |(_, name)| name);
                let bytes =
                    std::fs::read(dir.join("api/v3").join(name)).map_err(|e| e.to_string())?;
                Ok(Fetched::Body { bytes, etag: None })
            })
        }
    }
    let admin = UserClient::from_kubeconfig(None).await.unwrap();
    let catalog = LocalCatalog;
    let app = crate::router_with(
        Arc::new(crate::access::SingleCluster(Arc::new(admin))),
        crate::Options {
            catalog: Some(Arc::new(catalog)),
            ..crate::Options::default()
        },
    );
    let request = Request::post(format!("/api/v1/cluster/components/{ID}/plan"))
        .header("content-type", "application/json")
        .body(Body::from(r#"{"action":"install"}"#))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let data = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    assert!(
        status.is_success(),
        "{status} {}",
        String::from_utf8_lossy(&data)
    );
    let plan: crate::cluster::components::ComponentPlan = serde_json::from_slice(&data).unwrap();
    let release = plan.releases.iter().find(|r| r.component == ID).unwrap();
    assert_eq!(release.layer[WATCH], json!(["amber", "blue", "red"]));
    assert_eq!(release.problems, Vec::<String>::new());
    assert!(plan.steps.iter().flat_map(|s| &s.writes).any(|w| {
        w.kind == CONFIG
            && w.yaml
                .as_deref()
                .is_some_and(|y| y.contains("failurePolicy: retry"))
    }));
}

fn store_writes() -> [ReviewedWrite; 1] {
    [ReviewedWrite {
        target: zeabur_plan::Target {
            api_version: format!("{GROUP}/v1"),
            plural: "seaweeds".into(),
            kind: "Seaweed".into(),
            name: "lake".into(),
        },
        write: Write::Create {
            body: json!({"apiVersion":format!("{GROUP}/v1"),"kind":"Seaweed","metadata":{"name":"lake"}}),
        },
        fills: vec![],
        change: None,
    }]
}

#[tokio::test]
#[ignore = "requires an isolated cluster with the operator scaled to zero"]
async fn stalled_rollout_is_retryable() {
    let dir = std::path::PathBuf::from(std::env::var("SEAWEED_TEST_DIR").unwrap());
    let endpoint = ClusterEndpoint::from_config(kube::Config::infer().await.unwrap());
    let server = UserClient::with_token_file(&endpoint, &dir.join("server")).unwrap();
    let red = UserClient::with_token_file(&endpoint, &dir.join("red")).unwrap();
    let error = ensure(Some(&server), &red, "red", &store_writes())
        .await
        .unwrap_err();
    assert_eq!(error.0.kind, Kind::Conflict);
    assert!(error.0.detail.contains("operator rollout"));
    assert!(error.0.detail.contains("retry"));
}

#[tokio::test]
async fn local_credentials_must_update_the_watch_and_check_readiness() {
    use zeabur_kube::ServedResource;
    use zeabur_kube::memory::{MemoryCluster, State};

    let helm = |kind: &str, spec: Value| {
        serde_json::from_value(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": kind,
            "metadata": {
                "namespace": SYSTEM, "name": ID, "resourceVersion": "1",
                "labels": {"catalog.zeabur.com/component": ID, "app.kubernetes.io/managed-by": "zeabur"}
            },
            "spec": spec
        })).unwrap()
    };
    let person = MemoryCluster::new(State {
        namespaces: vec![
            serde_json::from_value(json!({"metadata":{"name":"lake","uid":"project-uid"}}))
                .unwrap(),
        ],
        served: vec![
            ServedResource::readable("helm.cattle.io", "v1", "helmcharts", "HelmChart", true),
            ServedResource::readable("helm.cattle.io", "v1", "helmchartconfigs", CONFIG, true),
            ServedResource::readable("rbac.authorization.k8s.io", "v1", "roles", "Role", true),
        ],
        dynamic: vec![
            helm("HelmChart", json!({"version":"0.2.1"})),
            helm(
                CONFIG,
                json!({"values":{
                    "rbac":{"create":true,"clusterWide":false},
                    "watchNamespaces":[],"zeaburWatchUIDs":{}
                }}),
            ),
        ],
        forbidden_writes: [format!("{CONFIG}/{ID}")].into(),
        ..State::default()
    });
    let writes = store_writes();
    let denied = ensure(None, &person, "lake", &writes).await.unwrap_err();
    assert_eq!(denied.0.kind, Kind::Forbidden);
    let before = config(&person).await.unwrap().unwrap();
    assert_eq!(before.data["spec"]["values"][WATCH], json!([]));

    // Permit the patch, then stop at the first readiness read instead of waiting for Helm.
    person.update(|state| {
        state.forbidden_writes.clear();
        state
            .forbidden_in_namespaces
            .insert("roles.rbac.authorization.k8s.io".into());
    });
    let waiting = ensure(None, &person, "lake", &writes).await.unwrap_err();
    assert_eq!(waiting.0.kind, Kind::Forbidden);
    let after = config(&person).await.unwrap().unwrap();
    assert_eq!(after.data["spec"]["values"][WATCH], json!(["lake"]));
    assert_eq!(
        after.data["spec"]["values"][UIDS],
        json!({"lake":"project-uid"})
    );
}
