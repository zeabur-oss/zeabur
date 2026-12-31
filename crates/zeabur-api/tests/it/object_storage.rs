//! A project's object storage: an access key limited to some buckets, made and revoked through
//! plans, with what its policy allows; the gateway's refusals are in the cluster e2e.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::{Deployment, StatefulSet};
    use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, Pod};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, SecretSummary, ServedResource};

    use crate::common::{app, send};
    use crate::support::{TestApi, planned_and_applied};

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
            namespaces: vec![
                serde_json::from_value(json!({"metadata": {"name": "lab",
                    "labels": {"zeabur.com/project": "true"}}}))
                .unwrap(),
            ],
            served,
            dynamic: vec![
                object(json!({
                    "apiVersion": API, "kind": "Seaweed",
                    "metadata": {"name": "files", "namespace": "lab", "resourceVersion": "1"},
                    "spec": {"s3": {"replicas": 1}}
                })),
                object(json!({
                    "apiVersion": API, "kind": "S3Credentials",
                    "metadata": {"name": "files-app", "namespace": "lab", "resourceVersion": "1"},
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
        let store = &stores(&app(&cluster)).await["items"][0];
        let pods: Vec<_> = store["pods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| &p["name"])
            .collect();
        assert_eq!(pods, ["files-filer-0", "files-volume-0"]);
        assert_eq!(store["claims"], json!(["data-files-volume-0"]));
    }

    /// The object storage in the project's document.
    async fn stores(app: &axum::Router) -> Value {
        let (status, mut found) = send(app, "GET", "/api/v1/projects/lab", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        found["objectStorage"].take()
    }

    async fn keys(app: &axum::Router) -> Vec<Value> {
        stores(app).await["items"][0]["keys"]
            .as_array()
            .unwrap()
            .clone()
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

    const GROUP: &str = "seaweed.seaweedfs.com";

    fn planned(resource: &str, name: &str) -> Value {
        json!([{"op": "delete", "name": name, "owned": true,
            "resource": {"group": GROUP, "version": "v1", "resource": resource}}])
    }

    async fn plan(cluster: &MemoryCluster, changes: &Value) -> (StatusCode, Value) {
        let body = json!({"changes": changes});
        send(
            &app(cluster),
            "POST",
            "/api/v1/projects/lab/plan",
            Some(&body),
        )
        .await
    }

    /// `<kind>/<name>` of each object the plan deletes, in order.
    fn deleted(plan: &Value) -> Vec<String> {
        plan["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["write"]["type"] == "delete")
            .map(|o| {
                let of = |field: &str| o["target"][field].as_str().unwrap().to_owned();
                format!("{}/{}", of("kind"), of("name"))
            })
            .collect()
    }

    /// The workloads each `stillUsed` warning of the plan names, by the kind of the deleted object.
    fn still_used(plan: &Value) -> Vec<(String, Vec<String>)> {
        plan["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w["type"] == "stillUsed")
            .map(|w| {
                let names = w["workloads"].as_array().unwrap().iter();
                (
                    w["target"]["kind"].as_str().unwrap().to_owned(),
                    names
                        .map(|w| w["name"].as_str().unwrap().to_owned())
                        .collect(),
                )
            })
            .collect()
    }

    fn bucket(name: &str) -> DynamicObject {
        object(json!({
            "apiVersion": API, "kind": "Bucket",
            "metadata": {"name": format!("files-{name}"), "namespace": "lab",
                         "resourceVersion": "1"},
            "spec": {"seaweedRef": {"name": "files"}, "name": name}
        }))
    }

    fn deployment(name: &str, container: &Value) -> Deployment {
        let mut fields = json!({"name": "app", "image": "example/app:1"});
        fields
            .as_object_mut()
            .unwrap()
            .extend(container.as_object().unwrap().clone());
        serde_json::from_value(json!({
            "metadata": {"name": name, "namespace": "lab"},
            "spec": {"selector": {"matchLabels": {"app": name}},
                     "template": {"metadata": {"labels": {"app": name}},
                                  "spec": {"containers": [fields]}}}
        }))
        .unwrap()
    }

    fn key(variable: &str, secret: &str) -> Value {
        json!({"env": [{"name": variable, "valueFrom":
            {"secretKeyRef": {"name": secret, "key": "accessKey"}}}]})
    }

    fn with_services(cluster: &MemoryCluster, deployments: Vec<Deployment>) {
        cluster.update(|state| {
            let objects =
                state
                    .objects
                    .entry("lab".to_owned())
                    .or_insert_with(|| NamespaceObjects {
                        namespace: "lab".to_owned(),
                        ..NamespaceObjects::default()
                    });
            objects.deployments = deployments;
        });
    }

    /// A store with a bucket, the key of services, a key for `media`, and services that use them.
    async fn in_use() -> MemoryCluster {
        let cluster = store();
        cluster.update(|state| state.dynamic.push(bucket("media")));
        planned_and_applied(&app(&cluster), "lab", reader()).await;
        with_services(
            &cluster,
            vec![
                deployment("api", &key("S3_ACCESS_KEY_ID", "files-app")),
                deployment(
                    "imports",
                    &json!({"envFrom": [{"secretRef": {"name": "files-cdn"}}]}),
                ),
                deployment("other", &key("TOKEN", "other")),
                deployment(
                    "public",
                    &json!({"env": [{"name": "ASSETS", "value": "http://files-s3.lab.svc:8333"}]}),
                ),
            ],
        );
        cluster
    }

    #[tokio::test]
    async fn revoking_a_key_names_the_services_that_lose_it() {
        let cluster = in_use().await;
        let (status, plan) = plan(&cluster, &planned("s3credentials", "files-cdn")).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            deleted(&plan),
            [
                "S3Credentials/files-cdn",
                "S3PolicyBinding/files-cdn",
                "S3Policy/files-cdn",
                "S3Identity/files-cdn"
            ]
        );
        assert_eq!(
            still_used(&plan),
            [("S3Credentials".to_owned(), vec!["imports".to_owned()])]
        );
    }

    /// Given a key that was made again or changed since the person saw it, when they revoke the one
    /// they saw, then the plan is refused.
    #[tokio::test]
    async fn a_key_that_is_no_longer_the_one_seen_is_not_revoked() {
        let cluster = in_use().await;
        for seen in ["uid", "resourceVersion"] {
            let mut changes = planned("s3credentials", "files-cdn");
            changes[0][seen] = json!("earlier");
            let (status, plan) = plan(&cluster, &changes).await;
            assert_eq!(status, StatusCode::CONFLICT, "{seen}: {plan}");
        }
    }

    #[tokio::test]
    async fn a_key_that_stays_in_the_store_is_not_revoked() {
        let cluster = in_use().await;
        cluster.update(|state| {
            let cdn = state
                .dynamic
                .iter_mut()
                .find(|o| {
                    o.metadata.name.as_deref() == Some("files-cdn")
                        && o.data["spec"].get("identityRef").is_some()
                })
                .unwrap();
            cdn.data["spec"]["reclaimPolicy"] = json!("Retain");
        });
        let (status, problem) = plan(&cluster, &planned("s3credentials", "files-cdn")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("reclaimPolicy"),
            "{problem}"
        );
    }

    /// Given a person who may not list keys or stores, when they revoke a key, then the plan is
    /// refused: whether the store keeps the key is not known.
    #[tokio::test]
    async fn a_key_whose_store_cannot_be_read_is_not_revoked() {
        for resource in ["s3credentials", "seaweeds"] {
            let cluster = in_use().await;
            let resource = format!("{resource}.{GROUP}");
            cluster.update(|state| {
                state.forbidden_in_namespaces.insert(resource.clone());
            });
            let (status, problem) = plan(&cluster, &planned("s3credentials", "files-cdn")).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        }
    }

    /// Given a key of a store in another project and no store in its own, when a person revokes it,
    /// then the plan is refused: that store may keep the key.
    #[tokio::test]
    async fn a_key_of_a_store_in_another_project_is_not_revoked() {
        let cluster = in_use().await;
        cluster.update(|state| {
            state
                .dynamic
                .retain(|o| o.metadata.name.as_deref() != Some("files"));
        });
        let (status, problem) = plan(&cluster, &planned("s3credentials", "files-cdn")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    }

    #[tokio::test]
    async fn a_store_or_a_key_is_deleted_on_its_own() {
        let cluster = in_use().await;
        for (resource, name) in [("seaweeds", "files"), ("s3credentials", "files-cdn")] {
            let mut changes = planned(resource, name);
            let another = json!({"op": "delete", "name": "imports",
                "resource": {"group": "apps", "version": "v1", "resource": "deployments"}});
            changes.as_array_mut().unwrap().push(another);
            let (status, problem) = plan(&cluster, &changes).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
        }
    }

    #[tokio::test]
    async fn deleting_a_store_takes_all_its_objects_and_names_the_services_that_use_it() {
        let cluster = in_use().await;
        let (status, plan) = plan(&cluster, &planned("seaweeds", "files")).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            deleted(&plan),
            [
                "Bucket/files-media",
                "S3Credentials/files-app",
                "S3Credentials/files-cdn",
                "S3Identity/files-cdn",
                "S3Policy/files-cdn",
                "S3PolicyBinding/files-cdn",
                "Seaweed/files"
            ]
        );
        let warnings = plan["warnings"].as_array().unwrap();
        let said = warnings.iter().any(|w| {
            w["type"] == "deletesOwned"
                && w["objects"]
                    .as_array()
                    .unwrap()
                    .contains(&json!({"kind": "Bucket", "name": "files-media"}))
        });
        assert!(said, "{plan}");
        assert_eq!(
            still_used(&plan),
            [(
                "Seaweed".to_owned(),
                ["api", "imports", "public"].map(str::to_owned).to_vec()
            )]
        );
    }

    #[tokio::test]
    async fn a_deletion_says_what_it_could_not_read() {
        let cluster = in_use().await;
        cluster.update(|state| {
            for resource in ["buckets.seaweed.seaweedfs.com", "deployments.apps"] {
                state.forbidden_resources.insert(resource.to_owned());
                state.forbidden_in_namespaces.insert(resource.to_owned());
            }
        });
        let (status, answer) = plan(&cluster, &planned("seaweeds", "files")).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let unread = answer["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["type"] == "usersUnread")
            .unwrap_or_else(|| panic!("{answer}"));
        assert_eq!(
            unread["resources"],
            json!(["buckets.seaweed.seaweedfs.com", "deployments.apps"])
        );
    }

    #[tokio::test]
    async fn a_database_does_not_take_the_secret_of_a_key_for_its_password() {
        let changes = json!([{"op": "create", "object": {
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "files"},
            "spec": {"instances": 1, "storage": {"size": "1Gi"},
                     "bootstrap": {"initdb": {"database": "app", "owner": "app"}}}
        }}]);
        let secret_of = |api: &str, kind: &str, name: &str| {
            let cluster = store();
            let secret = json!({"metadata": {"name": "files-app", "namespace": "lab",
                "ownerReferences": [{"apiVersion": api, "kind": kind, "name": name, "uid": "u",
                    "controller": true}]}});
            cluster.update(|state| {
                state.served.push(ServedResource::readable(
                    "postgresql.cnpg.io",
                    "v1",
                    "clusters",
                    "Cluster",
                    true,
                ));
                state.objects.insert(
                    "lab".to_owned(),
                    NamespaceObjects {
                        namespace: "lab".to_owned(),
                        secrets: vec![SecretSummary {
                            secret: serde_json::from_value(secret).unwrap(),
                            key_count: 2,
                        }],
                        ..NamespaceObjects::default()
                    },
                );
            });
            cluster
        };
        let key = secret_of(API, "S3Credentials", "files-app");
        let (status, problem) = plan(&key, &changes).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        let detail = problem["detail"].as_str().unwrap();
        assert!(detail.contains("Secret files-app"), "{problem}");

        // As after an apply that stopped once the operator had made the Secret.
        let own = secret_of("postgresql.cnpg.io/v1", "Cluster", "files");
        let (status, answer) = plan(&own, &changes).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }

    #[tokio::test]
    async fn a_key_that_failed_does_not_connect_services_to_the_secret_of_a_database() {
        let cluster = store();
        cluster.update(|state| {
            state.dynamic[1].data["status"] = json!({"phase": "Failed"});
        });
        let app = app(&cluster);
        let found = &keys(&app).await[0];
        assert_eq!(found["phase"], "Failed");
        assert_eq!(found.get("secret"), None, "{found}");
    }

    #[tokio::test]
    async fn a_store_names_the_services_that_use_it_and_their_variables() {
        let cluster = in_use().await;
        let store = &stores(&app(&cluster)).await["items"][0];
        let part = |variable: &str| json!([{"container": "app", "variables": [variable]}]);
        let reader = |name: &str, parts: Value| json!({"workload": {"kind": "Deployment", "name": name}, "parts": parts});
        assert_eq!(
            store["readers"],
            json!([
                reader("api", part("S3_ACCESS_KEY_ID")),
                reader("imports", json!([])),
                reader("public", part("ASSETS")),
            ])
        );
    }

    #[tokio::test]
    async fn a_store_is_shown_with_what_could_be_read_of_it() {
        let cluster = in_use().await;
        cluster.update(|state| {
            let policies = "s3policies.seaweed.seaweedfs.com".to_owned();
            state.forbidden_resources.insert(policies.clone());
            state.forbidden_in_namespaces.insert(policies);
        });
        let found = stores(&app(&cluster)).await;
        assert_eq!(found.get("error"), None, "{found}");
        let store = &found["items"][0];
        assert_eq!(store["connection"]["secretName"], "files-app");
        assert_eq!(store["keys"][1]["revocation"]["type"], "unread");
        assert_eq!(store["errors"][0]["reason"], "Forbidden", "{store}");
    }

    #[tokio::test]
    async fn the_parts_of_a_store_are_read_once_and_only_when_there_is_one() {
        let reads = async |cluster: &MemoryCluster| {
            let recorded = zeabur_kube::recording::Recording::new(cluster.clone());
            let (status, answer) = send(
                &TestApi::new(&recorded).router(),
                "GET",
                "/api/v1/projects/lab",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            let calls = recorded.tally();
            calls
                .into_iter()
                .filter(|(call, _)| call.contains(GROUP))
                .collect::<Vec<_>>()
        };
        let cluster = in_use().await;
        let document = reads(&cluster).await;
        assert!(document.iter().any(|(call, _)| call.contains("s3policies")));
        for (call, times) in &document {
            assert_eq!(*times, 1, "{call}");
        }
        cluster.update(|state| state.dynamic.clear());
        let document = reads(&cluster).await;
        assert!(
            document.iter().all(|(call, _)| call.contains("seaweeds.")),
            "{document:?}"
        );
    }
}
