//! What the interface calls the cluster, in the order the API looks for a name.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::Settings;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, WriteBody};

    use crate::common::send;
    use crate::support::TestApi;

    fn cluster() -> MemoryCluster {
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec![],
                ..Identity::default()
            },
            facts: zeabur_kube::ClusterFacts {
                version: "v1.36.5+k3s1".to_owned(),
                ..zeabur_kube::ClusterFacts::default()
            },
            ..State::default()
        })
    }

    fn in_cluster(name: Option<&str>) -> Settings {
        Settings {
            namespace: Some("zeabur".to_owned()),
            cluster_name: name.map(str::to_owned),
            public_host: Some("zeabur.localhost".to_owned()),
            ..Settings::default()
        }
    }

    async fn call(
        cluster: &MemoryCluster,
        settings: Settings,
        method: &str,
        uri: &str,
        body: Option<&Value>,
    ) -> Value {
        let (status, body) = send(
            &TestApi::new(cluster).with_settings(settings).router(),
            method,
            uri,
            body,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{method} {uri}: {body}");
        body
    }

    async fn named(cluster: &MemoryCluster, settings: Settings) -> (Value, Value) {
        let about = call(cluster, settings, "GET", "/api/v1/cluster", None).await;
        (about["name"].clone(), about["nameSource"].clone())
    }

    #[tokio::test]
    async fn the_public_url_names_the_cluster_when_nothing_else_does() {
        assert_eq!(
            named(&cluster(), in_cluster(None)).await,
            (json!("zeabur.localhost"), json!("address"))
        );
    }

    #[tokio::test]
    async fn the_installs_name_comes_before_the_url_and_a_chosen_one_before_both() {
        let cluster = cluster();
        assert_eq!(
            named(&cluster, in_cluster(Some("shop-prod"))).await,
            (json!("shop-prod"), json!("install"))
        );

        let setting = call(
            &cluster,
            in_cluster(Some("shop-prod")),
            "PUT",
            "/api/v1/settings/cluster-name",
            Some(&json!({"name": "  Shop EU  "})),
        )
        .await;
        assert_eq!(setting["name"], "Shop EU");
        assert_eq!(setting["default"], "shop-prod");
        assert_eq!(setting["storedIn"]["name"], "zeabur-settings");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert!(matches!(&writes[..], [w] if matches!(w.body, WriteBody::Create(_))));
        assert_eq!(
            named(&cluster, in_cluster(Some("shop-prod"))).await,
            (json!("Shop EU"), json!("setting"))
        );

        let setting = call(
            &cluster,
            in_cluster(Some("shop-prod")),
            "PUT",
            "/api/v1/settings/cluster-name",
            Some(&json!({"name": null})),
        )
        .await;
        assert!(setting.get("name").is_none());
        assert_eq!(
            named(&cluster, in_cluster(None)).await,
            (json!("zeabur.localhost"), json!("address"))
        );
    }

    #[tokio::test]
    async fn a_name_is_one_short_line() {
        let cluster = cluster();
        for name in ["", "   ", "a\nb", &"x".repeat(64)] {
            let (status, problem) = send(
                &TestApi::new(&cluster)
                    .with_settings(in_cluster(None))
                    .router(),
                "PUT",
                "/api/v1/settings/cluster-name",
                Some(&json!({"name": name})),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{name:?}: {problem}");
        }
        let (status, _) = send(
            &TestApi::new(&cluster)
                .with_settings(Settings::default())
                .router(),
            "PUT",
            "/api/v1/settings/cluster-name",
            Some(&json!({"name": "dev"})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn local_mode_keeps_the_kubeconfigs_name_as_it_is() {
        let cluster = cluster();
        cluster.update(|s| "k3d-dev".clone_into(&mut s.name));
        assert_eq!(
            named(&cluster, Settings::default()).await,
            (json!("k3d-dev"), json!("kubeconfig"))
        );
    }

    #[tokio::test]
    async fn the_cluster_says_how_new_public_urls_are_made() {
        let settings = Settings {
            domains: zeabur_api::settings::DomainSettings {
                suffixes: vec!["apps.example.com".to_owned()],
                cluster_issuer: Some("letsencrypt".to_owned()),
            },
            ..Settings::default()
        };
        let about = call(&cluster(), settings, "GET", "/api/v1/cluster", None).await;
        assert_eq!(
            about["domains"],
            json!({"suffixes": ["apps.example.com"], "clusterIssuer": "letsencrypt"})
        );
    }
}
