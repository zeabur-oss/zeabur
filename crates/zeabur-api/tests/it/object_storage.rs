//! A project's object storage: an access key limited to some buckets, made and revoked through
//! plans, with what its policy allows; the gateway's refusals are in the cluster e2e.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::StatefulSet;
    use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, Pod};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};

    use crate::common::{app, send};
    use crate::support::planned_and_applied;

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

    /// A part of the store as its operator runs it: a StatefulSet, its pod, and the claim made
    /// from its template.
    fn part(container: &str) -> (StatefulSet, Pod, PersistentVolumeClaim) {
        let set = format!("files-{container}");
        let pod = format!("{set}-0");
        let claim = format!("data-{pod}");
        let owned = |name: &str, api: &str, kind: &str, owner: &str| {
            json!({"name": name, "namespace": "lab", "uid": name, "ownerReferences": [
                {"apiVersion": api, "kind": kind, "name": owner, "uid": owner,
                 "controller": true}]})
        };
        let containers = json!([{"name": container}]);
        let set = json!({
            "metadata": owned(&set, API, "Seaweed", "files"),
            "spec": {"selector": {}, "serviceName": set, "template": {
                "spec": {"containers": containers}},
                "volumeClaimTemplates": [{"metadata": {"name": "data"}}]}
        });
        let mounts = json!([{"name": "data", "persistentVolumeClaim": {"claimName": claim}}]);
        let pod = json!({
            "metadata": owned(&pod, "apps/v1", "StatefulSet", &format!("files-{container}")),
            "spec": {"containers": containers, "volumes": mounts}
        });
        let claim = json!({"metadata": {"name": claim, "namespace": "lab", "uid": claim}});
        (
            serde_json::from_value(set).unwrap(),
            serde_json::from_value(pod).unwrap(),
            serde_json::from_value(claim).unwrap(),
        )
    }

    #[tokio::test]
    async fn a_store_names_the_claims_that_hold_its_files() {
        let cluster = store();
        cluster.update(|state| {
            state.dynamic[0].metadata.uid = Some("files".to_owned());
            let (stateful_sets, pods, persistent_volume_claims) =
                ["volume", "filer"].map(part).into_iter().collect();
            state.objects.insert(
                "lab".to_owned(),
                NamespaceObjects {
                    namespace: "lab".to_owned(),
                    stateful_sets,
                    pods,
                    persistent_volume_claims,
                    ..NamespaceObjects::default()
                },
            );
        });
        let (status, found) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/lab/object-storage",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let store = &found["items"][0];
        let pods: Vec<_> = store["pods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| &p["name"])
            .collect();
        assert_eq!(pods, ["files-filer-0", "files-volume-0"]);
        assert_eq!(store["claims"], json!(["data-files-volume-0"]));
    }

    async fn keys(app: &axum::Router) -> Vec<Value> {
        let (status, found) = send(app, "GET", "/api/v1/projects/lab/object-storage", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        found["items"][0]["keys"].as_array().unwrap().clone()
    }

    #[tokio::test]
    async fn a_key_limited_to_one_bucket_is_listed_and_goes_when_revoked() {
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
        // No operator runs here, so the policy is not in effect.
        assert_eq!(cdn["access"], json!({"type": "applying"}));
        // The store's key has no policy of its own name.
        assert_eq!(found[0]["access"], json!({"type": "outside"}));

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
