//! A project cannot take Zeabur's or Zeabur Identity's domain, or every domain; it can use its own
//! (the chart's `templates/system-hosts.yaml`).

use std::time::Duration;

use serde_json::{Value, json};

use super::Project;
use crate::dev_cluster::DevCluster;
use crate::process::{INSTALL, wait_for};

/// Asks kube-apiserver to admit a route of the project, without keeping it.
fn admit(project: &Project, kind: &str, spec: &Value) -> Result<String, String> {
    let api_version = if kind == "Ingress" {
        "networking.k8s.io/v1"
    } else {
        "gateway.networking.k8s.io/v1"
    };
    let route = json!({
        "apiVersion": api_version, "kind": kind, "spec": spec,
        "metadata": {"name": "zeabur-e2e-host", "namespace": project.name},
    });
    project
        .dev
        .kubectl()
        .args(["apply", "--dry-run=server", "-f", "-"])
        .input(route.to_string())
        .probe()
}

fn refused(project: &Project, kind: &str, spec: &Value, policy: &str) -> Result<(), String> {
    match admit(project, kind, spec) {
        Err(refusal) if refusal.contains(&format!("'{policy}'")) => Ok(()),
        other => Err(format!("{kind} {spec}: {other:?}")),
    }
}

/// An Ingress that sends `/x` of `host`, or of every domain, to a Service.
fn ingress(host: Option<&str>) -> Value {
    let mut rule = json!({"http": {"paths": [{
        "path": "/x", "pathType": "Prefix",
        "backend": {"service": {"name": "talker", "port": {"number": 80}}},
    }]}});
    if let Some(host) = host {
        rule["host"] = json!(host);
    }
    json!({ "rules": [rule] })
}

#[test]
#[ignore = "needs an installed Zeabur (cargo xtask e2e)"]
fn a_project_takes_its_own_domain_but_no_system_domain() {
    let project = Project::new("domains");
    let mut with_tls = ingress(Some("shop.localhost"));
    with_tls["tls"] = json!([{"hosts": ["zeabur.localhost"]}]);
    let every = json!({"defaultBackend": {"service": {"name": "talker", "port": {"number": 80}}}});
    for (kind, spec) in [
        ("Ingress", ingress(Some("zeabur.localhost"))),
        ("Ingress", ingress(Some("identity.localhost"))),
        ("Ingress", ingress(None)),
        ("Ingress", ingress(Some("*.localhost"))),
        ("Ingress", with_tls),
        ("Ingress", every),
        ("HTTPRoute", json!({"rules": [{}]})),
        (
            "HTTPRoute",
            json!({"hostnames": ["*.localhost"], "rules": [{}]}),
        ),
    ] {
        refused(&project, kind, &spec, "zeabur-system-hosts").unwrap();
    }
    admit(&project, "Ingress", &ingress(Some("shop.localhost"))).unwrap();
}

/// Zeabur behind an `HTTPRoute`, and behind its Ingress again at the end.
struct BehindHttpRoute<'a>(&'a DevCluster);

impl<'a> BehindHttpRoute<'a> {
    fn new(dev: &'a DevCluster) -> Self {
        let behind = Self(dev);
        dev.cmd("helm", INSTALL)
            .args(["upgrade", "zeabur", "deploy/chart/zeabur", "-n", "zeabur"])
            .args(["--reuse-values", "--wait", "--timeout=180s"])
            .args(["--set", "ingress.enabled=false,httpRoute.enabled=true"])
            .arg("--set-json")
            .arg(r#"httpRoute.parentRefs=[{"name": "zeabur-e2e", "namespace": "kube-system"}]"#)
            .current_dir(&dev.root)
            .quiet()
            .unwrap();
        behind
    }
}

impl Drop for BehindHttpRoute<'_> {
    fn drop(&mut self) {
        self.0
            .cmd("helm", INSTALL)
            .args(["rollback", "zeabur", "-n", "zeabur"])
            .args(["--wait", "--timeout=180s"])
            .report();
    }
}

#[test]
#[ignore = "needs an installed Zeabur (cargo xtask e2e)"]
fn zeabur_keeps_its_domain_behind_an_http_route() {
    let project = Project::new("http-route");
    let dev = &project.dev;
    let _behind = BehindHttpRoute::new(dev);
    let routes = dev
        .kubectl()
        .args(["-n", "zeabur", "get", "ingress,httproute", "-o", "name"])
        .read()
        .unwrap();
    assert_eq!(routes, "httproute.gateway.networking.k8s.io/zeabur\n");
    for (kind, spec) in [
        ("Ingress", ingress(Some("zeabur.localhost"))),
        (
            "HTTPRoute",
            json!({"hostnames": ["zeabur.localhost"], "rules": [{}]}),
        ),
    ] {
        // A new policy takes a moment to reach kube-apiserver's admission.
        wait_for("the policy", Duration::from_secs(30), || {
            refused(&project, kind, &spec, "zeabur-system-hosts-httproutes")
        })
        .unwrap();
    }
}
