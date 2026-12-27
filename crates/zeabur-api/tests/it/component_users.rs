//! What uses an installed component.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    fn cluster(objects: Vec<Value>) -> MemoryCluster {
        MemoryCluster::new(State {
            dynamic: objects
                .into_iter()
                .map(|o| serde_json::from_value(o).unwrap())
                .collect(),
            served: vec![ServedResource::readable(
                "postgresql.cnpg.io",
                "v1",
                "clusters",
                "Cluster",
                true,
            )],
            ..State::default()
        })
    }

    async fn users(cluster: &MemoryCluster, component: &str) -> (StatusCode, Value) {
        let path = format!("/api/v1/cluster/components/{component}/users");
        send(&app(cluster), "GET", &path, None).await
    }

    fn deployment(namespace: &str, name: &str, annotations: &Value) -> Value {
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": namespace, "annotations": annotations},
            "spec": {}
        })
    }

    #[tokio::test]
    async fn a_database_operator_names_the_databases_it_runs() {
        let database = json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db", "namespace": "shop"}, "spec": {}
        });
        let (status, answer) = users(&cluster(vec![database]), "cloudnative-pg").await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(
            answer,
            json!({"known": true, "items": [
                {"namespace": "shop", "name": "db", "kind": "Cluster",
                    "database": {"engine": "postgresql", "provider": "cloudnative-pg", "unmanaged": false}}]})
        );
    }

    #[tokio::test]
    async fn a_component_with_two_kinds_of_users_names_both() {
        for (component, group, kinds) in [
            (
                "keda",
                "keda.sh",
                [("v1alpha1", "ScaledObject"), ("v1alpha1", "ScaledJob")],
            ),
            (
                "keda-http-add-on",
                "http.keda.sh",
                [
                    ("v1beta1", "InterceptorRoute"),
                    ("v1alpha1", "HTTPScaledObject"),
                ],
            ),
            (
                "external-secrets",
                "external-secrets.io",
                [("v1", "ExternalSecret"), ("v1alpha1", "PushSecret")],
            ),
        ] {
            let objects = kinds.map(|(version, kind)| {
                json!({"apiVersion": format!("{group}/{version}"), "kind": kind,
                    "metadata": {"name": "web", "namespace": "shop"}, "spec": {}})
            });
            let cluster = cluster(objects.to_vec());
            cluster.update(|s| {
                s.served = kinds
                    .iter()
                    .map(|(version, kind)| {
                        let resource = format!("{}s", kind.to_lowercase());
                        ServedResource::readable(group, version, &resource, kind, true)
                    })
                    .collect();
            });
            let (_, answer) = users(&cluster, component).await;
            let items = answer["items"].as_array().unwrap();
            for (_, kind) in kinds {
                let expected = json!({"namespace": "shop", "name": "web", "kind": kind});
                assert!(items.contains(&expected), "{component}: {answer}");
            }
        }
    }

    #[tokio::test]
    async fn a_workload_uses_what_its_labels_or_annotations_ask_for() {
        for (component, annotation) in [
            ("reloader", "reloader.stakater.com/auto"),
            ("reloader", "reloader.stakater.com/search"),
            ("reloader", "configmap.reloader.stakater.com/reload"),
            ("keel", "keel.sh/policy"),
        ] {
            let mut pods = deployment("shop", "pods", &json!({}));
            pods["spec"] = json!({"template": {"metadata": {"annotations": {annotation: "true"}}}});
            let cluster = cluster(vec![
                deployment("shop", "asks", &json!({annotation: "true"})),
                deployment("shop", "off", &json!({annotation: "false"})),
                deployment("shop", "other", &json!({"example.com/auto": "true"})),
                pods,
            ]);
            let (_, answer) = users(&cluster, component).await;
            let names: Vec<_> = answer["items"].as_array().unwrap().iter().collect();
            let expected = ["asks", "pods"]
                .map(|name| json!({"namespace": "shop", "name": name, "kind": "Deployment"}));
            assert_eq!(names, expected.iter().collect::<Vec<_>>(), "{annotation}");
        }
    }

    #[tokio::test]
    async fn longhorn_names_the_claims_of_its_classes() {
        let class = |name: &str, provisioner: &str| {
            serde_json::from_value(json!({"metadata": {"name": name}, "provisioner": provisioner}))
                .unwrap()
        };
        let claim = |name: &str, class: &str| {
            serde_json::from_value(json!({"metadata": {"name": name, "namespace": "shop"},
                "spec": {"storageClassName": class}}))
            .unwrap()
        };
        let cluster = cluster(Vec::new());
        cluster.update(|s| {
            s.storage_classes = Some(vec![
                class("longhorn", "driver.longhorn.io"),
                class("local-path", "rancher.io/local-path"),
            ]);
            s.objects.insert(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    persistent_volume_claims: vec![
                        claim("data", "longhorn"),
                        claim("cache", "local-path"),
                    ],
                    ..NamespaceObjects::default()
                },
            );
        });
        let (_, answer) = users(&cluster, "longhorn").await;
        assert_eq!(
            answer["items"],
            json!([{"namespace": "shop", "name": "data", "kind": "PersistentVolumeClaim"}])
        );
    }

    #[tokio::test]
    async fn local_path_uses_the_provisioner_of_its_release_not_the_distributions() {
        let cluster = cluster(Vec::new());
        let id = "local-path-provisioner";
        let class = |name: &str, provisioner: &str, namespace: &str| {
            serde_json::from_value(json!({"metadata": {"name": name, "annotations": {
                "meta.helm.sh/release-name": id, "meta.helm.sh/release-namespace": namespace
            }}, "provisioner": provisioner}))
            .unwrap()
        };
        cluster.update(|s| {
            s.storage_classes = Some(vec![class(
                "local-path",
                "rancher.io/local-path",
                "kube-system",
            )]);
            s.objects.insert(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    persistent_volume_claims: ["local-path", "fast"]
                        .map(|name| {
                            serde_json::from_value(
                                json!({"metadata": {"name": name, "namespace": "shop"},
                        "spec": {"storageClassName": name}}),
                            )
                            .unwrap()
                        })
                        .to_vec(),
                    ..NamespaceObjects::default()
                },
            );
        });
        let (_, unknown) = users(&cluster, id).await;
        assert_eq!(unknown, json!({"known": false, "items": []}));
        cluster.update(|s| {
            s.storage_classes.as_mut().unwrap().extend([
                class("first", "example.org/first", id),
                class("installed", "example.org/custom", id),
                class("fast", "example.org/custom", "other"),
            ]);
            let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
            for (name, class, driver) in [
                ("old", "gone", "example.org/first"),
                ("other", "first", "rancher.io/local-path"),
            ] {
                claims.push(
                    serde_json::from_value(json!({
                        "metadata": {"name": name, "namespace": "shop", "annotations": {
                            "volume.kubernetes.io/storage-provisioner": driver
                        }},
                        "spec": {"storageClassName": class}
                    }))
                    .unwrap(),
                );
            }
        });
        let (_, answer) = users(&cluster, id).await;
        assert_eq!(
            answer,
            json!({"known": true, "items": [
            {"namespace": "shop", "name": "fast", "kind": "PersistentVolumeClaim"},
            {"namespace": "shop", "name": "old", "kind": "PersistentVolumeClaim"}]})
        );
        cluster.update(|s| {
            let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
            claims.retain(|claim| claim.metadata.name.as_deref() == Some("old"));
            claims.first_mut().unwrap().metadata.annotations = None;
        });
        let (_, missing) = users(&cluster, id).await;
        assert_eq!(missing, json!({"known": false, "items": []}));
    }

    #[tokio::test]
    async fn no_user_is_not_the_same_as_not_known() {
        let cluster = cluster(Vec::new());
        let (_, none) = users(&cluster, "keda").await;
        assert_eq!(none, json!({"known": true, "items": []}));
        let (_, unknown) = users(&cluster, "traefik").await;
        assert_eq!(unknown, json!({"known": false, "items": []}));
    }

    #[tokio::test]
    async fn a_refused_read_is_no_empty_list() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| {
            s.forbidden_resources.insert("deployments.apps".to_owned());
        });
        let (status, _) = users(&cluster, "reloader").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}
