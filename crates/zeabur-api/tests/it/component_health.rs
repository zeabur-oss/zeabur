//! Whether the installed components serve: from their workloads, whoever installed them.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::DynamicObject;
    use zeabur_kube::memory::{MemoryCluster, State};

    use crate::common::{app, send};

    fn workload(
        kind: &str,
        name: &str,
        labels: &Value,
        spec: &Value,
        status: &Value,
    ) -> DynamicObject {
        serde_json::from_value(json!({
            "apiVersion": "apps/v1", "kind": kind,
            "metadata": {"name": name, "namespace": "tools", "labels": labels},
            "spec": spec, "status": status
        }))
        .unwrap()
    }

    fn velero(replicas: i32, ready: i32) -> DynamicObject {
        workload(
            "Deployment",
            "velero",
            &json!({"app.kubernetes.io/name": "velero"}),
            &json!({"replicas": replicas}),
            &json!({"readyReplicas": ready}),
        )
    }

    fn cluster(workloads: Vec<DynamicObject>) -> MemoryCluster {
        MemoryCluster::new(State {
            dynamic: workloads,
            ..State::default()
        })
    }

    async fn health(cluster: &MemoryCluster) -> Value {
        let (status, list) = send(
            &app(cluster),
            "GET",
            "/api/v1/cluster/components/health",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{list}");
        list["items"].clone()
    }

    #[tokio::test]
    async fn a_component_whose_workload_has_a_ready_replica_serves() {
        assert_eq!(
            health(&cluster(vec![velero(1, 1)])).await,
            json!([{"component": "velero"}])
        );
    }

    #[tokio::test]
    async fn a_component_without_a_ready_replica_is_down_and_names_its_workload() {
        assert_eq!(
            health(&cluster(vec![velero(2, 0)])).await,
            json!([{"component": "velero", "down": {
                "apiVersion": "apps/v1", "kind": "Deployment",
                "namespace": "tools", "name": "velero"}}])
        );
    }

    /// The labels that detect cert-manager are its controller's only.
    #[tokio::test]
    async fn cert_manager_is_down_when_its_webhook_is() {
        let part = |name: &str, component: &str, ready: i32| {
            workload(
                "Deployment",
                name,
                &json!({"app.kubernetes.io/name": name, "app.kubernetes.io/component": component,
                        "app.kubernetes.io/instance": "cert-manager"}),
                &json!({"replicas": 1}),
                &json!({"readyReplicas": ready}),
            )
        };
        let items = health(&cluster(vec![
            part("cert-manager", "controller", 1),
            part("webhook", "webhook", 0),
        ]))
        .await;
        assert_eq!(items[0]["component"], "cert-manager");
        assert_eq!(items[0]["down"]["name"], "webhook");
    }

    #[tokio::test]
    async fn a_component_that_wants_no_replica_is_not_known() {
        assert_eq!(health(&cluster(vec![velero(0, 0)])).await, json!([]));
    }

    #[tokio::test]
    async fn workloads_that_cannot_be_read_are_a_problem_and_not_an_empty_list() {
        let cluster = cluster(vec![velero(1, 1)]);
        cluster.update(|s| {
            s.forbidden_resources.insert("daemonsets.apps".to_owned());
        });
        let (status, problem) = send(
            &app(&cluster),
            "GET",
            "/api/v1/cluster/components/health",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
    }
}
