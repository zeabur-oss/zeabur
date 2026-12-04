//! Where Velero works: the namespace its server reads and writes its objects in.
//!
//! Kubernetes does not record where an operator runs, and Velero publishes nothing about it. The
//! server takes its namespace from its `--namespace` (`-n`) argument, else from the
//! `VELERO_NAMESPACE` environment variable, else `velero` [velero-factory]. The chart sets
//! `VELERO_NAMESPACE` to the Pod's own namespace and adds `--namespace` from
//! `configuration.namespace` [velero-chart]. So Zeabur reads that rule from the server's
//! Deployment, which carries the chart's `app.kubernetes.io/name` label or the `component` label
//! of `velero install` [velero-install].
//!
//! [velero-factory]: https://github.com/vmware-tanzu/velero/blob/main/pkg/client/factory.go
//! [velero-chart]: https://github.com/vmware-tanzu/helm-charts/blob/main/charts/velero/templates/deployment.yaml
//! [velero-install]: https://github.com/vmware-tanzu/velero/blob/main/pkg/install/resources.go

use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::core::v1::{Container, EnvVar};

/// The labels of Velero's server Deployment, the chart's and `velero install`'s.
pub const LABELS: [(&str, &str); 2] = [
    ("app.kubernetes.io/name", "velero"),
    ("component", "velero"),
];

/// The namespace when neither the argument nor the variable names one.
pub const DEFAULT: &str = "velero";

/// Whether `deployment` runs `velero server`.
#[must_use]
pub fn runs_server(deployment: &Deployment) -> bool {
    server(deployment).is_some()
}

/// The container that runs `velero server`, and the arguments after `server`.
fn server(deployment: &Deployment) -> Option<(&Container, Vec<&String>)> {
    deployment
        .spec
        .as_ref()?
        .template
        .spec
        .as_ref()?
        .containers
        .iter()
        .find_map(|c| server_flags(c).map(|flags| (c, flags)))
}

/// The flags after `server` in the container's command and arguments together: `server` is the
/// first of them when the image's entrypoint is the binary, else the word after the binary.
fn server_flags(container: &Container) -> Option<Vec<&String>> {
    let mut argv: Vec<&String> = container
        .command
        .iter()
        .flatten()
        .chain(container.args.iter().flatten())
        .collect();
    let at = argv.iter().enumerate().position(|(i, a)| {
        *a == "server"
            && i.checked_sub(1)
                .and_then(|before| argv.get(before))
                .is_none_or(|binary| binary.rsplit('/').next() == Some("velero"))
    })?;
    Some(argv.split_off(at + 1))
}

/// The namespace the Velero server of `deployment` works in; `None` when the Deployment runs no
/// Velero server, or the variable may come from somewhere Zeabur does not read.
#[must_use]
pub fn namespace(deployment: &Deployment) -> Option<String> {
    let (server, flags) = server(deployment)?;
    if let Some(namespace) = argument(&flags) {
        return Some(namespace);
    }
    let Some(variable) = server
        .env
        .iter()
        .flatten()
        .find(|e| e.name == "VELERO_NAMESPACE")
    else {
        // An `envFrom` source may set the variable unless its prefix rules it out.
        return (!server.env_from.iter().flatten().any(|source| {
            "VELERO_NAMESPACE".starts_with(source.prefix.as_deref().unwrap_or_default())
        }))
        .then(|| DEFAULT.to_owned());
    };
    variable_value(variable, deployment.metadata.namespace.as_deref())
}

/// The value of `--namespace`, `--namespace=`, `-n`, `-n=` or `-n<value>`; the last one wins, as
/// with pflag.
fn argument(args: &[&String]) -> Option<String> {
    let mut found = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if *arg == "--namespace" || *arg == "-n" {
            found = args.next().map(|a| (*a).clone());
        } else if let Some(value) = arg.strip_prefix("--namespace=").or_else(|| {
            arg.strip_prefix("-n")
                .map(|attached| attached.strip_prefix('=').unwrap_or(attached))
        }) {
            found = Some(value.to_owned());
        }
    }
    found.filter(|n| !n.is_empty())
}

/// `VELERO_NAMESPACE`: its value, or the Pod's namespace through the downward API.
fn variable_value(variable: &EnvVar, pod_namespace: Option<&str>) -> Option<String> {
    if let Some(value) = &variable.value {
        return Some(if value.is_empty() { DEFAULT } else { value }.to_owned());
    }
    let field = variable.value_from.as_ref()?.field_ref.as_ref()?;
    (field.field_path == "metadata.namespace")
        .then(|| pod_namespace.map(str::to_owned))
        .flatten()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn deployment(container: &serde_json::Value) -> Deployment {
        serde_json::from_value(json!({
            "metadata": {"name": "velero", "namespace": "backup"},
            "spec": {"selector": {}, "template": {"spec": {"containers": [container]}}}
        }))
        .unwrap()
    }

    #[test]
    fn the_chart_works_in_the_pods_namespace() {
        let found = deployment(&json!({
            "name": "velero", "args": ["server", "--uploader-type=kopia"],
            "env": [{"name": "VELERO_NAMESPACE",
                     "valueFrom": {"fieldRef": {"fieldPath": "metadata.namespace"}}}]
        }));
        assert_eq!(namespace(&found).as_deref(), Some("backup"));
    }

    #[test]
    fn the_argument_wins_over_the_variable() {
        let found = deployment(&json!({
            "name": "velero", "args": ["server", "--namespace", "elsewhere"],
            "env": [{"name": "VELERO_NAMESPACE", "value": "backup"}]
        }));
        assert_eq!(namespace(&found).as_deref(), Some("elsewhere"));
        let found = deployment(&json!({"name": "velero", "args": ["server", "-n=other"]}));
        assert_eq!(namespace(&found).as_deref(), Some("other"));
        let found = deployment(&json!({"name": "velero", "args": ["server", "-nattached"]}));
        assert_eq!(namespace(&found).as_deref(), Some("attached"));
    }

    #[test]
    fn without_either_it_is_velero() {
        let found = deployment(&json!({"name": "velero", "args": ["server"]}));
        assert_eq!(namespace(&found).as_deref(), Some("velero"));
    }

    #[test]
    fn a_variable_from_a_config_map_or_no_server_cannot_tell() {
        let found = deployment(&json!({
            "name": "velero", "args": ["server"],
            "env": [{"name": "VELERO_NAMESPACE",
                     "valueFrom": {"configMapKeyRef": {"name": "c", "key": "k"}}}]
        }));
        assert_eq!(namespace(&found), None);
        let found = deployment(&json!({"name": "proxy", "args": ["--port", "80"]}));
        assert_eq!(namespace(&found), None);
    }

    #[test]
    fn the_server_may_be_named_in_the_command() {
        let found = deployment(&json!({
            "name": "velero", "command": ["/velero", "server"], "args": ["-n", "backup2"]
        }));
        assert_eq!(namespace(&found).as_deref(), Some("backup2"));
        let found = deployment(&json!({
            "name": "velero", "command": ["/velero"], "args": ["server"]
        }));
        assert_eq!(namespace(&found).as_deref(), Some("velero"));
    }

    #[test]
    fn a_variable_maybe_from_env_from_cannot_tell() {
        let found = deployment(&json!({
            "name": "velero", "args": ["server"],
            "envFrom": [{"configMapRef": {"name": "velero-env"}}]
        }));
        assert_eq!(namespace(&found), None);
        let found = deployment(&json!({
            "name": "velero", "args": ["server"],
            "envFrom": [{"prefix": "AWS_", "secretRef": {"name": "keys"}}]
        }));
        assert_eq!(namespace(&found).as_deref(), Some("velero"));
    }
}
