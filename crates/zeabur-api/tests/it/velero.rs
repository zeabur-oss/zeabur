//! Velero's server, for the tests that read Velero.

/// Runs Velero's server in `namespace`, as its chart installs it.
pub(crate) fn run_velero(state: &mut zeabur_kube::memory::State, namespace: &str) {
    let server = serde_json::from_value(serde_json::json!({
        "metadata": {"name": "velero", "namespace": namespace,
                     "labels": {"app.kubernetes.io/name": "velero"}},
        "spec": {"selector": {}, "template": {"spec": {"containers": [{
            "name": "velero", "args": ["server"],
            "env": [{"name": "VELERO_NAMESPACE",
                     "valueFrom": {"fieldRef": {"fieldPath": "metadata.namespace"}}}]
        }]}}},
        "status": {"availableReplicas": 1, "conditions": [{"type": "Available", "status": "True"}]}
    }))
    .expect("a Deployment");
    state
        .objects
        .entry(namespace.to_owned())
        .or_insert_with(|| zeabur_kube::NamespaceObjects {
            namespace: namespace.to_owned(),
            ..zeabur_kube::NamespaceObjects::default()
        })
        .deployments
        .push(server);
}
