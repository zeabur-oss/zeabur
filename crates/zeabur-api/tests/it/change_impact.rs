//! A plan that changes a ConfigMap or Secret names every workload that reads it: by environment,
//! by a ConfigMap or Secret volume, or by a projected volume. Only an environment reader needs a
//! restart; kubelet updates mounted files in place.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, Secret};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, SecretSummary};

    use crate::common::{app, send};

    fn deployment(name: &str, spec: &Value) -> Deployment {
        serde_json::from_value(json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": "shop", "resourceVersion": "41"},
            "spec": {
                "selector": {"matchLabels": {"app": name}},
                "template": {"metadata": {"labels": {"app": name}}, "spec": spec}
            }
        }))
        .unwrap()
    }

    /// `env` imports `flags`; `projected` mounts `flags` (twice) and `credentials` as one
    /// projected volume; `mounted` mounts `flags` as a ConfigMap volume; `other` reads neither.
    fn cluster() -> MemoryCluster {
        let mounted = |volume: Value| {
            json!({
                "containers": [{"name": "app", "image": "example/app:1",
                    "volumeMounts": [{"name": "config", "mountPath": "/etc/app"}]}],
                "volumes": [volume]
            })
        };
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        let flags: ConfigMap = serde_json::from_value(json!({
            "metadata": {"name": "flags", "namespace": "shop", "resourceVersion": "7"},
            "data": {"BETA": "off"}
        }))
        .unwrap();
        let credentials: Secret = serde_json::from_value(json!({
            "metadata": {"name": "credentials", "namespace": "shop", "resourceVersion": "8"},
            "type": "Opaque"
        }))
        .unwrap();
        let deployments = vec![
            deployment(
                "env",
                &json!({"containers": [{"name": "app", "image": "example/app:1",
                    "envFrom": [{"configMapRef": {"name": "flags"}}]}]}),
            ),
            deployment(
                "projected",
                &mounted(json!({"name": "config", "projected": {"sources": [
                    {"configMap": {"name": "flags"}},
                    {"secret": {"name": "credentials"}},
                    {"configMap": {"name": "flags", "items": [{"key": "BETA", "path": "beta"}]}}
                ]}})),
            ),
            deployment(
                "mounted",
                &mounted(json!({"name": "config", "configMap": {"name": "flags"}})),
            ),
            deployment(
                "other",
                &json!({"containers": [{"name": "app", "image": "example/app:1"}]}),
            ),
        ];
        MemoryCluster::new(State {
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments,
                    config_maps: vec![flags],
                    secrets: vec![SecretSummary {
                        secret: credentials,
                        key_count: 1,
                    }],
                    ..NamespaceObjects::default()
                },
            )]),
            secret_values: BTreeMap::from([(
                "shop/credentials".to_owned(),
                BTreeMap::from([("token".to_owned(), b"secret-token".to_vec())]),
            )]),
            ..State::default()
        })
    }

    async fn plan(cluster: &MemoryCluster, kind: &str, name: &str, key: &str) -> Value {
        let change = json!({"changes": [{"op": "data", "kind": kind, "name": name,
            "changes": [{"op": "set", "key": key, "value": "new"}]}]});
        let (status, planned) = send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&change),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        planned
    }

    fn deployments(names: &[&str]) -> Value {
        names
            .iter()
            .map(|name| json!({"kind": "Deployment", "name": name}))
            .collect()
    }

    #[tokio::test]
    async fn a_configmap_change_names_its_readers_once_and_restarts_only_the_environment_reader() {
        let cluster = cluster();
        let planned = plan(&cluster, "ConfigMap", "flags", "BETA").await;
        assert_eq!(
            planned["impact"],
            deployments(&["env", "mounted", "projected"]),
            "{planned}"
        );
        assert_eq!(
            planned["warnings"],
            json!([{"type": "restartNeeded", "workloads": deployments(&["env"])}]),
            "{planned}"
        );
    }

    #[tokio::test]
    async fn a_secret_read_only_through_a_projected_volume_names_that_workload_without_its_values()
    {
        let cluster = cluster();
        let planned = plan(&cluster, "Secret", "credentials", "token").await;
        assert_eq!(planned["impact"], deployments(&["projected"]), "{planned}");
        assert_eq!(planned["warnings"], json!([]), "{planned}");
        assert_eq!(cluster.inspect(|s| s.secret_reads).unwrap(), 0);
        let shown = planned.to_string();
        for value in ["c2VjcmV0LXRva2Vu", "secret-token"] {
            assert!(!shown.contains(value), "the plan shows a value: {shown}");
        }
    }
}
