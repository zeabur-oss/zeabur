//! A template upgrade on a real cluster: a field someone changed in a container keeps its value and
//! the plan names it; a field that only `zeabur-catalog` owns and the new render leaves out is
//! removed; a generated value keeps its value.

use std::sync::Arc;

use axum::Router;
use kube::api::{Api, ListParams, Patch, PatchParams};
use serde_json::{Value, json};
use zeabur_api::access::SingleCluster;
use zeabur_api::cluster::catalog::Fixture;
use zeabur_api::settings::{DomainSettings, Settings};
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_test_support::sandbox::Sandbox;

use crate::common::planned_and_applied;

const TEMPLATE: &str = "browserless";
const OLD_FIELD: &str = "e2e.zeabur.test/old-revision";

fn rules() -> Value {
    json!([
        {"apiGroups": ["", "apps", "networking.k8s.io"],
         "resources": ["configmaps", "secrets", "services", "deployments", "ingresses"],
         "verbs": ["get", "list", "create", "patch", "delete"]}
    ])
}

fn app(sandbox: &Sandbox) -> Router {
    zeabur_api::router_with(
        Arc::new(SingleCluster(Arc::new(sandbox.user().clone()))),
        zeabur_api::Options {
            catalog: Some(Arc::new(Fixture::default())),
            settings: Settings {
                domains: DomainSettings {
                    suffixes: Vec::new(),
                    cluster_issuer: Some("letsencrypt".to_owned()),
                },
                ..Settings::default()
            },
            ..zeabur_api::Options::default()
        },
    )
}

fn change(op: &str) -> Value {
    let catalog = zeabur_catalog::Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0;
    json!([{"op": op, "template": TEMPLATE,
        "revision": catalog.template(TEMPLATE).unwrap().revision,
        "domain": "browserless.example.test"}])
}

fn deployment_of(planned: &Value) -> &Value {
    planned["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["target"]["kind"] == "Deployment")
        .unwrap_or_else(|| panic!("{planned}"))
}

/// The data of the template's Secrets, by name.
async fn secret_data(secrets: &Api<Secret>) -> Vec<(Option<String>, Value)> {
    let selector = format!("templates.zeabur.com/template={TEMPLATE}");
    secrets
        .list(&ListParams::default().labels(&selector))
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|s| (s.metadata.name, serde_json::to_value(s.data).unwrap()))
        .collect()
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn an_upgrade_keeps_a_changed_container_field_and_removes_a_dropped_one() {
    let sandbox = Sandbox::new("zeabur-template-upgrade", rules()).await;
    let ns = sandbox.namespace().to_owned();
    let app = app(&sandbox);
    let deployments = Api::<Deployment>::namespaced(sandbox.admin().clone(), &ns);
    let secrets = Api::<Secret>::namespaced(sandbox.admin().clone(), &ns);

    let mut named = change("template");
    named[0]["displayName"] = json!("Screenshots");
    let installed = planned_and_applied(&app, &ns, named).await;
    let generated = secret_data(&secrets).await;
    assert!(
        generated
            .iter()
            .any(|(_, data)| data.as_object().is_some_and(|d| !d.is_empty())),
        "{generated:?}"
    );
    // The install is created, then recorded as an apply, so the upgrade's apply owns what it
    // wrote.
    let deployed = deployments.get(TEMPLATE).await.unwrap();
    let managers = deployed.metadata.managed_fields.unwrap_or_default();
    let catalog: Vec<_> = managers
        .iter()
        .filter(|m| m.manager.as_deref() == Some("zeabur-catalog"))
        .filter_map(|m| m.operation.as_deref())
        .collect();
    assert_eq!(catalog, ["Apply"], "{managers:?}");

    // An older revision set a field the new render leaves out: the install's body and one more
    // annotation, written as `zeabur-catalog`.
    let mut older = deployment_of(&installed)["write"]["body"].clone();
    older["metadata"]["annotations"][OLD_FIELD] = json!("yes");
    deployments
        .patch(
            TEMPLATE,
            &PatchParams::apply("zeabur-catalog"),
            &Patch::Apply(&older),
        )
        .await
        .unwrap();

    // The person gives the container more memory with kubectl.
    let container = older["spec"]["template"]["spec"]["containers"][0]["name"].clone();
    deployments
        .patch(
            TEMPLATE,
            &PatchParams::apply("kubectl").force(),
            &Patch::Apply(json!({"apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": {"name": TEMPLATE},
                "spec": {"template": {"spec": {"containers": [
                    {"name": container, "resources": {"limits": {"memory": "3Gi"}}}]}}}})),
        )
        .await
        .unwrap();

    let upgraded = planned_and_applied(&app, &ns, change("upgradeTemplate")).await;
    let conflicts = deployment_of(&upgraded)["conflicts"].clone();
    let memory = conflicts
        .as_array()
        .unwrap()
        .iter()
        .find(|c| {
            c["field"]
                .as_str()
                .is_some_and(|f| f.ends_with(".resources.limits.memory"))
        })
        .unwrap_or_else(|| panic!("the plan names the memory limit: {conflicts}"));
    assert_eq!(memory["manager"], "kubectl", "{memory}");
    assert_eq!(memory["now"], "3Gi\n", "{memory}");
    assert_eq!(memory["zeabur"], "2Gi\n", "{memory}");

    // The apply of a generated Secret names none of its values, and they stay.
    assert_eq!(secret_data(&secrets).await, generated);
    let now = serde_json::to_value(deployments.get(TEMPLATE).await.unwrap()).unwrap();
    assert_eq!(
        now["spec"]["template"]["spec"]["containers"][0]["resources"]["limits"]["memory"], "3Gi",
        "{now}"
    );
    assert!(
        now["metadata"]["annotations"].get(OLD_FIELD).is_none(),
        "{now}"
    );
    // The name the person gave is not the catalogue's, so the upgrade does not drop it.
    assert_eq!(
        now["metadata"]["annotations"]["zeabur.com/display-name"], "Screenshots",
        "{now}"
    );

    // Taking the template's value gives the container its memory back.
    let mut take = change("upgradeTemplate");
    take[0]["take"] = json!([{"kind": "Deployment", "name": TEMPLATE,
        "fields": [memory["field"]]}]);
    planned_and_applied(&app, &ns, take).await;
    let now = serde_json::to_value(deployments.get(TEMPLATE).await.unwrap()).unwrap();
    assert_eq!(
        now["spec"]["template"]["spec"]["containers"][0]["resources"]["limits"]["memory"], "2Gi",
        "{now}"
    );

    // A forced apply that names an older `resourceVersion` is refused, so the upgrade's take
    // never overwrites a change made after its check.
    let mut stale = older;
    stale["metadata"]["resourceVersion"] = deployed.metadata.resource_version.into();
    let refused = deployments
        .patch(
            TEMPLATE,
            &PatchParams::apply("zeabur-catalog").force(),
            &Patch::Apply(&stale),
        )
        .await;
    assert!(
        matches!(&refused, Err(kube::Error::Api(status)) if status.code == 409),
        "{refused:?}"
    );
}

/// A variable the person switched from the template's Secret reference to a ConfigMap reference
/// makes the upgrade's object invalid: the template's `secretKeyRef` comes back next to the
/// person's `configMapKeyRef`, which no conflict names. The plan asks for a change by hand.
#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn an_upgrade_that_brings_back_a_removed_reference_asks_for_a_change_by_hand() {
    let sandbox = Sandbox::new("zeabur-template-switched", rules()).await;
    let ns = sandbox.namespace().to_owned();
    let app = app(&sandbox);
    let deployments = Api::<Deployment>::namespaced(sandbox.admin().clone(), &ns);
    planned_and_applied(&app, &ns, change("template")).await;

    let deployed = serde_json::to_value(deployments.get(TEMPLATE).await.unwrap()).unwrap();
    let mut env = deployed["spec"]["template"]["spec"]["containers"][0]["env"].clone();
    let variable = env
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["valueFrom"].get("secretKeyRef").is_some())
        .unwrap_or_else(|| panic!("{deployed}"));
    variable["valueFrom"] = json!({"secretKeyRef": null,
        "configMapKeyRef": {"name": "browserless-flags", "key": "token"}});
    let container = deployed["spec"]["template"]["spec"]["containers"][0]["name"].clone();
    deployments
        .patch(
            TEMPLATE,
            &PatchParams::default(),
            &Patch::Strategic(json!({"spec": {"template": {"spec": {"containers": [
                {"name": container, "env": env}]}}}})),
        )
        .await
        .unwrap();

    let (status, problem) = crate::common::send(
        &app,
        "POST",
        &format!("/api/v1/projects/{ns}/plan"),
        Some(&json!({"changes": change("upgradeTemplate")})),
    )
    .await;
    assert_eq!(
        status,
        axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        "{problem}"
    );
    assert_eq!(
        problem["fixKey"]["key"], "problem.invalid.fix.templateUpgrade",
        "{problem}"
    );
}

/// Run with `ZEABUR_E2E_MOCO=1` on a disposable cluster with MOCO installed.
#[tokio::test]
#[ignore = "needs a disposable cluster and MOCO"]
async fn two_mysql_instances_finish_their_setup_with_separate_secrets() {
    if std::env::var_os("ZEABUR_E2E_MOCO").is_none() {
        return;
    }
    let sandbox = Sandbox::new("zeabur-mysql", json!([
        {"apiGroups":["","batch","moco.cybozu.com"],"resources":["secrets","jobs","mysqlclusters"],
        "verbs":["get","list","create","patch","delete"]}
    ])).await;
    let app = app(&sandbox);
    let catalog = zeabur_catalog::Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0;
    let revision = catalog.template("mysql").unwrap().revision;
    let jobs = sandbox.admin_api::<zeabur_kube::k8s_openapi::api::batch::v1::Job>();
    let secrets = sandbox.admin_api::<Secret>();
    for name in ["orders", "inventory"] {
        planned_and_applied(&app,sandbox.namespace(),json!([{"op":"template","template":"mysql","revision":revision,"inputs":{"name":name}}])).await;
    }
    let orders = secrets.get("orders-app").await.unwrap();
    let inventory = secrets.get("inventory-app").await.unwrap();
    assert!(orders.data.is_some() && inventory.data.is_some() && orders.data != inventory.data);
    for name in ["orders", "inventory"] {
        let setup = format!("{name}-app-setup");
        tokio::time::timeout(std::time::Duration::from_secs(600), async {
            loop {
                let job = jobs.get(&setup).await.unwrap();
                if job
                    .status
                    .and_then(|status| status.succeeded)
                    .unwrap_or_default()
                    > 0
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        })
        .await
        .expect("the setup job connects to its own MySQL instance");
    }
}
