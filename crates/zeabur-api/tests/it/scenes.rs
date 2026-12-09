//! The API on scenes: objects captured from a real cluster (`fixtures/scenes/`).

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::Value;
    use zeabur_kube::Identity;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_test_support::scene::Scene;

    use crate::common::send;
    use crate::support::TestApi;

    /// The clock the scenes are loaded at and the server reads.
    fn now() -> Timestamp {
        "2026-12-07T09:00:00Z".parse().unwrap()
    }

    fn cluster(name: &str) -> MemoryCluster {
        let scene = Scene::load(name, now()).unwrap();
        let namespace: Namespace = serde_json::from_value(serde_json::json!({
            "metadata": {"name": name, "labels": {"zeabur.com/project": "true"}}
        }))
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec!["admins".to_owned()],
                ..Identity::default()
            },
            namespaces: vec![namespace],
            objects: scene
                .objects
                .into_iter()
                .map(|objects| (objects.namespace.clone(), objects))
                .collect(),
            events: scene.events,
            replica_sets: scene.replica_sets,
            nodes: scene.nodes,
            ..State::default()
        })
    }

    async fn get(cluster: &MemoryCluster, uri: &str) -> Value {
        let app = TestApi::new(cluster).with_clock(now).router();
        let (status, body) = send(&app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        body
    }

    fn service<'a>(project: &'a Value, name: &str) -> &'a Value {
        project["services"]
            .as_array()
            .unwrap()
            .iter()
            .find(|service| service["name"] == name)
            .unwrap_or_else(|| panic!("no service {name}: {project:#}"))
    }

    #[tokio::test]
    async fn a_worker_that_exits_is_diagnosed_as_crash_looping() {
        let project = get(&cluster("crashloop"), "/api/v1/projects/crashloop").await;
        let diagnoses = service(&project, "worker")["diagnoses"].as_array().unwrap();
        assert!(
            diagnoses.iter().any(|d| d["kind"] == "crashLoop"),
            "{diagnoses:#?}"
        );
        assert!(
            service(&project, "web")["diagnoses"]
                .as_array()
                .is_none_or(|d| d.iter().all(|d| d["kind"] != "crashLoop")),
            "{project:#}"
        );
    }

    #[tokio::test]
    async fn a_rolled_back_service_runs_its_first_image_again() {
        let releases = get(
            &cluster("crashloop"),
            "/api/v1/projects/crashloop/services/deployment/web/releases",
        )
        .await;
        let current = releases["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|release| release["current"] == true)
            .unwrap_or_else(|| panic!("no current release: {releases:#}"));
        assert_eq!(current["images"][0], "nginx:1.27-alpine", "{releases:#}");
    }
}
