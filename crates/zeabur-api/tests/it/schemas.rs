//! The schema of a kind, for the YAML editor: a built-in kind, a custom kind, one the cluster does
//! not have, and a person whom the cluster refuses.

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::http::StatusCode;
    use serde_json::json;
    use zeabur_api::access::SingleCluster;
    use zeabur_kube::memory::{MemoryCluster, State};

    use crate::common::send;

    fn app(state: State) -> axum::Router {
        let cluster = MemoryCluster::new(State {
            definitions: serde_saphyr::from_multiple(include_str!(
                "../../../../fixtures/crds/keda.yaml"
            ))
            .unwrap(),
            ..state
        });
        zeabur_api::router(Arc::new(SingleCluster(Arc::new(cluster))))
    }

    #[tokio::test]
    async fn a_kind_is_answered_as_one_schema() {
        let app = app(State::default());

        let (status, secret) = send(&app, "GET", "/api/v1/schemas/core/v1/Secret", None).await;
        assert_eq!(status, StatusCode::OK, "{secret}");
        assert_eq!(
            secret["properties"]["type"]["type"],
            json!("string"),
            "{secret}"
        );

        let path = "/api/v1/schemas/keda.sh/v1alpha1/ScaledObject";
        let (status, scaled) = send(&app, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{scaled}");
        assert_eq!(
            scaled["x-kubernetes-group-version-kind"],
            json!([{"group": "keda.sh", "version": "v1alpha1", "kind": "ScaledObject"}])
        );
        assert_eq!(
            scaled["properties"]["spec"]["properties"]["scaleTargetRef"]["required"],
            json!(["name"])
        );
        assert_eq!(
            scaled["properties"]["metadata"],
            json!({"$ref": "#/$defs/io.k8s.apimachinery.pkg.apis.meta.v1.ObjectMeta"})
        );

        let path = "/api/v1/schemas/example.com/v1/Widget";
        let (status, problem) = send(&app, "GET", path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
    }

    #[tokio::test]
    async fn a_refused_schema_is_a_refusal() {
        let app = app(State {
            forbidden_resources: ["/openapi/v3".to_owned()].into(),
            ..State::default()
        });

        let (status, problem) = send(&app, "GET", "/api/v1/schemas/apps/v1/Deployment", None).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
    }
}
