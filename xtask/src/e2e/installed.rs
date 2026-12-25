//! What an installed Zeabur promises, checked from outside with `kubectl` and `zeaburctl`, as a
//! person or their automation uses them. `cargo xtask e2e` runs these tests on the development
//! cluster, where the browser tests have run. They run at the same time, so each has a project of
//! its own.

mod builds;
mod domains;
mod rights;
mod tokens;

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::NamedTempFile;

use crate::dev_cluster::DevCluster;
use crate::process::{Cmd, QUICK, wait_for};

/// A project, deleted at the end with what Zeabur Builder keeps for it.
#[derive(Debug)]
struct Project {
    dev: DevCluster,
    name: String,
}

impl Project {
    fn new(purpose: &str) -> Self {
        let project = Self {
            dev: DevCluster::new(),
            name: format!("zeabur-e2e-{purpose}"),
        };
        project
            .dev
            .apply_object(&json!({
                "apiVersion": "v1", "kind": "Namespace",
                "metadata": {"name": project.name, "labels": {"zeabur.com/project": "true"}},
            }))
            .unwrap();
        project
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let timeout = "--timeout=180s";
        self.dev
            .cmd("kubectl", QUICK * 2)
            .args(["delete", "namespace", &self.name, "--wait", timeout])
            .report();
        self.dev
            .cmd("kubectl", QUICK * 2)
            .args(["-n", "builder-system", "delete", "statefulset"])
            .arg(format!("buildkitd-{}", self.name))
            .args(["--ignore-not-found", "--wait", timeout])
            .attempt();
    }
}

/// An API token with Developer in a project (`docs/reference/api-tokens.mdx`), made as the Members
/// page makes one (`crates/zeabur-api/src/members`) and used on its own.
#[derive(Debug)]
struct ApiToken<'a> {
    project: &'a Project,
    name: String,
    kubeconfig: NamedTempFile,
}

const TOKENS: &str = "zeabur-api-tokens";

impl<'a> ApiToken<'a> {
    fn new(project: &'a Project) -> Self {
        let name = project.name.clone();
        let dev = &project.dev;
        dev.apply_object(&json!({
            "apiVersion": "v1", "kind": "ServiceAccount",
            "metadata": {"name": name, "namespace": TOKENS, "labels": labels(&name)},
            "automountServiceAccountToken": false,
        }))
        .unwrap();
        let token = Self {
            project,
            kubeconfig: NamedTempFile::new().unwrap(),
            name,
        };
        token.bind(Some(&project.name), "zeabur-project-developer");
        token.bind(None, "zeabur-member");
        token.write_kubeconfig();
        // kube-apiserver learns of a new binding from its watch.
        wait_for("the token's role", Duration::from_secs(30), || {
            token
                .kubectl()
                .args(["auth", "can-i", "create", "deployments"])
                .probe()
                .map(drop)
        })
        .unwrap();
        token
    }

    /// Gives the token `role` in `namespace`, or in the whole cluster.
    fn bind(&self, namespace: Option<&str>, role: &str) {
        let kind = namespace.map_or("ClusterRoleBinding", |_| "RoleBinding");
        self.project
            .dev
            .apply_object(&json!({
                "apiVersion": "rbac.authorization.k8s.io/v1", "kind": kind,
                "metadata": {
                    "name": format!("zeabur-api-token-{}", self.name),
                    "namespace": namespace,
                    "labels": labels(&self.name),
                },
                "roleRef": {
                    "apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": role,
                },
                "subjects": [{"kind": "ServiceAccount", "name": self.name, "namespace": TOKENS}],
            }))
            .unwrap();
    }

    /// kube-apiserver's address and CA, and the token, without the admin's certificate.
    fn write_kubeconfig(&self) {
        let dev = &self.project.dev;
        let token = dev
            .kubectl()
            .args(["-n", TOKENS, "create", "token", &self.name])
            .arg("--duration=1h")
            .read()
            .unwrap();
        let admin = dev
            .kubectl()
            .args(["config", "view", "--raw", "--minify", "-o", "json"])
            .read()
            .unwrap();
        let clusters = serde_json::from_str::<Value>(&admin).unwrap()["clusters"].take();
        let config = json!({
            "apiVersion": "v1", "kind": "Config", "clusters": clusters,
            "users": [{"name": "token", "user": {"token": token.trim()}}],
            "contexts": [{"name": "token", "context": {
                "cluster": clusters[0]["name"], "user": "token", "namespace": self.project.name,
            }}],
            "current-context": "token",
        });
        self.kubeconfig
            .as_file()
            .write_all(config.to_string().as_bytes())
            .unwrap();
    }

    /// `program` with the token's kubeconfig only.
    fn cmd(&self, program: impl AsRef<std::ffi::OsStr>, limit: Duration) -> Cmd {
        Cmd::new(program, limit).env("KUBECONFIG", self.kubeconfig.path())
    }

    /// `kubectl` in the project.
    fn kubectl(&self) -> Cmd {
        self.cmd("kubectl", QUICK)
    }

    fn rolled_out(&self, deployment: &str, timeout: Duration) {
        self.cmd("kubectl", timeout + QUICK)
            .args(["rollout", "status"])
            .arg(format!("deployment/{deployment}"))
            .arg(format!("--timeout={}s", timeout.as_secs()))
            .run()
            .inspect_err(|_| self.project.dev.diagnose(&self.project.name))
            .unwrap();
    }
}

impl Drop for ApiToken<'_> {
    fn drop(&mut self) {
        let dev = &self.project.dev;
        dev.kubectl()
            .args(["delete", "rolebindings,clusterrolebindings", "-A", "--wait"])
            .arg("-l")
            .arg(format!("zeabur.com/api-token={}", self.name))
            .report();
        dev.kubectl()
            .args(["-n", TOKENS, "delete", "serviceaccount", &self.name])
            .report();
    }
}

/// `kubectl port-forward` from a free port of this machine.
#[derive(Debug)]
struct Forward {
    kubectl: Child,
    /// It prints a line for each connection, and a closed pipe would end it.
    _output: BufReader<ChildStdout>,
    port: u16,
}

impl Forward {
    fn new(kubeconfig: &Path, project: &Project, target: &str, port: u16) -> Self {
        let mut kubectl = Command::new("kubectl")
            .args(["-n", &project.name, "port-forward", target])
            .arg(format!(":{port}"))
            .env("KUBECONFIG", kubeconfig)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // `Forwarding from 127.0.0.1:41233 -> 80`, once it listens.
        let mut output = BufReader::new(kubectl.stdout.take().unwrap());
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let port = line
            .strip_prefix("Forwarding from 127.0.0.1:")
            .and_then(|rest| rest.split(' ').next()?.parse().ok());
        let mut forward = Self {
            kubectl,
            _output: output,
            port: 0,
        };
        forward.port = port.expect(&line);
        forward
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.kubectl.kill().unwrap();
        self.kubectl.wait().unwrap();
    }
}

fn labels(token: &str) -> Value {
    json!({"app.kubernetes.io/managed-by": "zeabur", "zeabur.com/api-token": token})
}
