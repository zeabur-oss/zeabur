//! A rollout's progress against an in-memory cluster: a new pod in a crash loop makes it stuck,
//! with the plan that rolls back.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, from_value, json};
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects};

    use crate::common::{app, send};

    fn rs(n: u32, ready: i32) -> Value {
        replica_set(n, ready, &format!("example/web:{n}"))
    }

    fn replica_set(n: u32, ready: i32, image: &str) -> Value {
        json!({
            "metadata": {"name": format!("web-{n}abcd"), "namespace": "shop",
                "uid": format!("web-{n}abcd-uid"), "labels": {"app": "web"},
                "creationTimestamp": format!("2026-10-0{n}T08:00:00Z"),
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment", "name": "web",
                    "uid": "u", "controller": true}],
                "annotations": {"deployment.kubernetes.io/revision": n.to_string()}},
            "spec": {"selector": {"matchLabels": {"app": "web"}},
                "template": {"metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{"name": "app", "image": image}]}}},
            "status": {"replicas": 1, "readyReplicas": ready}
        })
    }

    fn pod(release: &str, name: &str, waiting: Option<&str>) -> Value {
        let state = waiting.map_or_else(
            || json!({"running": {"startedAt": "2026-10-01T08:00:00Z"}}),
            |reason| json!({"waiting": {"reason": reason, "message": "back-off"}}),
        );
        json!({
            "apiVersion": "v1", "kind": "Pod",
            "metadata": {"name": name, "namespace": "shop", "labels": {"app": "web"},
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                    "name": release, "uid": format!("{release}-uid"), "controller": true}]},
            "spec": {"containers": [{"name": "app", "image": "example/web"}]},
            "status": {"phase": "Running",
                "conditions": [{"type": "Ready",
                    "status": if waiting.is_none() { "True" } else { "False" }}],
                "containerStatuses": [{"name": "app", "ready": waiting.is_none(), "restartCount": 5, "image": "example/web",
                "imageID": "", "state": state,
                "lastState": {"terminated": {"exitCode": 1, "reason": "Error",
                    "finishedAt": "2026-10-02T08:05:00Z"}}}]}
        })
    }

    /// A replica that starts again outside a rollout, as after its node went away.
    #[tokio::test]
    async fn a_project_is_in_progress_until_every_replica_is_up() {
        let namespace: Namespace = from_value(json!({"metadata": {"name": "shop"}})).unwrap();
        for (waiting, in_progress) in [
            (Some("ContainerCreating"), true),
            (Some("ImagePullBackOff"), true),
            (None, false),
        ] {
            let ready = i32::from(waiting.is_none());
            let web = json!({
                "apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": {"name": "web", "namespace": "shop", "uid": "u", "generation": 1},
                "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "web"}},
                    "template": {"metadata": {"labels": {"app": "web"}},
                        "spec": {"containers": [{"name": "app", "image": "example/web:1"}]}}},
                "status": {"observedGeneration": 1, "replicas": 1, "updatedReplicas": 1,
                    "readyReplicas": ready, "availableReplicas": ready,
                    "conditions": [{"type": "Progressing", "status": "True",
                        "reason": "NewReplicaSetAvailable"},
                        {"type": "Available", "status": if ready == 1 { "True" } else { "False" }}]}
            });
            let mut replica = pod("web-1abcd", "web-1abcd-aaaaa", waiting);
            replica["status"]["containerStatuses"][0]["restartCount"] = json!(0);
            let cluster = MemoryCluster::new(State {
                namespaces: vec![namespace.clone()],
                objects: BTreeMap::from([(
                    "shop".to_owned(),
                    NamespaceObjects {
                        namespace: "shop".to_owned(),
                        deployments: vec![from_value(web).unwrap()],
                        pods: vec![from_value(replica).unwrap()],
                        ..NamespaceObjects::default()
                    },
                )]),
                replica_sets: BTreeMap::from([(
                    "shop".to_owned(),
                    vec![from_value(rs(1, ready)).unwrap()],
                )]),
                ..State::default()
            });
            let (_, body) = send(&app(&cluster), "GET", "/api/v1/projects/shop", None).await;
            assert_eq!(body["inProgress"], in_progress, "{waiting:?}: {body}");
        }
    }

    async fn rollback_after_build(revision: u32) -> Option<zeabur_plan::PlanRequest> {
        #[derive(serde::Deserialize)]
        struct Response {
            revision: u32,
            status: String,
            rollback: Option<zeabur_plan::PlanRequest>,
        }
        let pending = from_value(replica_set(1, 0, "example/web:pending")).unwrap();
        let sets = std::iter::once(pending)
            .chain((2..=revision).map(|n| from_value(rs(n, 0)).unwrap()))
            .collect();
        let deployment = from_value(json!({
            "metadata":{"name":"web","namespace":"shop","uid":"u","generation":revision,
                "annotations":{"deployment.kubernetes.io/revision":revision.to_string()}},
            "spec":{"selector":{"matchLabels":{"app":"web"}},"template":{"metadata":{"labels":{"app":"web"}},
                "spec":{"containers":[{"name":"app","image":format!("example/web:{revision}")}]}}},
            "status":{"replicas":1,"updatedReplicas":1,"readyReplicas":0,"observedGeneration":revision}
        })).unwrap();
        let cluster = MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                ..Identity::default()
            },
            namespaces: vec![from_value(json!({"metadata":{"name":"shop"}})).unwrap()],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![deployment],
                    ..NamespaceObjects::default()
                },
            )]),
            replica_sets: BTreeMap::from([("shop".to_owned(), sets)]),
            ..State::default()
        });
        let (status, body) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/services/deployment/web/rollout",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let response: Response = from_value(body).unwrap();
        assert_eq!(response.revision, revision);
        assert_eq!(response.status, "progressing");
        response.rollback
    }

    #[tokio::test]
    async fn the_first_built_image_has_no_rollback() {
        assert_eq!(rollback_after_build(2).await, None);
    }

    #[tokio::test]
    async fn the_next_build_can_roll_back_to_the_first_built_image() {
        let plan = rollback_after_build(3).await.unwrap();
        assert!(matches!(
            plan.changes.as_slice(),
            [zeabur_plan::Change::Rollback { revision: 2, .. }]
        ));
    }

    #[tokio::test]
    async fn a_new_pod_in_a_crash_loop_makes_the_rollout_stuck_with_a_rollback() {
        let namespace: Namespace = from_value(json!({"metadata": {"name": "shop"}})).unwrap();
        let web = json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "shop", "uid": "u", "generation": 2,
                "annotations": {"deployment.kubernetes.io/revision": "2"}},
            "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "web"}},
                "template": {"metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{"name": "app", "image": "example/web:2"}]}}},
            "status": {"observedGeneration": 2, "replicas": 2, "updatedReplicas": 1,
                "readyReplicas": 1, "availableReplicas": 1}
        });
        let cluster = MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
                ..Identity::default()
            },
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![from_value(web).unwrap()],
                    pods: vec![
                        from_value(pod("web-1abcd", "web-1abcd-aaaaa", None)).unwrap(),
                        from_value(pod(
                            "web-2abcd",
                            "web-2abcd-bbbbb",
                            Some("CrashLoopBackOff"),
                        ))
                        .unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            )]),
            replica_sets: BTreeMap::from([(
                "shop".to_owned(),
                vec![from_value(rs(1, 1)).unwrap(), from_value(rs(2, 0)).unwrap()],
            )]),
            ..State::default()
        });
        let recorded = zeabur_kube::recording::Recording::new(cluster);
        let app = app(&recorded);
        let ((status, body), (project, _), (trace, _)) = tokio::join!(
            send(
                &app,
                "GET",
                "/api/v1/projects/shop/services/deployment/web/rollout",
                None
            ),
            send(&app, "GET", "/api/v1/projects/shop", None),
            send(
                &app,
                "GET",
                "/api/v1/projects/shop/services/deployment/web/trace",
                None
            ),
        );
        assert_eq!(project, StatusCode::OK);
        assert_eq!(trace, StatusCode::OK);
        assert_eq!(recorded.tally()["namespace_objects shop"], 1);
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "stuck", "{body}");
        assert_eq!(body["reason"], "crashLoop");
        assert_eq!(body["message"]["key"], "rollout.stuck.crashLoop");
        assert_eq!(
            [&body["updated"], &body["updatedReady"], &body["old"]],
            [&json!(1), &json!(0), &json!(1)]
        );
        assert_eq!(body["diagnoses"][0]["pods"], json!(["web-2abcd-bbbbb"]));
        assert_eq!(
            body["rollback"]["changes"][0],
            json!({"op": "rollback", "workload": {"kind": "Deployment", "name": "web"},
                "revision": 1})
        );

        let (status, _) = send(
            &app,
            "GET",
            "/api/v1/projects/shop/services/job/web/rollout",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
