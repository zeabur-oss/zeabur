//! The claims of the whole cluster against an in-memory cluster: in one list, or namespace by
//! namespace for someone who may not list them all.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, from_value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects};

    use crate::common::{app, send};

    fn namespace(name: &str, claims: impl IntoIterator<Item = String>) -> NamespaceObjects {
        NamespaceObjects {
            namespace: name.to_owned(),
            persistent_volume_claims: claims
                .into_iter()
                .map(|claim| {
                    from_value(json!({"metadata": {"name": claim, "namespace": name}})).unwrap()
                })
                .collect(),
            ..NamespaceObjects::default()
        }
    }

    fn cluster(namespaces: Vec<NamespaceObjects>) -> MemoryCluster {
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                ..Identity::default()
            },
            namespaces: namespaces
                .iter()
                .map(|n| from_value(json!({"metadata": {"name": n.namespace}})).unwrap())
                .collect(),
            objects: namespaces
                .into_iter()
                .map(|n| (n.namespace.clone(), n))
                .collect::<BTreeMap<_, _>>(),
            ..State::default()
        })
    }

    fn two_projects() -> MemoryCluster {
        cluster(vec![
            namespace("blog", ["uploads".to_owned()]),
            namespace("shop", ["data-db-0".to_owned()]),
        ])
    }

    async fn claims(cluster: &MemoryCluster) -> Value {
        let (status, body) = send(&app(cluster), "GET", "/api/v1/cluster/claims", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    fn names(list: &Value) -> Vec<String> {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                format!(
                    "{}/{}",
                    c["namespace"].as_str().unwrap(),
                    c["name"].as_str().unwrap()
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn every_claim_is_listed_in_one_read() {
        let cluster = two_projects();
        // Listing namespace by namespace would be refused: only the whole list may answer.
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("persistentvolumeclaims".to_owned());
        });
        let list = claims(&cluster).await;
        assert_eq!(names(&list), ["blog/uploads", "shop/data-db-0"]);
        assert_eq!(list["partial"], false);
        assert_eq!(list["errors"], json!([]));
    }

    #[tokio::test]
    async fn without_the_cluster_wide_right_the_claims_are_read_project_by_project() {
        let cluster = two_projects();
        cluster.update(|s| {
            s.forbidden_resources
                .insert("persistentvolumeclaims".to_owned());
        });
        let list = claims(&cluster).await;
        assert_eq!(names(&list), ["blog/uploads", "shop/data-db-0"]);
        assert_eq!(list["errors"], json!([]));
    }

    #[tokio::test]
    async fn a_project_that_cannot_be_read_is_left_out_and_named() {
        let cluster = two_projects();
        cluster.update(|s| {
            s.forbidden_resources
                .insert("persistentvolumeclaims".to_owned());
            s.forbidden_namespaces.insert("blog".to_owned());
        });
        let list = claims(&cluster).await;
        assert_eq!(names(&list), ["shop/data-db-0"]);
        assert_eq!(list["errors"].as_array().unwrap().len(), 1, "{list}");
        assert_eq!(list["errors"][0]["code"], 403);
        assert_eq!(list["errors"][0]["denied"]["namespace"], "blog");
    }

    #[tokio::test]
    async fn the_namespaces_of_cluster_components_are_told_from_others() {
        let cluster = cluster(vec![
            namespace("kube-system", ["a".to_owned()]),
            namespace("observability", ["b".to_owned()]),
            namespace("shop", ["c".to_owned()]),
        ]);
        cluster.update(|s| {
            s.namespaces[1].metadata.labels =
                Some([("zeabur.com/platform".to_owned(), "true".to_owned())].into());
        });
        let list = claims(&cluster).await;
        assert_eq!(list["components"], json!(["kube-system", "observability"]));
    }

    #[tokio::test]
    async fn a_list_cut_by_the_bound_says_so() {
        let many = |name: &str| namespace(name, (0..2_600).map(|i| format!("data-{i:04}")));
        let cluster = cluster(vec![many("blog"), many("shop")]);
        let whole = claims(&cluster).await;
        assert_eq!(whole["partial"], true);
        cluster.update(|s| {
            s.forbidden_resources
                .insert("persistentvolumeclaims".to_owned());
        });
        let by_project = claims(&cluster).await;
        assert_eq!(by_project["partial"], true);
        assert_eq!(by_project["items"], whole["items"]);
    }
}
