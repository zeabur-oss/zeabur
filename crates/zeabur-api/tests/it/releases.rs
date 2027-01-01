//! Releases, storage and Secret edits through plan and apply, against an in-memory cluster.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use json_patch::PatchOperation;
    use json_patch::jsonptr::PointerBuf;
    use serde_json::{Value, from_value, json};
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, WriteBody};

    use crate::common::{app, send};
    use crate::support::planned_and_applied;

    fn owner(kind: &str, name: &str) -> Value {
        json!([{"apiVersion": "apps/v1", "kind": kind, "name": name, "uid": "u", "controller": true}])
    }

    pub(crate) fn cluster() -> MemoryCluster {
        let namespace: Namespace = from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        let web = json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "shop", "uid": "u", "resourceVersion": "41",
                         "annotations": {"deployment.kubernetes.io/revision": "2"}},
            "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "web"}},
                "template": {"metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{"name": "app", "image": "example/web:2",
                        "ports": [{"containerPort": 8080}]}]}}}
        });
        let rs = |n: u32, image: &str| {
            from_value(json!({
                "metadata": {"name": format!("web-{n}"), "namespace": "shop",
                             "labels": {"app": "web"}, "ownerReferences": owner("Deployment", "web"),
                             "annotations": {"deployment.kubernetes.io/revision": n.to_string()}},
                "spec": {"selector": {"matchLabels": {"app": "web"}},
                         "template": {"metadata": {"labels": {"app": "web", "pod-template-hash": "h"}},
                                      "spec": {"containers": [{"name": "app", "image": image}]}}},
                "status": {"replicas": 1, "readyReplicas": 1}
            }))
            .unwrap()
        };
        let claim = json!({
            "apiVersion": "v1", "kind": "PersistentVolumeClaim",
            "metadata": {"name": "uploads", "namespace": "shop", "resourceVersion": "9"},
            "spec": {"accessModes": ["ReadWriteOnce"], "storageClassName": "local-path",
                     "resources": {"requests": {"storage": "1Gi"}}}
        });
        let class = json!({"metadata": {"name": "local-path",
            "annotations": {"storageclass.kubernetes.io/is-default-class": "true"}},
            "provisioner": "rancher.io/local-path", "allowVolumeExpansion": true});
        let secret = json!({"apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": "web-secret", "namespace": "shop", "resourceVersion": "13"}, "type": "Opaque"});
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec!["developers".to_owned()],
                ..Identity::default()
            },
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![from_value(web).unwrap()],
                    persistent_volume_claims: vec![from_value(claim).unwrap()],
                    secrets: vec![zeabur_kube::SecretSummary {
                        secret: from_value(secret).unwrap(),
                        key_count: 2,
                    }],
                    ..NamespaceObjects::default()
                },
            )]),
            secret_values: BTreeMap::from([(
                "shop/web-secret".to_owned(),
                BTreeMap::from([
                    ("password".to_owned(), b"hunter2".to_vec()),
                    ("user".to_owned(), b"admin".to_vec()),
                ]),
            )]),
            replica_sets: BTreeMap::from([(
                "shop".to_owned(),
                vec![rs(1, "example/web:1"), rs(2, "example/web:2")],
            )]),
            storage_classes: Some(vec![from_value(class).unwrap()]),
            ..State::default()
        })
    }

    /// Plans `changes`, applies the plan, and returns the plan and the writes made.
    async fn plan_and_apply(cluster: &MemoryCluster, changes: Value) -> (Value, Vec<WriteBody>) {
        let planned = planned_and_applied(&app(cluster), "shop", changes).await;
        let writes = cluster
            .inspect(|s| s.writes.iter().map(|w| w.body.clone()).collect())
            .unwrap();
        (planned, writes)
    }

    #[tokio::test]
    async fn releases_list_the_replica_sets_newest_first() {
        let (status, body) = send(
            &app(&cluster()),
            "GET",
            "/api/v1/projects/shop/services/deployment/web/releases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0]["revision"].clone(), items[0]["current"].clone()),
            (json!(2), json!(true))
        );
        assert_eq!(items[1]["images"], json!(["example/web:1"]));
        assert!(
            items[1]["template"]["metadata"]["labels"]
                .get("pod-template-hash")
                .is_none()
        );
        let (status, _) = send(
            &app(&cluster()),
            "GET",
            "/api/v1/projects/shop/services/deployment/none/releases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// `shop` with a StatefulSet `db` beside the Deployment, each with two releases.
    fn with_a_database() -> MemoryCluster {
        let cluster = cluster();
        let template = |image: &str| {
            json!({"metadata": {"labels": {"app": "db"}},
                   "spec": {"containers": [{"name": "db", "image": image}]}})
        };
        let db = json!({
            "apiVersion": "apps/v1", "kind": "StatefulSet",
            "metadata": {"name": "db", "namespace": "shop", "uid": "u", "resourceVersion": "51"},
            "spec": {"replicas": 1, "serviceName": "db",
                     "selector": {"matchLabels": {"app": "db"}}, "template": template("example/db:2")},
            "status": {"replicas": 1, "updateRevision": "db-2"}
        });
        let revision = |n: u32| {
            from_value(json!({
                "metadata": {"name": format!("db-{n}"), "namespace": "shop",
                             "labels": {"app": "db"}, "ownerReferences": owner("StatefulSet", "db")},
                "revision": n,
                "data": {"spec": {"template": template(&format!("example/db:{n}"))}}
            }))
            .unwrap()
        };
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.stateful_sets.push(from_value(db).unwrap());
            s.controller_revisions
                .insert("shop".to_owned(), vec![revision(1), revision(2)]);
        });
        cluster
    }

    /// Every read of a workload's history asks for its own kind only.
    #[tokio::test]
    async fn a_workloads_history_takes_the_right_to_its_own_kind_only() {
        for (kind, name, other) in [
            ("Deployment", "web", "controllerrevisions.apps"),
            ("StatefulSet", "db", "replicasets.apps"),
        ] {
            let cluster = with_a_database();
            cluster.update(|s| {
                s.forbidden_in_namespaces.insert(other.to_owned());
            });
            let service = format!("/api/v1/projects/shop/services/{kind}/{name}");
            let get = async |path: &str| {
                let (status, body) = send(&app(&cluster), "GET", path, None).await;
                assert_eq!(status, StatusCode::OK, "{path}: {body}");
                body
            };
            let releases = get(&format!("{service}/releases")).await;
            assert_eq!(releases["items"][1]["revision"], 1, "{releases}");
            let rollout = get(&format!("{service}/rollout")).await;
            assert_eq!(rollout["revision"], 2, "{rollout}");
            let timeline = get(&format!("{service}/timeline")).await;
            let of_project = format!("/api/v1/projects/shop/timeline?workload={kind}/{name}");
            let of_project = get(&of_project).await;
            // The project's own read lists ReplicaSets, whichever service is asked for.
            if kind == "Deployment" {
                for read in [&rollout, &timeline, &of_project] {
                    assert_eq!(read["errors"], json!([]));
                }
            }
            let (_, writes) = plan_and_apply(
                &cluster,
                json!([{"op": "rollback", "workload": {"kind": kind, "name": name}, "revision": 1}]),
            )
            .await;
            assert_eq!(writes.len(), 1, "{kind}");
        }
    }

    #[tokio::test]
    async fn a_refused_history_names_the_right_it_takes() {
        for (service, resource) in [
            ("deployment/web", "replicasets"),
            ("statefulset/db", "controllerrevisions"),
        ] {
            let cluster = with_a_database();
            cluster.update(|s| {
                s.forbidden_in_namespaces.insert(format!("{resource}.apps"));
            });
            let path = format!("/api/v1/projects/shop/services/{service}/releases");
            let (status, body) = send(&app(&cluster), "GET", &path, None).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
            assert_eq!(body["denied"]["resource"], resource, "{body}");
        }
    }

    #[tokio::test]
    async fn a_claim_grows_when_its_class_allows_it() {
        let cluster = cluster();
        let (_, writes) = plan_and_apply(
            &cluster,
            json!([{"op": "expandVolume", "claim": "uploads", "size": "5Gi"}]),
        )
        .await;
        let [WriteBody::JsonPatch(operations)] = writes.as_slice() else {
            panic!("one patch: {writes:?}");
        };
        assert_eq!(
            json!(operations),
            json!([
                {"op": "test", "path": "/metadata/uid", "value": "uid-PersistentVolumeClaim-shop-uploads"},
                {"op": "test", "path": "/metadata/resourceVersion", "value": "9"},
                {"op": "replace", "path": "/spec/resources/requests/storage", "value": "5Gi"}
            ])
        );
    }

    #[tokio::test]
    async fn a_new_volume_creates_its_claim_before_mounting_it() {
        let cluster = cluster();
        let (_, writes) = plan_and_apply(
            &cluster,
            json!([{"op": "addVolume", "workload": {"kind": "Deployment", "name": "web"},
                    "volume": {"name": "cache", "size": "2Gi", "mountPath": "/cache"}}]),
        )
        .await;
        assert!(
            matches!(&writes[0], WriteBody::Create(body) if body["kind"] == "PersistentVolumeClaim")
        );
        assert!(matches!(&writes[1], WriteBody::JsonPatch(_)));
    }

    /// The plan of a Secret's YAML edit carries the values typed and none read from the cluster:
    /// its write sends the changed value as `stringData` and tests no value under `data`.
    #[tokio::test]
    async fn a_secret_yaml_edit_shows_no_value_in_the_plan() {
        let cluster = cluster();
        let yaml = "apiVersion: v1\nkind: Secret\nmetadata: {name: web-secret}\ntype: Opaque\n\
                    data:\n  password: aHVudGVyMw==\n  user: YWRtaW4=\n";
        let (planned, writes) = plan_and_apply(
            &cluster,
            json!([{"op": "edit", "resource": {"group": "", "version": "v1", "resource": "secrets"},
                    "name": "web-secret", "yaml": yaml}]),
        )
        .await;
        let [WriteBody::JsonPatch(operations)] = writes.as_slice() else {
            panic!("one patch: {writes:?}");
        };
        let text = json!(operations).to_string();
        let data = PointerBuf::parse("/data").unwrap();
        assert!(
            operations.contains(&zeabur_plan::json::add(
                "/stringData",
                json!({"password": "hunter3"})
            )),
            "{text}"
        );
        let shown = planned.to_string();
        for value in ["aHVudGVyMg==", "hunter2"] {
            assert!(
                !shown.contains(value),
                "the plan shows a value read: {shown}"
            );
        }
        assert!(
            operations
                .iter()
                .all(|op| !matches!(op, PatchOperation::Test(op) if op.path.starts_with(&data))),
            "{text}"
        );
    }

    /// A value that is not text stays in `data`, and the plan still lists its key as changed,
    /// without the value read.
    #[tokio::test]
    async fn a_secret_yaml_edit_lists_a_changed_binary_value() {
        let cluster = cluster();
        let yaml = "apiVersion: v1\nkind: Secret\nmetadata: {name: web-secret}\ntype: Opaque\n\
                    data:\n  password: /w==\n  user: YWRtaW4=\n";
        let (planned, writes) = plan_and_apply(
            &cluster,
            json!([{"op": "edit", "resource": {"group": "", "version": "v1", "resource": "secrets"},
                    "name": "web-secret", "yaml": yaml}]),
        )
        .await;
        let [WriteBody::JsonPatch(operations)] = writes.as_slice() else {
            panic!("one patch: {writes:?}");
        };
        assert!(
            operations.iter().any(|op| op.path() == "/data/password"),
            "{operations:?}"
        );
        let changes = &planned["objects"][0]["changes"];
        assert!(
            changes
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["path"] == "data.password"),
            "{changes}"
        );
        assert!(!planned.to_string().contains("aHVudGVyMg=="), "{planned}");
    }

    #[tokio::test]
    async fn adding_a_secret_key_requires_a_free_name() {
        let cluster = cluster();
        let add = |key: &str| {
            json!([{"op":"data","kind":"Secret","name":"web-secret",
            "changes":[{"op":"add","key":key,"value":"new"}]}])
        };
        let (status, body) = send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes":add("user")})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        plan_and_apply(&cluster, add("mode")).await;
    }

    /// A Secret's key changes are one JSON patch that sets `stringData` and removes keys of
    /// `data`, after a test of the version read. The plan's result and changes come from the
    /// server's dry run, and the plan shows no value: neither those stored nor those the dry run
    /// answers.
    #[tokio::test]
    async fn a_secret_key_edit_shows_the_dry_run_without_values() {
        let cluster = cluster();
        let (planned, writes) = plan_and_apply(
            &cluster,
            json!([{"op": "data", "kind": "Secret", "name": "web-secret", "changes": [
                {"op": "set", "key": "password", "value": "hunter3"},
                {"op": "remove", "key": "user"}]}]),
        )
        .await;
        assert_eq!(
            writes,
            [WriteBody::JsonPatch(
                from_value(json!([
                {"op": "test", "path": "/metadata/uid", "value": "uid-Secret-shop-web-secret"},
                {"op": "test", "path": "/metadata/resourceVersion", "value": "13"},
                {"op": "add", "path": "/stringData", "value": {"password": "hunter3"}},
                {"op": "remove", "path": "/data/user"}]))
                .unwrap()
            )]
        );
        assert_eq!(cluster.inspect(|s| s.secret_reads).unwrap(), 0);
        let object = &planned["objects"][0];
        assert_eq!(
            object["after"]["data"],
            json!({"password": "(hidden)"}),
            "{planned}"
        );
        assert!(object["after"].get("stringData").is_none(), "{planned}");
        let changed: Vec<&str> = object["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["path"].as_str())
            .collect();
        assert_eq!(changed, ["data.password", "data.user"], "{planned}");
        // The write carries the value typed, which the apply sends; nothing else shows a value.
        let mut shown = object.clone();
        shown.as_object_mut().unwrap().remove("write");
        let shown = shown.to_string();
        for value in [
            "aHVudGVyMg==",
            "hunter2",
            "aHVudGVyMw==",
            "hunter3",
            "YWRtaW4=",
            "admin",
        ] {
            assert!(!shown.contains(value), "the plan shows a value: {shown}");
        }
    }

    /// A plan the planner refuses because the object cannot take the change answers `422` with a
    /// problem document (RFC 9457); the web client tells its refusals apart by that status.
    #[tokio::test]
    async fn a_refused_plan_is_a_422_problem_and_writes_nothing() {
        let cluster = cluster();
        let (status, problem) = send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "edit", "resource": {"group": "", "version": "v1", "resource": "pods"},
                "name": "web-1", "yaml": "apiVersion: v1\nkind: Pod\nmetadata: {name: web-1}\n"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["status"], 422, "{problem}");
        assert_eq!(problem["kind"], "refused", "{problem}");
        assert!(
            problem["type"].is_string() && problem["detail"].is_string(),
            "{problem}"
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }
}
