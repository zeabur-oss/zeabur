//! A template upgrade on a real cluster: a field someone changed in a container keeps its value and
//! the plan names it; a field that only `zeabur-catalog` owns and the new render leaves out is
//! removed; a generated value keeps its value.

use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use kube::api::{Api, DynamicObject, ListParams, Patch, PatchParams};
use kube::core::GroupVersionKind;
use kube::discovery::ApiResource;
use serde_json::{Value, json};
use zeabur_api::access::SingleCluster;
use zeabur_api::cluster::catalog::Fixture;
use zeabur_api::settings::{DomainSettings, Settings};
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_test_support::sandbox::Sandbox;
use zeabur_test_support::wait::until;

use crate::cnpg;
use crate::common::{apply_body, send};
use crate::waits::{planned_and_applied, write_status};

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

/// Given a reviewed upgrade, when the status of the Deployment is written, then the upgrade goes
/// on. When someone gives the container other memory instead, the upgrade is refused and their
/// value stays, also when the person chose the template's value over an earlier one.
#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn an_upgrade_goes_on_after_a_status_and_stops_at_a_value_nobody_reviewed() {
    let sandbox = Sandbox::new("zeabur-template-rollout", rules()).await;
    let ns = sandbox.namespace().to_owned();
    let app = app(&sandbox);
    let deployments = Api::<Deployment>::namespaced(sandbox.admin().clone(), &ns);
    let project = format!("/api/v1/projects/{ns}");
    let installed = planned_and_applied(&app, &ns, change("template")).await;
    let container = deployment_of(&installed)["write"]["body"]["spec"]["template"]["spec"]
        ["containers"][0]["name"]
        .clone();

    let plan = async |changes: &Value| -> Value {
        let request = json!({"changes": changes});
        let (status, planned) =
            send(&app, "POST", &format!("{project}/plan"), Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        planned
    };
    let apply = async |changes: &Value, planned: &Value| {
        let body = apply_body(changes, planned);
        send(&app, "POST", &format!("{project}/apply"), Some(&body)).await
    };
    let give_memory = async |memory: &str| {
        let body = json!({"apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": TEMPLATE},
            "spec": {"template": {"spec": {"containers": [
                {"name": container, "resources": {"limits": {"memory": memory}}}]}}}});
        let by_kubectl = PatchParams::apply("kubectl").force();
        deployments
            .patch(TEMPLATE, &by_kubectl, &Patch::Apply(body))
            .await
            .unwrap();
    };
    let memory = async || {
        let now = serde_json::to_value(deployments.get(TEMPLATE).await.unwrap()).unwrap();
        now["spec"]["template"]["spec"]["containers"][0]["resources"]["limits"]["memory"].clone()
    };

    let upgrade = change("upgradeTemplate");
    let planned = plan(&upgrade).await;
    write_status(&deployments, TEMPLATE).await;
    let (status, applied) = apply(&upgrade, &planned).await;
    assert_eq!(status, StatusCode::OK, "{applied}");

    let planned = plan(&upgrade).await;
    give_memory("3Gi").await;
    let (status, problem) = apply(&upgrade, &planned).await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    assert_eq!(memory().await, "3Gi");

    let planned = plan(&upgrade).await;
    let conflicts = deployment_of(&planned)["conflicts"].as_array().unwrap();
    let fields: Vec<&Value> = conflicts.iter().map(|c| &c["field"]).collect();
    let mut take = upgrade;
    take[0]["take"] = json!([{"kind": "Deployment", "name": TEMPLATE, "fields": fields}]);
    let planned = plan(&take).await;
    give_memory("4Gi").await;
    let (status, problem) = apply(&take, &planned).await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    assert_eq!(memory().await, "4Gi");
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

    let (status, problem) = send(
        &app,
        "POST",
        &format!("/api/v1/projects/{ns}/plan"),
        Some(&json!({"changes": change("upgradeTemplate")})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    assert_eq!(
        problem["fixKey"]["key"], "problem.invalid.fix.templateUpgrade",
        "{problem}"
    );
}

/// A project of a person who may deploy Miniflux, which needs CloudNativePG.
async fn with_databases() -> Sandbox {
    let sandbox = Sandbox::new(
        "zeabur-template-edits",
        json!([
            {"apiGroups": ["", "apps", "networking.k8s.io", "postgresql.cnpg.io"],
             "resources": ["configmaps", "secrets", "services", "deployments", "ingresses", "clusters"],
             "verbs": ["get", "list", "create", "patch", "delete"]}
        ]),
    )
    .await;
    cnpg::stand_ins(&sandbox, &["Cluster"]).await;
    sandbox
}

/// The template `install` of `v0.3.15-templates.json`, which the code of v0.3.15 wrote with its
/// deployment history and edits of its YAML, in a new project.
async fn deployed_by_v0_3(install: &str) -> Sandbox {
    let sandbox = with_databases().await;
    let installs: Value = serde_json::from_str(include_str!("v0.3.15-templates.json")).unwrap();
    for manager in ["zeabur-catalog", "zeabur"] {
        for object in installs[install][manager].as_array().unwrap() {
            let mut object: DynamicObject = serde_json::from_value(object.clone()).unwrap();
            object.metadata.namespace = Some(sandbox.namespace().to_owned());
            let types = object.types.clone().unwrap();
            let resource = ApiResource::from_gvk(&GroupVersionKind::try_from(&types).unwrap());
            Api::<DynamicObject>::namespaced_with(
                sandbox.admin().clone(),
                sandbox.namespace(),
                &resource,
            )
            .patch(
                object.metadata.name.as_deref().unwrap(),
                &PatchParams::apply(manager),
                &Patch::Apply(&object),
            )
            .await
            .unwrap();
        }
    }
    sandbox
}

fn miniflux_upgrade(domain: &str) -> Value {
    let catalog = zeabur_catalog::Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0;
    json!([{"op": "upgradeTemplate", "template": "miniflux",
        "revision": catalog.template("miniflux").unwrap().revision, "domain": domain}])
}

/// What the edits of both installs set.
async fn edited(sandbox: &Sandbox) -> Value {
    let deployment = sandbox.admin_api::<Deployment>().get("miniflux").await;
    let deployment = serde_json::to_value(deployment.unwrap()).unwrap();
    let database = cnpg::objects(sandbox, "Cluster")
        .get("miniflux-db")
        .await
        .unwrap();
    let pod = &deployment["spec"]["template"]["spec"];
    let app = &pod["containers"][0];
    let variable = |name: &str| {
        let env = app["env"].as_array().unwrap();
        env.iter()
            .find(|e| e["name"] == name)
            .map(|e| e["value"].clone())
    };
    json!({
        "replicas": deployment["spec"]["replicas"],
        "annotation": deployment["metadata"]["annotations"]["example.com/team"],
        "nodeSelector": pod["nodeSelector"],
        "limits": app["resources"]["limits"],
        "database": database.data["spec"]["storage"]["size"],
        "ADMIN_USERNAME": variable("ADMIN_USERNAME"),
        "RUN_MIGRATIONS": variable("RUN_MIGRATIONS"),
        "POLLING_FREQUENCY": variable("POLLING_FREQUENCY"),
        "DOMAIN": variable("DOMAIN"),
    })
}

/// Given templates that v0.3.15 deployed with edits of their YAML, when they are upgraded, then the
/// upgrade stops and names the script. After the script, it keeps every edit, lists the ones the
/// template has another value for, and takes a new domain.
#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn the_edits_v0_3_saved_survive_an_upgrade_after_the_script() {
    let fields = deployed_by_v0_3("fields").await;
    let list = deployed_by_v0_3("list").await;
    let mut before = Vec::new();
    for sandbox in [&fields, &list] {
        before.push(edited(sandbox).await);
        let (status, problem) = send(
            &app(sandbox),
            "POST",
            &format!("/api/v1/projects/{}/plan", sandbox.namespace()),
            Some(&json!({"changes": miniflux_upgrade("rss.example.com")})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(
            problem["fixKey"]["key"], "problem.conflict.fix.templateHistory",
            "{problem}"
        );
    }

    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/upgrade/v0.4/0008-template-edits.sh"
    );
    let ran = tokio::process::Command::new("bash")
        .args(["-c", "echo y | bash \"$0\" apply", script])
        .output()
        .await
        .unwrap();
    assert!(ran.status.success(), "{ran:?}");

    for (sandbox, before, asked) in [
        (
            &fields,
            &before[0],
            vec![
                "miniflux .spec.replicas",
                r#"miniflux .spec.template.spec.containers[name="miniflux"].env[name="ADMIN_USERNAME"].value"#,
                r#"miniflux .spec.template.spec.containers[name="miniflux"].resources.limits.memory"#,
                "miniflux-db .spec.storage.size",
            ],
        ),
        (&list, &before[1], Vec::new()),
    ] {
        let app = app(sandbox);
        let upgraded = planned_and_applied(
            &app,
            sandbox.namespace(),
            miniflux_upgrade("rss.example.com"),
        )
        .await;
        let mut conflicts: Vec<String> = Vec::new();
        for object in upgraded["objects"].as_array().unwrap() {
            for conflict in object["conflicts"].as_array().into_iter().flatten() {
                conflicts.push(format!(
                    "{} {}",
                    object["target"]["name"].as_str().unwrap(),
                    conflict["field"].as_str().unwrap()
                ));
            }
        }
        conflicts.sort();
        assert_eq!(conflicts, asked);
        assert_eq!(&edited(sandbox).await, before);

        planned_and_applied(
            &app,
            sandbox.namespace(),
            miniflux_upgrade("new.example.com"),
        )
        .await;
        let mut moved = before.clone();
        moved["DOMAIN"] = json!("new.example.com");
        assert_eq!(edited(sandbox).await, moved);
    }
}

/// Given a deploy with edits of its YAML, when the template is upgraded with a new domain, then the
/// edited variable and the added one stay, and the variable no one edited follows the template.
#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn an_upgrade_keeps_the_variables_edited_at_the_deploy() {
    let sandbox = with_databases().await;
    let app = app(&sandbox);
    let mut deploy = miniflux_upgrade("rss.example.com");
    deploy[0]["op"] = json!("template");
    let container = "/spec/template/spec/containers/0";
    let (status, rendered) = send(
        &app,
        "POST",
        &format!("/api/v1/projects/{}/templates/preview", sandbox.namespace()),
        Some(&deploy[0]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rendered}");
    let yaml = rendered["objects"]["apps/v1/Deployment/miniflux"].as_str();
    let rendered: Value = serde_saphyr::from_str(yaml.unwrap()).unwrap();
    let mut env = rendered
        .pointer(&format!("{container}/env"))
        .unwrap()
        .clone();
    let variables = env.as_array_mut().unwrap();
    variables
        .iter_mut()
        .find(|e| e["name"] == "ADMIN_USERNAME")
        .unwrap()["value"] = json!("anna");
    variables.push(json!({"name": "POLLING_FREQUENCY", "value": "15"}));
    let edits = json!([
        {"op": "test", "path": format!("{container}/name"), "value": "miniflux"},
        {"op": "replace", "path": format!("{container}/env"), "value": env},
    ]);
    deploy[0]["edits"] = json!({"apps/v1/Deployment/miniflux": edits.to_string()});
    planned_and_applied(&app, sandbox.namespace(), deploy).await;

    planned_and_applied(
        &app,
        sandbox.namespace(),
        miniflux_upgrade("new.example.com"),
    )
    .await;
    let edited = edited(&sandbox).await;
    assert_eq!(edited["ADMIN_USERNAME"], "anna");
    assert_eq!(edited["POLLING_FREQUENCY"], "15");
    assert_eq!(edited["DOMAIN"], "new.example.com");
}

#[tokio::test]
#[ignore = "needs a disposable cluster and MOCO"]
async fn two_mysql_instances_finish_their_setup_with_separate_secrets() {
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
        until(
            "the setup job to connect to its own MySQL instance",
            std::time::Duration::from_secs(600),
            async || {
                let status = jobs.get(&setup).await.unwrap().status.unwrap_or_default();
                if status.succeeded.unwrap_or_default() > 0 {
                    Ok(())
                } else {
                    Err(format!("{status:?}"))
                }
            },
        )
        .await;
    }
}
