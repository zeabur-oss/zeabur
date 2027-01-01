//! A plan that changes, deletes or rolls back around a ConfigMap or Secret names every workload
//! that reads it: by environment, by a ConfigMap or Secret volume, or by a projected volume. Only
//! an environment reader needs a restart; kubelet updates mounted files in place.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::{Deployment, ReplicaSet};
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

    async fn planned(cluster: &MemoryCluster, changes: &Value) -> Value {
        let (status, planned) = send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({ "changes": changes })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        planned
    }

    /// Given credentials read only through `projected`'s projected volume, when the plan deletes
    /// credentials, then it warns that `projected` still uses it: the pod cannot start without a
    /// required projected source.
    #[tokio::test]
    async fn deleting_a_secret_read_only_through_a_projected_volume_warns_that_it_is_still_used() {
        let cluster = cluster();
        let planned = planned(
            &cluster,
            &json!([{"op": "delete", "resource": {"group": "", "version": "v1",
                "resource": "secrets"}, "name": "credentials"}]),
        )
        .await;
        assert_eq!(
            planned["warnings"],
            json!([{"type": "stillUsed", "target": {"kind": "Secret", "name": "credentials"},
                "workloads": deployments(&["projected"])}]),
            "{planned}"
        );
        assert_eq!(planned["impact"], deployments(&["projected"]), "{planned}");
    }

    /// Given `projected` at release 2, reading configuration only through its projected volume,
    /// when the plan rolls it back to release 1, then it warns that the ConfigMap and Secret keep
    /// their current contents.
    #[tokio::test]
    async fn rolling_back_a_projected_volume_reader_warns_that_configuration_stays() {
        let cluster = cluster();
        let release = |n: u32| -> ReplicaSet {
            serde_json::from_value(json!({
                "metadata": {"name": format!("projected-{n}abcd"), "namespace": "shop",
                    "labels": {"app": "projected"},
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                        "name": "projected", "uid": "u", "controller": true}],
                    "annotations": {"deployment.kubernetes.io/revision": n.to_string()}},
                "spec": {"selector": {"matchLabels": {"app": "projected"}},
                    "template": {"metadata": {"labels": {"app": "projected"}},
                        "spec": {"containers": [{"name": "app",
                            "image": format!("example/app:{n}")}]}}}
            }))
            .unwrap()
        };
        cluster.update(|s| {
            let projected = s
                .objects
                .get_mut("shop")
                .and_then(|o| {
                    o.deployments
                        .iter_mut()
                        .find(|d| d.metadata.name.as_deref() == Some("projected"))
                })
                .unwrap();
            projected.metadata.uid = Some("u".to_owned());
            projected.metadata.annotations = Some(BTreeMap::from([(
                "deployment.kubernetes.io/revision".to_owned(),
                "2".to_owned(),
            )]));
            s.replica_sets
                .insert("shop".to_owned(), vec![release(1), release(2)]);
        });
        let planned = planned(
            &cluster,
            &json!([{"op": "rollback",
                "workload": {"kind": "Deployment", "name": "projected"}, "revision": 1}]),
        )
        .await;
        assert_eq!(
            planned["warnings"],
            json!([{"type": "configNotRolledBack",
                "workload": {"kind": "Deployment", "name": "projected"}}]),
            "{planned}"
        );
    }
}
