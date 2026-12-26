//! Pod Security warnings on a real cluster: in a namespace with the labels a new project gets
//! (enforce `baseline`, warn `restricted`), the plan's dry run returns kube-apiserver's warning
//! for a workload that breaks `restricted`, on a create and on an update, and none for one that
//! meets it. For a list of pod specs, the level that `zeabur_graph::pod_security` finds and
//! kube-apiserver's warnings agree.

use axum::Router;
use axum::http::StatusCode;
use kube::api::{Api, Patch, PatchParams};
use serde_json::{Value, json};
use zeabur_graph::pod_security::{level, violations};
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, PodSpec};
use zeabur_model::PodSecurityLevel;
use zeabur_test_support::sandbox::{Sandbox, create};

use crate::common::{app, send};

const VIOLATES: &str = "would violate PodSecurity \"restricted:latest\"";

fn rules() -> Value {
    json!([
        {"apiGroups": ["apps"], "resources": ["deployments"],
         "verbs": ["get", "list", "create", "patch"]},
        {"apiGroups": [""], "resources": ["pods"], "verbs": ["create"]},
        {"apiGroups": ["", "apps", "batch", "events.k8s.io"], "resources": ["*"],
         "verbs": ["get", "list"]}
    ])
}

fn deployment(name: &str, container: &Value) -> Value {
    json!({
        "apiVersion": "apps/v1", "kind": "Deployment",
        "metadata": {"name": name},
        "spec": {"replicas": 0, "selector": {"matchLabels": {"app": name}},
                 "template": {"metadata": {"labels": {"app": name}},
                              "spec": {"containers": [container]}}}
    })
}

/// The warnings of the plan's `kind`/`name`, from a `200` plan of `changes`.
async fn warnings(app: &Router, ns: &str, changes: Value, name: &str) -> Vec<String> {
    let (status, planned) = send(
        app,
        "POST",
        &format!("/api/v1/projects/{ns}/plan"),
        Some(&json!({"changes": changes})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{planned}");
    let object = planned["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["target"]["kind"] == "Deployment" && o["target"]["name"] == name)
        .unwrap_or_else(|| panic!("no Deployment {name} in {planned}"));
    serde_json::from_value(object["warnings"].clone()).unwrap_or_default()
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn a_workload_that_breaks_restricted_is_planned_with_the_servers_warning() {
    let sandbox = Sandbox::new("zeabur-pod-security", rules()).await;
    let ns = sandbox.namespace().to_owned();
    let made = zeabur_plan::project_namespace(
        &zeabur_plan::Conventions::ZEABUR,
        &ns,
        None,
        PodSecurityLevel::Baseline,
    );
    let labels = &made["metadata"]["labels"];
    assert_eq!(labels[PodSecurityLevel::ENFORCE], "baseline");
    Api::<Namespace>::all(sandbox.admin().clone())
        .patch(
            &ns,
            &PatchParams::default(),
            &Patch::Merge(json!({"metadata": {"labels": labels}})),
        )
        .await
        .unwrap();
    let app = app(sandbox.user());

    // A create: an image with no security settings breaks restricted, and baseline admits it.
    let plain = deployment("plain", &json!({"name": "app", "image": "busybox:1.37"}));
    // JSON is YAML.
    let created = warnings(
        &app,
        &ns,
        json!([{"op": "create", "yaml": plain.to_string()}]),
        "plain",
    )
    .await;
    assert!(
        created
            .iter()
            .any(|w| w.contains(VIOLATES) && w.contains("runAsNonRoot != true")),
        "{created:?}"
    );

    // An update: Strict writes the level's settings, so there is no Pod Security warning.
    create(&sandbox.admin_api::<Deployment>(), plain).await;
    let strict = json!([{"op": "securityProfile", "profile": "restricted",
                         "workload": {"kind": "Deployment", "name": "plain"}}]);
    let met = warnings(&app, &ns, strict, "plain").await;
    assert!(!met.iter().any(|w| w.contains("PodSecurity")), "{met:?}");
}

/// Pod specs to judge: a change to the pod and one to its container's security context, on top
/// of settings that meet `restricted`.
fn specs() -> Vec<Value> {
    let changes = [
        json!([{}, {}]),
        json!([{}, {"capabilities": {"drop": ["ALL"], "add": ["NET_BIND_SERVICE"]}}]),
        json!([{}, {"capabilities": {"drop": ["ALL"], "add": ["CHOWN"]}}]),
        json!([{}, {"capabilities": {"drop": ["ALL"], "add": ["NET_ADMIN"]}}]),
        json!([{}, {"capabilities": {"drop": ["NET_RAW"]}}]),
        json!([{}, {"allowPrivilegeEscalation": true}]),
        json!([{}, {"allowPrivilegeEscalation": null, "privileged": true}]),
        json!([{}, {"runAsUser": 0}]),
        json!([{}, {"runAsNonRoot": false}]),
        json!([{}, {"seccompProfile": {"type": "Unconfined"}}]),
        json!([{}, {"appArmorProfile": {"type": "Unconfined"}}]),
        json!([{}, {"seLinuxOptions": {"type": "spc_t"}}]),
        json!([{}, {"seLinuxOptions": {"type": "container_engine_t"}}]),
        json!([{"securityContext": {}}, {}]),
        json!([{"securityContext": {}},
               {"runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"}}]),
        json!([{"securityContext": {"runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"},
                                    "sysctls": [{"name": "kernel.msgmax", "value": "65536"}]}}, {}]),
        json!([{"securityContext": {"runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"},
                                    "sysctls": [{"name": "net.ipv4.tcp_rmem", "value": "4096 87380 6291456"}]}}, {}]),
        json!([{"hostNetwork": true}, {}]),
        json!([{"hostPID": true}, {}]),
        json!([{"hostIPC": true}, {}]),
        json!([{"volumes": [{"name": "v", "hostPath": {"path": "/var/log"}}]}, {}]),
        json!([{"volumes": [{"name": "v", "nfs": {"server": "nas", "path": "/"}}]}, {}]),
        json!([{"volumes": [{"name": "v", "emptyDir": {}}]}, {}]),
        json!([{"initContainers": [{"name": "init", "image": "busybox:1.37"}]}, {}]),
    ];
    let mut specs: Vec<Value> = changes
        .iter()
        .map(|change| {
            let mut spec = json!({
                "securityContext": {"runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"}},
                "containers": [{"name": "app", "image": "busybox:1.37", "securityContext": {
                    "allowPrivilegeEscalation": false, "capabilities": {"drop": ["ALL"]}}}]
            });
            let own = &mut spec["containers"][0]["securityContext"];
            for (name, value) in change[1].as_object().unwrap() {
                own[name] = value.clone();
            }
            for (name, value) in change[0].as_object().unwrap() {
                spec[name] = value.clone();
            }
            spec
        })
        .collect();
    let in_container = [
        json!({"ports": [{"containerPort": 80, "hostPort": 18080}]}),
        json!({"readinessProbe": {"httpGet": {"port": 80, "host": "10.0.0.1"}}}),
        json!({"livenessProbe": {"tcpSocket": {"port": 80, "host": "10.0.0.1"}}}),
        json!({"lifecycle": {"preStop": {"httpGet": {"port": 80, "host": "10.0.0.1"}}}}),
    ];
    for fields in in_container {
        let mut spec = specs[0].clone();
        for (name, value) in fields.as_object().unwrap() {
            spec["containers"][0][name] = value.clone();
        }
        specs.push(spec);
    }
    specs
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn the_level_of_a_pod_spec_agrees_with_the_servers_warning() {
    let sandbox = Sandbox::new("zeabur-pod-security-level", rules()).await;
    let ns = sandbox.namespace().to_owned();
    let app = app(sandbox.user());
    for asked in [PodSecurityLevel::Restricted, PodSecurityLevel::Baseline] {
        // Enforcing nothing lets the dry run answer for a spec that breaks `baseline`.
        let labels = json!({PodSecurityLevel::ENFORCE: "privileged",
                            PodSecurityLevel::WARN: asked.as_str()});
        Api::<Namespace>::all(sandbox.admin().clone())
            .patch(
                &ns,
                &PatchParams::default(),
                &Patch::Merge(json!({"metadata": {"labels": labels}})),
            )
            .await
            .unwrap();
        for spec in specs() {
            let mut judged = deployment("judged", &json!({}));
            judged["spec"]["template"]["spec"] = spec.clone();
            let said = warnings(
                &app,
                &ns,
                json!([{"op": "create", "yaml": judged.to_string()}]),
                "judged",
            )
            .await;
            let refused = said.iter().any(|w| w.contains("would violate PodSecurity"));
            let found = violations(&serde_json::from_value::<PodSpec>(spec.clone()).unwrap());
            assert_eq!(
                level(&found) < asked,
                refused,
                "{asked:?}: {spec}\nZeabur: {found:?}\nkube-apiserver: {said:?}"
            );
        }
    }
}
