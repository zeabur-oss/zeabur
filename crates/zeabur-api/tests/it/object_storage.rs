//! A project's object storage: an access key limited to some buckets, made and revoked through
//! plans, with what its policy allows; the gateway's refusals are in the cluster e2e.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, ServedResource};

    use crate::common::{app, planned_and_applied, send};

    const API: &str = "seaweed.seaweedfs.com/v1";

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn store() -> MemoryCluster {
        let served = [
            ("seaweeds", "Seaweed"),
            ("buckets", "Bucket"),
            ("s3credentials", "S3Credentials"),
            ("s3identities", "S3Identity"),
            ("s3policies", "S3Policy"),
            ("s3policybindings", "S3PolicyBinding"),
        ]
        .into_iter()
        .map(|(resource, kind)| {
            ServedResource::readable("seaweed.seaweedfs.com", "v1", resource, kind, true)
        })
        .collect();
        MemoryCluster::new(State {
            served,
            dynamic: vec![
                object(json!({
                    "apiVersion": API, "kind": "Seaweed",
                    "metadata": {"name": "files", "namespace": "lab"},
                    "spec": {"s3": {"replicas": 1}}
                })),
                object(json!({
                    "apiVersion": API, "kind": "S3Credentials",
                    "metadata": {"name": "files-app", "namespace": "lab"},
                    "spec": {"seaweedRef": {"name": "files"}, "identityRef": {"name": "files-app"}},
                    "status": {"phase": "Ready", "accessKey": "AKAPP"}
                })),
            ],
            ..State::default()
        })
    }

    /// The objects of a key that reads `media`, as the interface plans them.
    fn reader() -> Value {
        let named = |kind: &str, spec: Value| {
            json!({"op": "create", "object": {
                "apiVersion": API, "kind": kind,
                "metadata": {"name": "files-cdn"},
                "spec": spec}})
        };
        let store = json!({"name": "files"});
        json!([
            named("S3Identity", json!({"seaweedRef": store})),
            named(
                "S3Credentials",
                json!({"seaweedRef": store,
                "identityRef": {"name": "files-cdn"}})
            ),
            named(
                "S3Policy",
                json!({"seaweedRef": store, "statements": [
                    {"effect": "Allow", "actions": ["s3:ListBucket", "s3:GetBucketLocation"],
                     "resources": ["media"]},
                    {"effect": "Allow", "actions": ["s3:GetObject"], "resources": ["media/*"]}
                ]})
            ),
            named(
                "S3PolicyBinding",
                json!({"seaweedRef": store,
                "policyRef": {"name": "files-cdn"}, "subjects": [{"kind": "S3Identity", "name": "files-cdn"}]})
            ),
        ])
    }

    async fn keys(app: &axum::Router) -> Vec<Value> {
        let (status, found) = send(app, "GET", "/api/v1/projects/lab/object-storage", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        found["items"][0]["keys"].as_array().unwrap().clone()
    }

    #[tokio::test]
    async fn a_key_limited_to_one_bucket_shows_its_policy_and_goes_when_revoked() {
        let cluster = store();
        let app = app(&cluster);
        planned_and_applied(&app, "lab", reader()).await;

        let found = keys(&app).await;
        let names: Vec<&str> = found.iter().filter_map(|k| k["name"].as_str()).collect();
        assert_eq!(names, ["files-app", "files-cdn"]);
        let cdn = &found[1];
        assert_eq!(cdn["secret"], "files-cdn");
        assert_eq!(
            (&cdn["idField"], &cdn["secretField"]),
            (&json!("accessKey"), &json!("secretKey"))
        );
        assert_eq!(
            cdn["statements"],
            reader()[2]["object"]["spec"]["statements"]
        );
        // No policy limits the store's key, so nothing is claimed about it.
        assert!(found[0].get("statements").is_none(), "{}", found[0]);

        assert_eq!(cdn["revocation"]["type"], "deletes");
        let revoke: Vec<Value> = cdn["revocation"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|object| {
                let resource = match object["kind"].as_str().unwrap() {
                    "S3Credentials" => "s3credentials",
                    "S3PolicyBinding" => "s3policybindings",
                    "S3Policy" => "s3policies",
                    "S3Identity" => "s3identities",
                    kind => panic!("{kind}"),
                };
                json!({"op": "delete", "name": object["name"], "resource":
                    {"group": "seaweed.seaweedfs.com", "version": "v1", "resource": resource}})
            })
            .collect();
        assert_eq!(revoke.len(), 4, "{revoke:?}");
        planned_and_applied(&app, "lab", Value::Array(revoke)).await;
        let names: Vec<String> = keys(&app)
            .await
            .iter()
            .filter_map(|k| k["name"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(names, ["files-app"]);
    }
}
