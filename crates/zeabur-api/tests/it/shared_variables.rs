//! A new group of shared variables: a ConfigMap or Secret with the label that lists it in the
//! project, planned as a new object.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};

    use crate::common::{app, send};

    async fn draft(form: &Value) -> (StatusCode, Value) {
        let cluster = MemoryCluster::new(State::default());
        send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/shop/shared-variables/plan",
            Some(form),
        )
        .await
    }

    #[tokio::test]
    async fn a_plain_group_is_a_labelled_config_map() {
        let (status, body) =
            draft(&json!({"name": "common", "kind": "ConfigMap", "values": {"REGION": "tpe"}}))
                .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["changes"],
            json!([{"op": "create", "object": {
                "apiVersion": "v1", "kind": "ConfigMap",
                "metadata": {"name": "common", "labels": {"zeabur.com/shared-variables": "true"}},
                "data": {"REGION": "tpe"}
            }}])
        );
    }

    #[tokio::test]
    async fn a_secret_group_keeps_its_values_as_string_data() {
        let (status, body) =
            draft(&json!({"name": "keys", "kind": "Secret", "values": {"TOKEN": "s3cr3t"}})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let object = &body["changes"][0]["object"];
        assert_eq!(object["kind"], "Secret");
        assert_eq!(object["type"], "Opaque");
        assert_eq!(object["stringData"], json!({"TOKEN": "s3cr3t"}));
        assert_eq!(object.get("data"), None);
    }

    #[tokio::test]
    async fn a_group_without_a_name_or_values_is_refused() {
        let (status, _) =
            draft(&json!({"name": "Not A Name", "kind": "ConfigMap", "values": {"A": "1"}})).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let (status, _) =
            draft(&json!({"name": "common", "kind": "ConfigMap", "values": {}})).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}
