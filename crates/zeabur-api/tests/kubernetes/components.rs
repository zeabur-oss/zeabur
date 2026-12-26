//! cert-manager installed from Zeabur Catalog's API by a cluster administrator, step by step
//! through helm-controller, until its `ClusterIssuers` exist and its health checks pass; then
//! removed, leaving only what the catalog lists as leftovers. Needs K3s (helm-controller) and the
//! network: the chart and the images. And the page opened by a person whose only rights are the
//! `ClusterRole` it offers.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::http::request::Parts;
use kube::api::{Api, DynamicObject};
use kube::core::{ApiResource, GroupVersionKind};
use serde_json::{Value, json};
use zeabur_api::Options;
use zeabur_api::access::ClusterAccess;
use zeabur_core::problem::Problem;
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::api::rbac::v1::{ClusterRole, ClusterRoleBinding};
use zeabur_test_support::sandbox::{PERSON, Sandbox, create};
use zeabur_test_support::wait::until;

use crate::common::{self, send};
use crate::waits::answered;

/// Long enough for helm-controller to pull the chart and the nodes the images.
const WAIT: Duration = Duration::from_secs(600);

struct Admin(Arc<dyn Cluster>);

impl ClusterAccess for Admin {
    fn for_request(&self, _parts: &Parts) -> Result<Arc<dyn Cluster>, Box<Problem>> {
        Ok(Arc::clone(&self.0))
    }
}

/// A person whom a `ClusterRoleBinding` to `cluster-admin` makes a cluster administrator. It takes
/// a moment to take effect.
pub(crate) async fn administrator(prefix: &str) -> Sandbox {
    let sandbox = Sandbox::new(
        prefix,
        json!([{"apiGroups": [""], "resources": ["configmaps"], "verbs": ["get"]}]),
    )
    .await;
    let name = sandbox.namespace().to_owned();
    sandbox.delete_cluster_role(&name);
    create(
        &Api::<ClusterRoleBinding>::all(sandbox.admin().clone()),
        json!({"metadata": {"name": name},
               "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole",
                           "name": "cluster-admin"},
               "subjects": [{"kind": "ServiceAccount", "name": PERSON, "namespace": name}]}),
    )
    .await;
    sandbox
}

async fn call(app: &Router, verb: &str, request: &Value) -> (StatusCode, Value) {
    send(
        app,
        "POST",
        &format!("/api/v1/cluster/components/cert-manager/{verb}"),
        Some(request),
    )
    .await
}

/// The version of each release's settings that the plan shows.
fn settings_versions(plan: &Value) -> Value {
    plan["releases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let component = r["component"].as_str().unwrap();
            let release = r["release"].as_str().unwrap();
            (
                format!("{component}/{release}"),
                r["settingsVersion"].clone(),
            )
        })
        .collect()
}

/// Applies the plan until it is done; any failed step fails the test.
async fn apply_all(app: &Router, action: &str) -> Value {
    let request = json!({"action": action});
    // The first plan downloads the Catalog, file by file, before it answers.
    let mut plan = until("the first plan", WAIT, async || {
        let (status, plan) = call(app, "plan", &request).await;
        if status == StatusCode::FORBIDDEN {
            return Err(plan);
        }
        assert_eq!(status, StatusCode::OK, "{plan}");
        Ok(plan)
    })
    .await;
    until("the plan to be done", WAIT, async || {
        let steps = plan["steps"].as_array().unwrap();
        if let Some(next) = steps.iter().find(|s| s["id"] == plan["next"]) {
            let apply = json!({
                "action": action,
                "catalogVersion": plan["catalogVersion"],
                "step": {"id": next["id"], "writes": next["writes"]},
                "settingsVersions": settings_versions(&plan),
            });
            let (status, applied) = call(app, "apply", &apply).await;
            assert_eq!(status, StatusCode::OK, "{applied}");
            plan = applied["plan"].clone();
        } else {
            let (status, read) = call(app, "plan", &request).await;
            assert_eq!(status, StatusCode::OK, "{read}");
            plan = read;
        }
        let failed = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["state"] == "failed");
        assert!(!failed, "{plan}");
        if plan["done"] == true {
            Ok(plan.clone())
        } else {
            Err(plan.clone())
        }
    })
    .await
}

fn kind(group: &str, kind: &str, plural: &str) -> ApiResource {
    ApiResource::from_gvk_with_plural(&GroupVersionKind::gvk(group, "v1", kind), plural)
}

#[tokio::test]
#[ignore = "needs a disposable K3s cluster with network"]
async fn an_administrator_installs_cert_manager_and_removes_it() {
    let sandbox = administrator("zeabur-components").await;
    let app = zeabur_api::router_with(
        Arc::new(Admin(Arc::new(sandbox.user().clone()))),
        Options::default(),
    );
    let admin = sandbox.admin().clone();

    let installed = apply_all(&app, "install").await;
    let issuers: Api<DynamicObject> = Api::all_with(
        admin.clone(),
        &kind("cert-manager.io", "ClusterIssuer", "clusterissuers"),
    );
    let names: Vec<&str> = installed["steps"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["writes"].as_array().unwrap())
        .filter(|w| w["kind"] == "ClusterIssuer")
        .map(|w| w["name"].as_str().unwrap())
        .collect();
    assert!(!names.is_empty(), "{installed}");
    // The install is done once each ACME issuer has registered its account with Let's Encrypt.
    for name in &names {
        let issuer = issuers.get(name).await.unwrap();
        let ready = issuer.data["status"]["conditions"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|c| c["type"] == "Ready" && c["status"] == "True");
        assert!(ready, "{name}: {}", issuer.data);
    }

    apply_all(&app, "remove").await;
    let charts: Api<DynamicObject> = Api::namespaced_with(
        admin.clone(),
        "kube-system",
        &kind("helm.cattle.io", "HelmChart", "helmcharts"),
    );
    assert!(charts.get_opt("cert-manager").await.unwrap().is_none());
    for name in &names {
        assert!(
            issuers.get_opt(name).await.unwrap().is_none(),
            "{name} stays"
        );
    }
    // helm-controller uninstalls the release once the chart is gone; the CRDs stay.
    let deployments: Api<zeabur_kube::k8s_openapi::api::apps::v1::Deployment> =
        Api::namespaced(admin.clone(), "cert-manager");
    until("cert-manager's Deployments to be gone", WAIT, async || {
        let left = deployments
            .list(&kube::api::ListParams::default())
            .await
            .unwrap()
            .items;
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!("{} Deployments", left.len()))
        }
    })
    .await;
    let crds: Api<zeabur_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition> =
        Api::all(admin);
    assert!(
        crds.get_opt("clusterissuers.cert-manager.io")
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
#[ignore = "needs a disposable K3s cluster"]
async fn the_offered_role_opens_the_components_page() {
    let sandbox = Sandbox::new(
        "zeabur-components-role",
        json!([{"apiGroups": [""], "resources": ["configmaps"], "verbs": ["get"]}]),
    )
    .await;
    let app = common::app(sandbox.user());
    let capabilities = "/api/v1/cluster/capabilities";
    let (status, refused) = send(&app, "GET", capabilities, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    let (status, offered) = send(&app, "GET", "/api/v1/cluster/roles/components", None).await;
    assert_eq!(status, StatusCode::OK, "{offered}");
    let documents: Vec<Value> =
        serde_saphyr::from_multiple(offered["yaml"].as_str().unwrap()).unwrap();
    let [role, binding] = documents.as_slice() else {
        panic!("a role and its binding: {offered}");
    };
    for object in [role, binding] {
        sandbox.delete_cluster_role(object["metadata"]["name"].as_str().unwrap());
    }
    let admin = sandbox.admin().clone();
    create(&Api::<ClusterRole>::all(admin.clone()), role).await;
    create(&Api::<ClusterRoleBinding>::all(admin), binding).await;

    // The binding takes a moment to take effect.
    answered(&app, capabilities, Duration::from_secs(30), |_| true).await;
}
