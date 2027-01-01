//! The API against an in-memory cluster: what each endpoint returns, that errors are problems
//! that keep kube-apiserver's answer, that a Secret's values appear only when asked for, that
//! taking a right away takes effect on the very next request, that no answer is cached, and that
//! event lists stop at their limit.

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use axum::Router;
    use axum::body::Body;
    use axum::http::{HeaderMap, Request, StatusCode};
    use http_body_util::BodyExt as _;
    use serde_json::{Value, json};
    use tower::ServiceExt as _;
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, Node, Pod, Secret};
    use zeabur_kube::k8s_openapi::api::events::v1::Event;
    use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, SecretSummary, ServedResource};
    use zeabur_telemetry::Feature;

    use crate::support::{TestApi, fixed_app as app, of_replica_set, recorder, replica_set, taken};

    const SECRET_VALUE: &str = "correct-horse-battery-staple";

    fn objects() -> NamespaceObjects {
        let deployment: Deployment = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop", "uid": "web-uid",
                "labels": {"app": "web"}},
            "spec": {
                "selector": {"matchLabels": {"app": "web"}},
                "template": {
                    "metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{
                        "name": "web", "image": "nginx:1.29",
                        "env": [{"name": "PASSWORD", "valueFrom": {"secretKeyRef": {"name": "db", "key": "password"}}}],
                        "envFrom": [{"configMapRef": {"name": "web-env"}}]
                    }]}
                }
            }
        }))
        .unwrap();
        let pod: Pod = serde_json::from_value(json!({
            "metadata": {"name": "web-1", "namespace": "shop", "labels": {"app": "web"},
                "ownerReferences": of_replica_set("web-5d8f")},
            "spec": {"containers": [{"name": "web", "image": "nginx:1.29"}]},
            "status": {"phase": "Running", "containerStatuses": [{
                "name": "web", "image": "nginx:1.29", "imageID": "", "ready": false,
                "restartCount": 3, "state": {"waiting": {"reason": "CrashLoopBackOff"}},
                "lastState": {"terminated": {"exitCode": 1, "reason": "Error"}}
            }]}
        }))
        .unwrap();
        let config_maps = ["web-env", "aaa-unused"]
            .iter()
            .map(|name| {
                serde_json::from_value::<ConfigMap>(json!({
                    "metadata": {"name": name, "namespace": "shop"},
                    "data": {"MODE": "production"}
                }))
                .unwrap()
            })
            .collect();
        let secret = Secret {
            metadata: serde_json::from_value(json!({"name": "db", "namespace": "shop"})).unwrap(),
            type_: Some("Opaque".to_owned()),
            ..Secret::default()
        };
        NamespaceObjects {
            namespace: "shop".to_owned(),
            deployments: vec![deployment],
            pods: vec![pod],
            config_maps,
            secrets: vec![SecretSummary {
                secret,
                key_count: 1,
            }],
            ..NamespaceObjects::default()
        }
    }

    /// Seven events: `e0`…`e5` a minute apart (`e5` newest; `e1` and `e4` about the pod, the
    /// others about the Deployment), and `old`, with no time at all; out of order, as
    /// kube-apiserver may return them.
    fn events() -> Vec<Event> {
        let mut events: Vec<Event> = (0..6)
            .map(|i| {
                let (kind, name) = if i % 3 == 1 {
                    ("Pod", "web-1")
                } else {
                    ("Deployment", "web")
                };
                serde_json::from_value(json!({
                    "metadata": {"name": format!("e{i}"), "namespace": "shop"},
                    "eventTime": format!("2026-10-14T08:0{i}:00.000000Z"),
                    "regarding": {"apiVersion": "v1", "kind": kind, "name": name, "namespace": "shop"},
                    "type": "Normal", "reason": "Test", "note": format!("event {i}"),
                    "reportingController": "test", "reportingInstance": "test", "action": "Test"
                }))
                .unwrap()
            })
            .collect();
        events.push(
            serde_json::from_value(json!({
                "metadata": {"name": "old", "namespace": "shop"},
                "type": "Normal", "reason": "Test", "note": "no time",
                "reportingController": "test", "reportingInstance": "test", "action": "Test"
            }))
            .unwrap(),
        );
        events.swap(0, 4);
        events.swap(2, 6);
        events
    }

    fn cluster() -> MemoryCluster {
        let namespaces: Vec<Namespace> = vec![
            serde_json::from_value(json!({"metadata": {"name": "default"}})).unwrap(),
            serde_json::from_value(json!({"metadata": {"name": "shop",
                "labels": {"zeabur.com/project": "true"}}}))
            .unwrap(),
        ];
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec!["developers".to_owned()],
                ..Identity::default()
            },
            namespaces,
            objects: BTreeMap::from([("shop".to_owned(), objects())]),
            replica_sets: BTreeMap::from([(
                "shop".to_owned(),
                vec![replica_set("web", "web-5d8f")],
            )]),
            events: BTreeMap::from([("shop".to_owned(), events())]),
            logs: BTreeMap::from([("shop/web-1".to_owned(), "one\ntwo\n".to_owned())]),
            secret_values: BTreeMap::from([(
                "shop/db".to_owned(),
                BTreeMap::from([("password".to_owned(), SECRET_VALUE.as_bytes().to_vec())]),
            )]),
            ..State::default()
        })
    }

    async fn send(
        app: Router,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, HeaderMap, String) {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = app
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn call(app: Router, method: &str, uri: &str) -> (StatusCode, Option<String>, String) {
        let (status, headers, body) = send(app, method, uri, &[]).await;
        let cache = headers
            .get("cache-control")
            .map(|v| v.to_str().unwrap().to_owned());
        (status, cache, body)
    }

    async fn get(cluster: &MemoryCluster, uri: &str) -> Value {
        let (status, _, body) = call(app(cluster), "GET", uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        json(&body)
    }

    fn json(body: &str) -> Value {
        serde_json::from_str(body).unwrap()
    }

    /// Asserts `draft` is a `Draft` whose changes plan without a problem.
    async fn plans_cleanly(cluster: &MemoryCluster, draft: &Value) {
        assert!(draft["notes"].is_array(), "{draft}");
        let request = json!({"changes": draft["changes"]});
        let (status, plan) = crate::common::send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
    }

    fn names(list: &Value) -> Vec<String> {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                item["origin"]["name"]
                    .as_str()
                    .or_else(|| item["name"].as_str())
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    /// Someone signed in with a kubeconfig is no Zeabur Identity member; a member in the admins
    /// group is an admin.
    #[tokio::test]
    async fn whoami_says_whether_you_are_a_zeabur_identity_member_or_admin() {
        let you = get(&cluster(), "/api/v1/whoami").await;
        assert_eq!(
            (&you["member"], &you["admin"]),
            (&json!(false), &json!(false))
        );
        let admin = cluster();
        admin.update(|s| {
            s.identity = Identity {
                username: "zeabur:ada".to_owned(),
                groups: vec!["zeabur:admins".to_owned()],
                ..Identity::default()
            };
        });
        let you = get(&admin, "/api/v1/whoami").await;
        assert_eq!(
            (&you["member"], &you["admin"]),
            (&json!(true), &json!(true))
        );
    }

    /// whoami shows the display name from the review's `extra`, else the user name without the
    /// Zeabur Identity prefix, else the user name as it is.
    #[tokio::test]
    async fn whoami_shows_the_display_name_then_the_user_name() {
        let you = cluster();
        let shown = async |username: &str, name: Option<&str>| {
            you.update(|s| {
                s.identity = Identity {
                    username: username.to_owned(),
                    extra: name.map_or_default(|name| {
                        [("identity.zeabur.com/name".to_owned(), vec![name.to_owned()])].into()
                    }),
                    ..Identity::default()
                };
            });
            get(&you, "/api/v1/whoami").await["displayName"].clone()
        };
        assert_eq!(
            shown("zeabur:ada@example.com", Some("Ada Lovelace")).await,
            json!("Ada Lovelace")
        );
        assert_eq!(
            shown("zeabur:ada@example.com", None).await,
            json!("ada@example.com")
        );
        assert_eq!(
            shown("https://issuer.example#ada", None).await,
            json!("https://issuer.example#ada")
        );
        assert_eq!(
            shown("system:serviceaccount:zeabur:zeabur", None).await,
            json!("system:serviceaccount:zeabur:zeabur")
        );
    }

    /// On this machine nobody signs in, so there is no signing out.
    #[tokio::test]
    async fn the_local_session_offers_no_sign_out() {
        let session = get(&cluster(), "/api/v1/session").await;
        assert_eq!(session, json!({"signsIn": false}));
    }

    #[tokio::test]
    async fn member_project_titles_only_read_namespaces() {
        let cluster = cluster();
        cluster.update(|s| {
            let shop = s
                .namespaces
                .iter_mut()
                .find(|ns| ns.metadata.name.as_deref() == Some("shop"))
                .unwrap();
            shop.metadata
                .annotations
                .get_or_insert_default()
                .insert("zeabur.com/display-name".to_owned(), "Store".to_owned());
        });
        let recorded = zeabur_kube::recording::Recording::new(cluster.clone());
        let api = TestApi::new(&recorded).router();
        let path = "/api/v1/project-names";
        let (status, list) = crate::common::send(&api, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        assert_eq!(list["items"][0]["displayName"], "Store");
        assert_eq!(recorded.tally().get("list namespaces *"), Some(&1));
        assert!(
            !recorded
                .calls()
                .iter()
                .any(|call| call.starts_with("namespace_workloads ")
                    || call.starts_with("namespace_objects "))
        );
        cluster.update(|s| s.granted_reads = Some(BTreeSet::new()));
        assert_eq!(
            crate::common::send(&api, "GET", path, None).await.0,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn projects_list_adopted_namespaces_first_with_their_health() {
        let list = get(&cluster(), "/api/v1/projects").await;
        let items = &list["items"];
        assert_eq!(items[0]["name"], "shop");
        assert_eq!(items[0]["id"], "projects/shop");
        assert_eq!(items[0]["adopted"], true);
        assert_eq!(
            items[0]["origin"],
            json!({"apiVersion": "v1", "kind": "Namespace", "name": "shop"})
        );
        // The one service has a crash-looping pod.
        assert_eq!(
            items[0]["workloads"]["health"],
            json!({"services": 1, "healthy": 0, "progressing": 0, "warning": 0, "failing": 1, "worst": "fail"})
        );
        assert_eq!(items[1]["name"], "default");
        assert!(items[1].get("workloads").is_none(), "not adopted: not read");
        assert_eq!(names(&list), ["shop", "default"]);
        assert!(list.get("totalSize").is_none() && list.get("nextPageToken").is_none());
    }

    #[tokio::test]
    async fn projects_list_names_the_main_domain_first_and_the_last_change() {
        let cluster = cluster();
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.ingresses = serde_json::from_value(json!([
                {"metadata": {"name": "api", "namespace": "shop"}, "spec": {
                    "tls": [{"hosts": ["api.shop.example.com"]}],
                    "rules": [{"host": "api.shop.example.com"}, {"host": "*.shop.example.com"}]}},
                {"metadata": {"name": "web", "namespace": "shop"}, "spec": {
                    "rules": [{"host": "shop.example.com"}]}},
            ]))
            .unwrap();
            let web = &mut shop.deployments[0].metadata;
            web.managed_fields = serde_json::from_value(json!([
                {"manager": "zeabur", "operation": "Apply", "time": "2026-12-01T09:42:00Z"},
                {"manager": "kube-controller-manager", "operation": "Update",
                    "subresource": "status", "time": "2026-12-02T00:00:00Z"},
            ]))
            .unwrap();
        });
        let list = get(&cluster, "/api/v1/projects").await;
        let shop = &list["items"][0]["workloads"];
        assert_eq!(
            shop["domains"]["items"],
            json!([
                {"host": "shop.example.com", "url": "http://shop.example.com"},
                {"host": "api.shop.example.com", "url": "https://api.shop.example.com"},
            ])
        );
        assert_eq!(shop["changedAt"], "2026-12-01T09:42:00Z");

        // Kubernetes' `view` role does not grant the Gateway API's routes.
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("httproutes.gateway.networking.k8s.io".to_owned());
        });
        let list = get(&cluster, "/api/v1/projects").await;
        let shop = &list["items"][0]["workloads"];
        assert_eq!(shop["domains"]["items"][0]["host"], "shop.example.com");
        assert_eq!(shop["errors"][0]["details"]["kind"], "httproutes", "{shop}");

        // The routes that did read have no host, which does not say that there is no domain.
        for (broken, code) in [(false, 403), (true, 503)] {
            cluster.update(|s| {
                s.forbidden_in_namespaces.clear();
                let ingresses = "ingresses.networking.k8s.io";
                if broken {
                    s.broken.insert(format!("list {ingresses}"));
                } else {
                    s.forbidden_in_namespaces.insert(ingresses.to_owned());
                }
            });
            let list = get(&cluster, "/api/v1/projects").await;
            let domains = &list["items"][0]["workloads"]["domains"];
            assert_eq!(domains["error"]["code"], code, "{domains}");
        }
    }

    #[tokio::test]
    async fn projects_list_says_a_project_with_nothing_meant_to_run_is_paused() {
        let cluster = cluster();
        let paused = async || {
            let list = get(&cluster, "/api/v1/projects").await;
            list["items"][0]["workloads"]["paused"].clone()
        };
        assert_eq!(paused().await, false);
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.stateful_sets.clear();
            shop.daemon_sets.clear();
            shop.jobs.clear();
            shop.cron_jobs = vec![
                serde_json::from_value(json!({
                    "metadata": {"name": "report", "namespace": "shop"},
                    "spec": {"schedule": "0 3 * * *", "jobTemplate": {"spec": {"template": {"spec":
                        {"containers": [{"name": "report", "image": "example/report:1"}]}}}}}
                }))
                .unwrap(),
            ];
            for web in &mut shop.deployments {
                web.spec.as_mut().unwrap().replicas = Some(0);
            }
        });
        assert_eq!(paused().await, false, "a task still runs");
        cluster.update(|s| {
            for task in &mut s.objects.get_mut("shop").unwrap().cron_jobs {
                task.spec.as_mut().unwrap().suspend = Some(true);
            }
        });
        assert_eq!(paused().await, true);
    }

    #[tokio::test]
    async fn projects_list_marks_a_refused_project_unreadable_and_a_failed_one_unread() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_namespaces.insert("shop".to_owned());
        });
        let list = get(&cluster, "/api/v1/projects").await;
        let shop = &list["items"][0];
        assert_eq!(shop["name"], "shop");
        assert_eq!(shop["workloads"]["error"]["code"], 403);

        cluster.update(|s| {
            s.forbidden_namespaces.clear();
            s.failing_namespaces.insert("shop".to_owned());
        });
        let list = get(&cluster, "/api/v1/projects").await;
        let shop = &list["items"][0];
        assert_eq!(shop["workloads"]["error"]["code"], 500);
    }

    /// Pods, builds and databases all count for a project's health, so a list of them that was
    /// not read is said.
    #[tokio::test]
    async fn projects_list_says_which_part_of_the_health_was_not_read() {
        let cluster = cluster();
        let whole = get(&cluster, "/api/v1/projects").await;
        assert_eq!(whole["items"][0]["workloads"]["errors"], json!([]));
        cluster.update(|s| {
            s.forbidden_in_namespaces = ["pods".to_owned()].into();
        });
        let list = get(&cluster, "/api/v1/projects").await;
        assert_eq!(
            list["items"][0]["workloads"]["errors"][0]["denied"],
            json!({"verb": "list", "group": "", "resource": "pods", "namespace": "shop"})
        );
    }

    #[tokio::test]
    async fn projects_list_each_adopted_service_with_its_health_and_nothing_more() {
        let list = get(&cluster(), "/api/v1/projects").await;
        let items = &list["items"];
        // Exactly these fields: no containers, variables, Secrets or configuration.
        assert_eq!(
            items[0]["workloads"]["services"],
            json!([{
                "id": "projects/shop/services/deployment/web",
                "kind": "Deployment",
                "name": "web",
                "health": "fail",
                "ready": 0,
                "desired": 1,
                "restarts": 3,
                "reason": "CrashLoopBackOff"
            }])
        );
        // The counts and the list come from the same read and agree.
        let failing = items[0]["workloads"]["services"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["health"] == "fail")
            .count();
        assert_eq!(items[0]["workloads"]["health"]["failing"], failing);
    }

    #[tokio::test]
    async fn failed_jobs_get_the_status_of_their_own_controller_uid() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "k8up.io", "v1", "backups", "Backup", true,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "k8up.io/v1", "kind": "Backup",
                    "metadata": {"name": "nightly", "namespace": "shop", "uid": "backup-2"},
                    "status": {"conditions": [{"type": "Completed", "status": "True",
                        "reason": "Failed", "message": "repository is locked"}]}
                }))
                .unwrap(),
            );
            let jobs = &mut s.objects.get_mut("shop").unwrap().jobs;
            for (name, owner_uid) in [("old-run", "backup-1"), ("new-run", "backup-2")] {
                jobs.push(
                    serde_json::from_value(json!({
                        "metadata": {"name": name, "namespace": "shop", "uid": name,
                            "ownerReferences": [{"apiVersion": "k8up.io/v1", "kind": "Backup",
                                "name": "nightly", "uid": owner_uid, "controller": true}]},
                        "status": {"conditions": [{"type": "Failed", "status": "True"}]}
                    }))
                    .unwrap(),
                );
            }
        });

        let document: zeabur_api::views::ProjectDocument =
            serde_json::from_value(get(&cluster, "/api/v1/projects/shop").await).unwrap();
        let owner_message = |job| {
            let service = document
                .project
                .services
                .iter()
                .find(|service| service.workload.name == job)
                .unwrap();
            let diagnosis = service
                .diagnoses
                .iter()
                .find(|diagnosis| diagnosis.why.key == "diagnosis.unexplained.why.jobFailed")
                .unwrap();
            diagnosis.why.params.get("ownerMessage").map(String::as_str)
        };
        assert_eq!(owner_message("new-run"), Some("repository is locked"));
        assert_eq!(owner_message("old-run"), None);
        // A backup run belongs with what it backs up, not in the list of services.
        let backup = document
            .project
            .owners
            .iter()
            .find(|owner| owner.kind == "Backup")
            .unwrap();
        assert_eq!(
            backup.capability,
            Some(zeabur_model::placement::Capability::Backups)
        );
    }

    #[tokio::test]
    async fn the_project_document_is_the_project_itself() {
        let project = get(&cluster(), "/api/v1/projects/shop").await;
        assert_eq!(project["id"], "projects/shop");
        assert_eq!(project["namespace"], "shop");
        assert_eq!(project["errors"], json!([]));
        assert!(project.get("project").is_none(), "no wrapper");
        let service = &project["services"][0];
        assert_eq!(service["name"], "web");
        assert_eq!(service["id"], "projects/shop/services/deployment/web");
        assert_eq!(service["pods"][0]["id"], "projects/shop/pods/web-1");
        let env = &service["containers"][0]["env"][0];
        assert_eq!(env["name"], "PASSWORD");
        assert_eq!(env["source"]["kind"], "Secret");
        assert!(
            env["origin"]["fieldPath"]
                .as_str()
                .unwrap()
                .contains("env[name=PASSWORD]")
        );
        let ids: Vec<&str> = project["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert!(
            ids.contains(&"projects/shop/resources/secret/db"),
            "{ids:?}"
        );
    }

    #[tokio::test]
    async fn a_project_without_a_namespace_is_not_found_and_an_empty_one_is_read() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces
                .push(serde_json::from_value(json!({"metadata": {"name": "fresh"}})).unwrap());
        });
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/projects/nowhere").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        let project = get(&cluster, "/api/v1/projects/fresh").await;
        assert_eq!(project["services"], json!([]));
    }

    /// A pod is tied to its Deployment through its ReplicaSet; with ReplicaSets unreadable, the
    /// Deployment shows no pod rather than the ones its labels would guess, and says why.
    #[tokio::test]
    async fn a_deployment_whose_replica_sets_cannot_be_read_shows_no_guessed_pods() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("replicasets.apps".to_owned());
        });
        let project = get(&cluster, "/api/v1/projects/shop").await;
        assert_eq!(project["services"][0]["pods"], json!([]));
        assert_eq!(project["errors"][0]["details"]["kind"], "replicasets");
        assert_eq!(project["errors"][0]["details"]["group"], "apps");
    }

    /// The project document lists each Kubernetes Service and Ingress once and a service names
    /// its own.
    #[tokio::test]
    async fn a_service_names_its_endpoints_and_routes_in_the_project_document() {
        let cluster = cluster();
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.services.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "web", "namespace": "shop"},
                    "spec": {"selector": {"app": "web"}, "ports": [{"port": 80, "targetPort": "http"}]}
                }))
                .unwrap(),
            );
            shop.ingresses.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "public", "namespace": "shop"},
                    "spec": {"rules": [{"host": "shop.example", "http": {"paths": [{
                        "path": "/", "pathType": "Prefix",
                        "backend": {"service": {"name": "web", "port": {"number": 80}}}
                    }]}}]}
                }))
                .unwrap(),
            );
        });
        let document = get(&cluster, "/api/v1/projects/shop").await;
        assert_eq!(document["services"][0]["endpointNames"], json!(["web"]));
        assert_eq!(document["services"][0]["routeNames"], json!(["public"]));
        assert_eq!(document["endpoints"][0]["name"], "web");
        assert_eq!(document["endpoints"][0]["ports"][0]["targetPort"], "http");
        assert_eq!(document["routes"][0]["hostnames"], json!(["shop.example"]));
        assert_eq!(document.get("relations"), None);
    }

    #[tokio::test]
    async fn the_project_document_says_which_workloads_use_each_resource() {
        let cluster = cluster();
        let document = get(&cluster, "/api/v1/projects/shop").await;
        let resource = |id: &str| {
            document["resources"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == id)
                .cloned()
                .unwrap()
        };
        let secret = resource("projects/shop/resources/secret/db");
        assert_eq!(secret["kind"], "Secret");
        assert_eq!(secret["keyCount"], 1);
        assert_eq!(
            secret["attribution"]["owners"],
            json!([{"kind": "Deployment", "name": "web"}])
        );

        let orphan = resource("projects/shop/resources/configmap/aaa-unused");
        assert_eq!(orphan["attribution"]["ownership"], "orphan");
        assert_eq!(orphan["attribution"]["owners"], json!([]));
    }

    #[tokio::test]
    async fn config_maps_are_listed_by_name() {
        let cluster = cluster();
        let config_maps = get(&cluster, "/api/v1/projects/shop/configmaps").await;
        assert_eq!(names(&config_maps), ["aaa-unused", "web-env"]);
        assert_eq!(
            config_maps["items"][1]["id"],
            "projects/shop/resources/configmap/web-env"
        );
        assert_eq!(
            config_maps["items"][1]["origin"],
            json!({"apiVersion": "v1", "kind": "ConfigMap", "namespace": "shop", "name": "web-env"})
        );
        assert_eq!(config_maps["items"][1]["data"]["MODE"], "production");
    }

    #[tokio::test]
    async fn events_are_newest_first_up_to_the_limit_and_filtered_by_object() {
        let cluster = cluster();
        let all = get(&cluster, "/api/v1/projects/shop/events").await;
        assert_eq!(names(&all), ["e5", "e4", "e3", "e2", "e1", "e0", "old"]);
        assert_eq!(all["totalSize"], 7);
        assert!(all.get("nextPageToken").is_none());
        let first = &all["items"][0];
        assert_eq!(first["id"], "projects/shop/events/e5");
        assert_eq!(first["lastSeenAt"], "2026-10-14T08:05:00Z");
        assert_eq!(first["regarding"]["kind"], "Deployment");

        let newest = get(&cluster, "/api/v1/projects/shop/events?limit=3").await;
        assert_eq!(names(&newest), ["e5", "e4", "e3"]);
        assert_eq!(newest["totalSize"], 7, "every match is counted");

        let pod = get(&cluster, "/api/v1/projects/shop/events?regarding=pod/web-1").await;
        assert_eq!(names(&pod), ["e4", "e1"]);
        let deployment = get(
            &cluster,
            "/api/v1/projects/shop/events?regarding=deployment/web&limit=2",
        )
        .await;
        assert_eq!(
            names(&deployment),
            ["e5", "e3"],
            "the kind is matched in any case"
        );
        assert_eq!(deployment["totalSize"], 4);
        let quiet = get(
            &cluster,
            "/api/v1/projects/shop/events?regarding=Job/none,Pod/web-1&limit=1",
        )
        .await;
        assert_eq!(names(&quiet), ["e4"], "newer ones of others take no place");

        for bad in [
            "regarding=web",
            "regarding=pod/web-1,web",
            "limit=0",
            "limit=x",
        ] {
            let (status, ..) = call(
                app(&cluster),
                "GET",
                &format!("/api/v1/projects/shop/events?{bad}"),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        }
    }

    #[tokio::test]
    async fn no_answer_is_cached_tagged_or_sniffed() {
        let cluster = cluster();
        // A log stream keeps the `no-cache` Server-Sent Events carry; everything else is
        // `no-store`.
        for (method, uri, cache) in [
            ("GET", "/api/v1/projects/shop", "no-store"),
            ("GET", "/api/v1/projects/shop/events", "no-store"),
            ("GET", "/api/v1/nothing", "no-store"),
            (
                "POST",
                "/api/v1/projects/shop/secrets/db/reveal",
                "no-store",
            ),
            (
                "GET",
                "/api/v1/projects/shop/pods/web-1/logs/follow",
                "no-cache",
            ),
        ] {
            let (_, headers, _) = send(app(&cluster), method, uri, &[]).await;
            assert_eq!(
                headers.get("cache-control").unwrap(),
                cache,
                "{method} {uri}"
            );
            assert!(headers.get("etag").is_none(), "{method} {uri}");
            assert_eq!(
                headers.get("x-content-type-options").unwrap(),
                "nosniff",
                "{method} {uri}"
            );
        }
        let (status, ..) = send(
            app(&cluster),
            "GET",
            "/api/v1/projects/shop",
            &[("if-none-match", "*")],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "no conditional answers");
    }

    #[tokio::test]
    async fn an_unknown_path_or_method_is_refused_as_a_problem() {
        let cluster = cluster();
        for (method, uri, status) in [
            ("GET", "/api", StatusCode::NOT_FOUND),
            ("GET", "/api/v1/nothing", StatusCode::NOT_FOUND),
            ("DELETE", "/api/v1/session", StatusCode::METHOD_NOT_ALLOWED),
        ] {
            let (got, headers, body) = send(app(&cluster), method, uri, &[]).await;
            if got == StatusCode::METHOD_NOT_ALLOWED {
                assert_eq!(headers.get("allow").unwrap(), "GET,HEAD", "{method} {uri}");
                assert_eq!(json(&body)["type"], "about:blank");
            }
            assert_eq!(got, status, "{method} {uri}: {body}");
            assert_eq!(
                headers.get("content-type").unwrap(),
                "application/problem+json",
                "{method} {uri}"
            );
            assert_ne!(json(&body)["detail"].as_str().unwrap(), "");
        }
    }

    #[tokio::test]
    async fn the_project_document_says_who_may_reach_each_service() {
        let cluster = cluster();
        let open = get(&cluster, "/api/v1/projects/shop").await;
        let reach = &open["extensions"]["networkPolicy"];
        assert_eq!(reach["policies"], json!([]));
        assert_eq!(
            reach["project"],
            json!({"closed": false, "from": [], "others": []})
        );
        assert_eq!(reach["services"][0]["fromIngressController"], "allowed");
        cluster.update(|s| {
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                    "metadata": {"name": "deny-web", "namespace": "shop"},
                    "spec": {"podSelector": {"matchLabels": {"app": "web"}}}
                }))
                .unwrap(),
            );
        });
        let closed = get(&cluster, "/api/v1/projects/shop").await;
        let web = &closed["extensions"]["networkPolicy"]["services"][0];
        assert_eq!(web["service"], "projects/shop/services/deployment/web");
        assert_eq!(web["selectedBy"], json!(["deny-web"]));
        assert_eq!(web["ingressIsolated"], true);
        assert_eq!(web["fromIngressController"], "blocked");
    }

    #[tokio::test]
    async fn network_policy_presets_isolate_and_allow_the_ingress_controller() {
        let cluster = cluster();
        let presets = get(
            &cluster,
            "/api/v1/projects/shop/network-policy/presets?service=Deployment/web",
        )
        .await;
        let kinds: Vec<&str> = presets["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["isolate", "allow-from-ingress-controller"]);
        let isolate = &presets["items"][0]["object"];
        assert_eq!(isolate["metadata"]["namespace"], "shop");
        assert_eq!(isolate["spec"]["podSelector"]["matchLabels"]["app"], "web");
        let (status, ..) = call(
            app(&cluster),
            "GET",
            "/api/v1/projects/shop/network-policy/presets?service=deployment/nope",
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn the_server_writes_the_roles_asked_of_an_administrator() {
        let cluster = cluster();
        let role = get(
            &cluster,
            "/api/v1/cluster/roles/components?warning=Reads%20Secrets",
        )
        .await;
        assert_eq!(role["readsSecrets"], true);
        let yaml = role["yaml"].as_str().unwrap();
        assert!(yaml.starts_with("# Reads Secrets\n#\n"), "{yaml}");
        assert!(yaml.contains("name: zeabur-cluster-components\n"), "{yaml}");
        let overview = get(
            &cluster,
            "/api/v1/cluster/roles/overview?warning=Reads%20Secrets",
        )
        .await;
        assert!(!overview["yaml"].as_str().unwrap().starts_with('#'));
        let terminal = get(&cluster, "/api/v1/projects/shop/terminal-access").await;
        assert!(terminal["yaml"].as_str().unwrap().contains("kind: Role\n"));
    }

    #[tokio::test]
    async fn who_can_connect_is_a_draft_that_plans_from_the_policies_as_they_are() {
        let url = "/api/v1/projects/shop/network-policy/reach";
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "networking.k8s.io",
                "v1",
                "networkpolicies",
                "NetworkPolicy",
                true,
            ));
        });
        let close = get(&cluster, &format!("{url}?closed=true&from=blog")).await;
        let names: Vec<_> = close["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| &c["object"]["metadata"]["name"])
            .collect();
        assert_eq!(names, ["zeabur-allow-from-blog", "zeabur-project"]);
        plans_cleanly(&cluster, &close).await;
        cluster.update(|s| {
            for change in close["changes"].as_array().unwrap() {
                let mut policy = change["object"].clone();
                policy["metadata"]["resourceVersion"] = json!("3");
                s.dynamic.push(serde_json::from_value(policy).unwrap());
            }
        });
        let open = get(&cluster, url).await;
        assert_eq!(open["changes"][1]["op"], "delete", "{open}");
        plans_cleanly(&cluster, &open).await;
        for from in ["shop", "Not%20A%20Name", ""] {
            let url = format!("{url}?closed=true&from={from}");
            let (status, ..) = call(app(&cluster), "GET", &url).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{url}");
        }
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("networkpolicies.networking.k8s.io".to_owned());
        });
        let (status, ..) = call(app(&cluster), "GET", url).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn a_private_address_is_a_draft_that_creates_a_cluster_ip_service() {
        let cluster = cluster();
        let draft = get(
            &cluster,
            "/api/v1/projects/shop/services/Deployment/web/private-address?port=8080",
        )
        .await;
        assert_eq!(
            draft["notes"][0],
            json!({"type": "privateAddress", "address": "web.shop.svc:8080"})
        );
        let created = &draft["changes"][0];
        assert_eq!(created["op"], "create");
        assert_eq!(created["object"]["kind"], "Service");
        assert_eq!(created["object"]["spec"]["type"], "ClusterIP");
        assert_eq!(created["object"]["spec"]["selector"]["app"], "web");
        plans_cleanly(&cluster, &draft).await;
        for url in [
            "/api/v1/projects/shop/services/deployment/web/private-address?port=0",
            "/api/v1/projects/shop/services/deployment/web/private-address",
        ] {
            let (status, ..) = call(app(&cluster), "GET", url).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{url}");
        }
        let (status, ..) = call(
            app(&cluster),
            "GET",
            "/api/v1/projects/shop/services/deployment/nope/private-address?port=80",
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn backups_join_providers_and_name_what_could_not_be_read() {
        let cluster = cluster();
        cluster.update(|s| {
            for (group, resource, kind) in [
                ("k8up.io", "schedules", "Schedule"),
                ("k8up.io", "backups", "Backup"),
                ("velero.io", "schedules", "Schedule"),
                ("velero.io", "backups", "Backup"),
            ] {
                s.served
                    .push(ServedResource::readable(group, "v1", resource, kind, true));
            }
            s.forbidden_in_namespaces
                .insert("schedules.velero.io".to_owned());
            crate::velero::run_velero(s, "velero");
            if let Some(objects) = s.objects.get_mut("shop") {
                objects.persistent_volume_claims.push(
                    serde_json::from_value(json!({
                        "metadata": {"name": "uploads", "namespace": "shop",
                                     "annotations": {"k8up.io/backup": "true"}},
                        "spec": {"accessModes": ["ReadWriteOnce"]}
                    }))
                    .unwrap(),
                );
            }
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "k8up.io/v1", "kind": "Schedule",
                    "metadata": {"name": "nightly", "namespace": "shop"},
                    "spec": {"backup": {"schedule": "0 2 * * *"}}
                }))
                .unwrap(),
            );
        });
        let backups = get(&cluster, "/api/v1/projects/shop/backups").await;
        let uploads = backups["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["target"]["name"] == "uploads")
            .unwrap();
        assert_eq!(uploads["scheduledBy"], json!(["k8up:shop/nightly"]));
        assert_eq!(uploads["state"], "unknown");
        assert_eq!(uploads["errors"][0]["reason"], "Forbidden");
        assert_eq!(uploads["errors"][0]["details"]["group"], "velero.io");
        let error = |module: &str| {
            crate::read_error(
                backups["providers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|p| p["module"] == module)
                    .unwrap(),
            )
            .to_owned()
        };
        assert_eq!(error("k8up"), "");
        assert_eq!(error("velero"), "Forbidden");
        assert_eq!(error("cloudnative-pg"), "NotFound");
        let installs: Vec<&Value> = backups["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| &p["component"]["id"])
            .collect();
        assert_eq!(
            installs,
            [&json!("k8up"), &json!("velero"), &json!("cloudnative-pg")]
        );
        assert_eq!(backups["errors"][0]["details"]["kind"], "schedules");
        assert_eq!(whole(&backups)["state"], "unknown");
    }

    /// The row of the whole project.
    fn whole(backups: &Value) -> &Value {
        backups["coverage"].as_array().unwrap().last().unwrap()
    }

    #[tokio::test]
    async fn the_cluster_backups_say_whether_they_cover_the_project_and_how_the_last_went() {
        let cluster = cluster();
        let velero = |kind: &str, spec: Value, status: Value| -> zeabur_kube::DynamicObject {
            serde_json::from_value(json!({
                "apiVersion": "velero.io/v1", "kind": kind,
                "metadata": {"name": "zeabur", "namespace": "velero",
                             "labels": {"velero.io/schedule-name": "zeabur"}},
                "spec": spec, "status": status
            }))
            .unwrap()
        };
        let coverage = get(&cluster, "/api/v1/projects/shop/backups").await;
        assert_eq!(whole(&coverage)["state"], "unscheduled");

        cluster.update(|s| {
            for (resource, kind) in [("schedules", "Schedule"), ("backups", "Backup")] {
                s.served.push(ServedResource::readable(
                    "velero.io",
                    "v1",
                    resource,
                    kind,
                    true,
                ));
            }
            crate::velero::run_velero(s, "velero");
        });
        let coverage = get(&cluster, "/api/v1/projects/shop/backups").await;
        assert_eq!(whole(&coverage)["state"], "unscheduled");

        cluster.update(|s| {
            s.dynamic.push(velero(
                "Schedule",
                json!({"schedule": "0 3 * * *",
                       "template": {"includedNamespaces": ["shop"]}}),
                json!({}),
            ));
        });
        let coverage = get(&cluster, "/api/v1/projects/shop/backups").await;
        assert_eq!(whole(&coverage)["state"], "waiting");

        cluster.update(|s| {
            s.dynamic.push(velero(
                "Backup",
                json!({"includedNamespaces": ["shop"]}),
                json!({"phase": "Completed", "startTimestamp": "2026-10-23T03:00:00Z",
                       "completionTimestamp": "2026-10-23T03:10:00Z"}),
            ));
        });
        let coverage = get(&cluster, "/api/v1/projects/shop/backups").await;
        assert_eq!(whole(&coverage)["state"], "ok");
        assert_eq!(whole(&coverage)["restorableTo"], "2026-10-23T03:10:00Z");
    }

    /// A claim of a StatefulSet a `MariaDB` controls and a claim a CloudNativePG `Cluster`
    /// controls are their databases' data: they get no volume row and no volume advice. The
    /// standalone claim keeps its advice and the `Cluster` without a `ScheduledBackup` keeps its
    /// warning. Without the StatefulSets, a claim from a claim template counts as a volume.
    #[tokio::test]
    async fn a_database_operators_claims_get_no_volume_backup_advice() {
        let cluster = cluster();
        cluster.update(|s| {
            for (resource, kind) in [
                ("clusters", "Cluster"),
                ("scheduledbackups", "ScheduledBackup"),
                ("backups", "Backup"),
            ] {
                s.served.push(ServedResource::readable(
                    "postgresql.cnpg.io",
                    "v1",
                    resource,
                    kind,
                    true,
                ));
            }
            let objects = s.objects.get_mut("shop").unwrap();
            objects.stateful_sets.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "mariadb", "namespace": "shop", "uid": "sts-mariadb",
                        "ownerReferences": [{"apiVersion": "k8s.mariadb.com/v1alpha1",
                            "kind": "MariaDB", "name": "mariadb", "uid": "mariadb-1",
                            "controller": true}]},
                    "spec": {"serviceName": "mariadb",
                        "selector": {"matchLabels": {"app": "mariadb"}},
                        "template": {"metadata": {"labels": {"app": "mariadb"}},
                            "spec": {"containers": [{"name": "mariadb", "image": "mariadb:11.4"}]}},
                        "volumeClaimTemplates": [{"metadata": {"name": "storage"}}]}
                }))
                .unwrap(),
            );
            for claim in [
                json!({"name": "storage-mariadb-0", "namespace": "shop", "uid": "pvc-1"}),
                json!({"name": "pg-1", "namespace": "shop", "uid": "pvc-2",
                    "ownerReferences": [{"apiVersion": "postgresql.cnpg.io/v1",
                        "kind": "Cluster", "name": "pg", "uid": "cluster-pg",
                        "controller": true}]}),
                json!({"name": "uploads", "namespace": "shop", "uid": "pvc-3"}),
            ] {
                objects
                    .persistent_volume_claims
                    .push(serde_json::from_value(json!({"metadata": claim})).unwrap());
            }
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                    "metadata": {"name": "pg", "namespace": "shop", "uid": "cluster-pg"},
                    "spec": {"instances": 1}
                }))
                .unwrap(),
            );
        });

        let rows = |backups: &Value| -> Vec<String> {
            let coverage = backups["coverage"].as_array().unwrap();
            let name = |c: &Value| c["target"]["name"].as_str().unwrap().to_owned();
            coverage.iter().map(name).collect()
        };
        let backups = get(&cluster, "/api/v1/projects/shop/backups").await;
        assert_eq!(rows(&backups), ["uploads", "pg", "shop"]);
        let gaps = get(&cluster, "/api/v1/projects/shop/gaps").await;
        let subjects = |rule: &str| -> Vec<&str> {
            gaps["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|g| g["rule"] == rule)
                .map(|g| g["subject"]["name"].as_str().unwrap())
                .collect()
        };
        assert_eq!(subjects("volume-without-backup"), ["uploads"]);
        assert_eq!(subjects("database-without-backup"), ["pg"]);

        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("statefulsets.apps".to_owned());
        });
        let refused = get(&cluster, "/api/v1/projects/shop/backups").await;
        assert_eq!(
            rows(&refused),
            ["storage-mariadb-0", "uploads", "pg", "shop"]
        );
        assert_eq!(refused["errors"][0]["details"]["kind"], "statefulsets");
    }

    #[tokio::test]
    async fn runtime_alerts_are_falcos_report_results_or_say_why_there_are_none() {
        let cluster = cluster();
        let alerts = get(&cluster, "/api/v1/projects/shop/alerts").await;
        assert_eq!(crate::read_error(&alerts), "NotFound");

        cluster.update(|s| {
            for (resource, kind) in [
                ("policyreports", "PolicyReport"),
                ("clusterpolicyreports", "ClusterPolicyReport"),
            ] {
                s.served.push(ServedResource::readable(
                    "wgpolicyk8s.io",
                    "v1alpha2",
                    resource,
                    kind,
                    resource == "policyreports",
                ));
            }
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "wgpolicyk8s.io/v1alpha2", "kind": "PolicyReport",
                    "metadata": {"name": "falco-policy-report", "namespace": "shop"},
                    "results": [{
                        "rule": "Terminal shell in container", "source": "Falco",
                        "severity": "low", "policy": "syscall",
                        "message": "Notice A shell was spawned in a container",
                        "timestamp": {"seconds": 1_792_679_654_i64, "nanos": 0},
                        "properties": {"k8s.pod.name": "web-7c9d8-abcde", "container.name": "web"}
                    }]
                }))
                .unwrap(),
            );
        });
        let alerts = get(&cluster, "/api/v1/projects/shop/alerts").await;
        assert_eq!(crate::read_error(&alerts), "");
        assert_eq!(alerts["items"][0]["rule"], "Terminal shell in container");
        assert_eq!(alerts["items"][0]["pod"], "web-7c9d8-abcde");
        assert_eq!(alerts["items"][0]["origin"]["kind"], "PolicyReport");
        let cluster_alerts = get(&cluster, "/api/v1/cluster/alerts").await;
        assert_eq!(crate::read_error(&cluster_alerts), "");
        assert_eq!(cluster_alerts["items"], json!([]));

        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("policyreports.wgpolicyk8s.io".to_owned());
            s.forbidden_resources
                .insert("clusterpolicyreports.wgpolicyk8s.io".to_owned());
        });
        let alerts = get(&cluster, "/api/v1/projects/shop/alerts").await;
        assert_eq!(crate::read_error(&alerts), "Forbidden");
        assert_eq!(alerts["items"], json!([]));
        assert_eq!(alerts["errors"][0]["details"]["kind"], "policyreports");
        let cluster_alerts = get(&cluster, "/api/v1/cluster/alerts").await;
        assert_eq!(crate::read_error(&cluster_alerts), "Forbidden");
    }

    #[tokio::test]
    async fn builds_give_each_run_its_pod_or_say_the_builder_is_missing() {
        let cluster = cluster();
        let missing = get(&cluster, "/api/v1/projects/shop/builds").await;
        assert_eq!(crate::read_error(&missing), "NotFound");
        assert_eq!(missing["component"]["id"], "zeabur-builder");
        cluster.update(|s| {
            for (resource, kind) in [("builds", "Build"), ("buildruns", "BuildRun")] {
                s.served.push(ServedResource::readable(
                    "builder.zeabur.com",
                    "v1alpha1",
                    resource,
                    kind,
                    true,
                ));
            }
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                    "metadata": {"name": "web", "namespace": "shop"},
                    "spec": {"builderRef": "dockerfile",
                        "source": {"type": "git", "git": {"url": "https://example.com/acme/web", "ref": "main"}}},
                    "status": {"lastSuccessfulRun": {"name": "web-x0",
                        "image": "zot:5000/shop/web:main-1-abc@sha256:00"}}
                }))
                .unwrap(),
            );
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
                    "metadata": {"name": "web-x1", "namespace": "shop",
                        "creationTimestamp": "2026-10-23T08:00:00Z"},
                    "spec": {"buildRef": "web", "revision": "1ce75d01b6978863647da42557a707a479da3a51"},
                    "status": {"phase": "Building"}
                }))
                .unwrap(),
            );
            if let Some(objects) = s.objects.get_mut("shop") {
                objects.pods.push(
                    serde_json::from_value(json!({
                        "metadata": {"name": "web-x1-abcde", "namespace": "shop",
                            "labels": {"builder.zeabur.com/buildrun": "web-x1"}},
                        "spec": {"initContainers": [{"name": "fetch"}],
                            "containers": [{"name": "build"}]}
                    }))
                    .unwrap(),
                );
            }
        });
        let builds = get(&cluster, "/api/v1/projects/shop/builds").await;
        assert_eq!(crate::read_error(&builds), "");
        assert_eq!(builds["builds"][0]["repository"], "zot:5000/shop/web");
        assert_eq!(builds["runs"]["items"][0]["name"], "web-x1");
        assert_eq!(builds["runs"]["items"][0]["pod"], "web-x1-abcde");
        assert_eq!(
            builds["runs"]["items"][0]["containers"],
            json!(["fetch", "build"])
        );
        assert_eq!(builds["runs"]["items"][0].get("node"), None);
    }

    /// While the first image of a service is built, its problems are not listed. A route that its
    /// Gateway refused is a suggestion for that time, and is told once before and after it.
    #[tokio::test]
    async fn a_refused_route_is_told_while_the_first_image_is_built() {
        fn from<T: serde::de::DeserializeOwned>(value: Value) -> T {
            serde_json::from_value(value).unwrap()
        }
        let cluster = cluster();
        let of_builder = |kind: &str, name: &str, fields: Value| {
            let mut object = json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": kind,
                "metadata": {"name": name, "namespace": "shop",
                    "creationTimestamp": "2026-10-23T08:00:00Z"}
            });
            object
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            from(object)
        };
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let image = "zot:5000/shop/site:pending";
            objects.deployments.push(from(json!({
                "metadata": {"name": "site", "namespace": "shop", "uid": "site"},
                "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "site"}},
                    "template": {"metadata": {"labels": {"app": "site"}},
                        "spec": {"containers": [{"name": "site", "image": image}]}}}
            })));
            let sets = s.replica_sets.entry("shop".to_owned()).or_default();
            sets.push(from(json!({"metadata": {
                "name": "site-1", "namespace": "shop", "uid": "site-1",
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                    "name": "site", "uid": "site", "controller": true}]
            }})));
            objects.pods.push(from(json!({
                "metadata": {"name": "site-1-a", "namespace": "shop", "labels": {"app": "site"},
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                        "name": "site-1", "uid": "site-1", "controller": true}]},
                "spec": {"containers": [{"name": "site", "image": image}]},
                "status": {"phase": "Pending", "containerStatuses": [{"name": "site",
                    "image": image, "imageID": "", "ready": false, "restartCount": 0,
                    "state": {"waiting": {"reason": "ImagePullBackOff"}}}]}
            })));
            objects.services.push(from(json!({
                "metadata": {"name": "site", "namespace": "shop"},
                "spec": {"selector": {"app": "site"}, "ports": [{"port": 80}]}
            })));
            objects.http_routes.push(from(json!({
                "metadata": {"name": "site", "namespace": "shop"},
                "spec": {"parentRefs": [{"name": "public"}],
                    "rules": [{"backendRefs": [{"name": "site", "port": 80}]}]},
                "status": {"parents": [{"parentRef": {"name": "public"}, "controllerName": "x",
                    "conditions": [{"type": "Accepted", "status": "False",
                        "reason": "NotAllowedByListeners", "message": "",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"}]}]}
            })));
            s.served.push(ServedResource::readable(
                "gateway.networking.k8s.io",
                "v1",
                "gateways",
                "Gateway",
                true,
            ));
            s.dynamic.push(from(json!({
                "apiVersion": "gateway.networking.k8s.io/v1", "kind": "Gateway",
                "metadata": {"name": "public", "namespace": "shop"}
            })));
        });
        let told = async || {
            let gaps = get(&cluster, "/api/v1/projects/shop/gaps").await;
            let problems = get(&cluster, "/api/v1/projects/shop/problems").await;
            (
                gaps["items"]
                    .to_string()
                    .contains("gap.danglingRoute.notAccepted"),
                problems["items"]
                    .to_string()
                    .contains("diagnosis.routeNotAccepted.cause"),
            )
        };
        assert_eq!(told().await, (false, true));
        cluster.update(|s| {
            let builder = |resource, kind| {
                ServedResource::readable("builder.zeabur.com", "v1alpha1", resource, kind, true)
            };
            s.served
                .extend([builder("builds", "Build"), builder("buildruns", "BuildRun")]);
            s.dynamic.push(of_builder(
                "Build",
                "site",
                json!({"spec": {"builderRef": "dockerfile",
                    "source": {"type": "git",
                        "git": {"url": "https://example.com/acme/site", "ref": "main"}},
                    "output": {"image": "zot:5000/shop/site"}}}),
            ));
            s.dynamic.push(of_builder(
                "BuildRun",
                "site-x1",
                json!({"spec": {"buildRef": "site", "revision": "main"},
                    "status": {"phase": "Building"}}),
            ));
        });
        assert_eq!(told().await, (true, false));
    }

    #[tokio::test]
    async fn a_build_names_the_node_of_the_builder_that_ran_it() {
        let node = async |daemon: Value, status: Value| {
            let cluster = cluster();
            cluster.update(|s| {
                for (resource, kind) in [("builds", "Build"), ("buildruns", "BuildRun")] {
                    s.served.push(ServedResource::readable(
                        "builder.zeabur.com",
                        "v1alpha1",
                        resource,
                        kind,
                        true,
                    ));
                }
                s.dynamic.push(
                    serde_json::from_value(json!({
                        "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
                        "metadata": {"name": "web-x1", "namespace": "shop",
                            "creationTimestamp": "2026-10-23T08:00:00Z"},
                        "spec": {"buildRef": "web",
                            "revision": "1ce75d01b6978863647da42557a707a479da3a51"},
                        "status": status
                    }))
                    .unwrap(),
                );
                // A build before it, which the same buildkitd ran.
                s.dynamic.push(
                    serde_json::from_value(json!({
                        "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
                        "metadata": {"name": "web-x0", "namespace": "shop",
                            "creationTimestamp": "2026-10-23T07:00:00Z"},
                        "spec": {"buildRef": "web",
                            "revision": "1ce75d01b6978863647da42557a707a479da3a51"},
                        "status": {"phase": "Succeeded", "buildkitdInstance": "buildkitd-shop-0",
                            "completionTime": "2026-10-23T07:05:00Z"}
                    }))
                    .unwrap(),
                );
                if let Some(objects) = s.objects.get_mut("shop") {
                    objects.pods.push(
                        serde_json::from_value(json!({
                            "metadata": {"name": "web-x1-abcde", "namespace": "shop",
                                "labels": {"builder.zeabur.com/buildrun": "web-x1"}},
                            "spec": {"nodeName": "job-node",
                                "containers": [{"name": "build"}]}
                        }))
                        .unwrap(),
                    );
                }
                s.objects.insert(
                    "builder-system".to_owned(),
                    NamespaceObjects {
                        namespace: "builder-system".to_owned(),
                        pods: vec![
                            serde_json::from_value(json!({
                                "metadata": {"name": "buildkitd-shop-0",
                                    "namespace": "builder-system", "creationTimestamp": daemon},
                                "spec": {"nodeName": "daemon-node", "containers": []}
                            }))
                            .unwrap(),
                        ],
                        ..NamespaceObjects::default()
                    },
                );
            });
            let builds = get(&cluster, "/api/v1/projects/shop/builds").await;
            let runs = builds["runs"]["items"].as_array().unwrap();
            let run = runs.iter().find(|run| run["name"] == "web-x1").unwrap();
            run["node"].clone()
        };
        let (during, later) = (json!("2026-10-23T07:59:00Z"), json!("2026-10-23T09:00:00Z"));
        let finished = json!({"phase": "Succeeded", "buildkitdInstance": "buildkitd-shop-0",
            "completionTime": "2026-10-23T08:05:00Z"});
        assert_eq!(node(during.clone(), finished.clone()).await, "daemon-node");
        assert_eq!(node(later, finished).await, Value::Null, "another ran it");
        let waits = json!({"phase": "Pending"});
        assert_eq!(node(during, waits).await, Value::Null, "none runs it yet");
    }

    /// The test cluster with a custom resource besides the built-in kinds.
    fn cluster_with_a_certificate() -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "cert-manager.io",
                "v1",
                "certificates",
                "Certificate",
                true,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "cert-manager.io/v1", "kind": "Certificate",
                    "metadata": {"name": "shop-tls", "namespace": "shop",
                        "creationTimestamp": "2026-10-15T00:00:00Z", "uid": "u-1",
                        "labels": {"app.kubernetes.io/managed-by": "Helm"}},
                    "spec": {"secretName": "shop-tls", "dnsNames": ["shop.example.test"]},
                    "status": {"conditions": [{"type": "Ready", "status": "True"}]}
                }))
                .unwrap(),
            );
        });
        cluster
    }

    fn kind_of(list: &Value, kind: &str) -> Option<Value> {
        list["items"]
            .as_array()?
            .iter()
            .find(|k| k["kind"] == kind)
            .cloned()
    }

    #[tokio::test]
    async fn objects_are_listed_kinds_first() {
        let cluster = cluster_with_a_certificate();
        // Kinds first: every listable kind comes back; the usual ones are read at once.
        let list = get(&cluster, "/api/v1/projects/shop/objects").await;
        assert_eq!(list["id"], "projects/shop/objects");
        assert_eq!(list["scanned"], false);
        let config_maps = kind_of(&list, "ConfigMap").unwrap();
        assert_eq!(config_maps["curated"], true);
        assert_eq!(config_maps["listed"], true);
        assert_eq!(config_maps["access"], json!({"allowed": true}));
        assert_eq!(config_maps["items"][0]["name"], "aaa-unused");
        let ingresses = kind_of(&list, "Ingress").expect("empty usual kinds are named");
        assert_eq!(ingresses["listed"], true);
        let unread = kind_of(&list, "Certificate").expect("custom resources are named");
        assert_eq!(unread["listed"], false, "only usual kinds are read unasked");
        assert_eq!(unread["items"], json!([]));
        let events = kind_of(&list, "Event").unwrap();
        assert_eq!(events["generated"], true);
        assert_eq!(events["listed"], false);

        // Named kinds are read, generated ones included.
        let list = get(
            &cluster,
            "/api/v1/projects/shop/objects?kinds=cert-manager.io%2Fcertificates,events.k8s.io/events",
        )
        .await;
        let certificates = kind_of(&list, "Certificate").unwrap();
        assert_eq!(certificates["listed"], true);
        assert_eq!(certificates["group"], "cert-manager.io");
        assert_eq!(certificates["generated"], false);
        assert_eq!(certificates["items"][0]["name"], "shop-tls");
        assert_eq!(
            certificates["items"][0]["id"],
            "projects/shop/objects/cert-manager.io/v1/certificates/shop-tls"
        );
        assert_eq!(
            certificates["items"][0]["createdAt"],
            "2026-10-15T00:00:00Z"
        );
        assert_eq!(kind_of(&list, "Event").unwrap()["listed"], true);
        assert_eq!(
            kind_of(&list, "ConfigMap").unwrap()["listed"],
            false,
            "named kinds replace the usual ones"
        );

        // A scan reads every kind but the generated ones.
        let list = get(&cluster, "/api/v1/projects/shop/objects?all=true").await;
        assert_eq!(list["scanned"], true);
        assert_eq!(kind_of(&list, "Certificate").unwrap()["listed"], true);
        assert_eq!(kind_of(&list, "Event").unwrap()["listed"], false);
        let (status, ..) = call(
            app(&cluster),
            "GET",
            "/api/v1/projects/shop/objects?all=yes",
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_label_keeps_only_the_objects_that_carry_it() {
        let cluster = cluster_with_a_certificate();
        let list = get(
            &cluster,
            "/api/v1/projects/shop/objects?kinds=cert-manager.io/certificates&label=app.kubernetes.io/managed-by%3DHelm",
        )
        .await;
        let certificates = kind_of(&list, "Certificate").unwrap();
        assert_eq!(certificates["items"][0]["name"], "shop-tls");
        let list = get(
            &cluster,
            "/api/v1/projects/shop/objects?kinds=cert-manager.io/certificates&label=zeabur.com/database%3Dpg",
        )
        .await;
        let certificates = kind_of(&list, "Certificate").unwrap();
        assert_eq!(certificates["listed"], true);
        assert_eq!(
            certificates["items"],
            json!([]),
            "objects without the label are left out"
        );
        let (status, ..) = call(
            app(&cluster),
            "GET",
            "/api/v1/projects/shop/objects?label=nokey",
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_kind_refused_in_the_namespace_is_named_and_the_rest_is_served() {
        let cluster = cluster_with_a_certificate();
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let project = get(&cluster, "/api/v1/projects/shop").await;
        assert_eq!(project["errors"][0]["details"]["kind"], "secrets");
        assert_eq!(project["errors"][0]["code"], 403);
        assert_ne!(project["services"], json!([]), "the rest is served");

        let list = get(&cluster, "/api/v1/projects/shop/objects").await;
        assert_eq!(list["errors"][0]["details"]["kind"], "secrets");
        assert_eq!(
            kind_of(&list, "Secret").unwrap()["access"],
            json!({"allowed": false, "denied": true})
        );
        assert_eq!(kind_of(&list, "ConfigMap").unwrap()["listed"], true);
    }

    fn ports_of<'a>(project: &'a Value, service: &str) -> &'a Value {
        let endpoints = project["endpoints"].as_array().unwrap();
        &endpoints.iter().find(|e| e["name"] == service).unwrap()["ports"]
    }

    #[tokio::test]
    async fn a_node_port_lists_each_node_address_and_a_refused_node_read_is_named() {
        let cluster = cluster();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().services.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "legacy", "namespace": "shop"},
                    "spec": {"type": "NodePort", "selector": {"app": "web"},
                        "ports": [{"port": 80, "nodePort": 30080}]},
                }))
                .unwrap(),
            );
            s.nodes = vec![
                serde_json::from_value(json!({"metadata": {"name": "vps-1"},
                    "status": {"addresses": [{"type": "InternalIP", "address": "10.0.0.5"}]}}))
                .unwrap(),
            ];
        });
        let project = get(&cluster, "/api/v1/projects/shop").await;
        assert_eq!(
            ports_of(&project, "legacy")[0]["addresses"],
            json!([
                {"kind": "project", "address": "legacy:80"},
                {"kind": "cluster", "address": "legacy.shop.svc.cluster.local:80"},
                {"kind": "node", "address": "10.0.0.5:30080"},
            ])
        );

        cluster.update(|s| {
            s.forbidden_resources.insert("nodes".to_owned());
        });
        let refused = get(&cluster, "/api/v1/projects/shop").await;
        assert_eq!(refused["errors"][0]["details"]["kind"], "nodes");
        assert_eq!(ports_of(&refused, "legacy")[0]["nodePort"], 30080);
        assert_eq!(
            ports_of(&refused, "legacy")[0]["addresses"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn without_a_node_port_the_nodes_are_not_read() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_resources.insert("nodes".to_owned());
        });
        let project = get(&cluster, "/api/v1/projects/shop").await;
        assert_eq!(project["errors"], json!([]));
    }

    #[tokio::test]
    async fn a_run_that_completed_as_failed_reads_as_failed() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "k8up.io", "v1", "prunes", "Prune", true,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "k8up.io/v1", "kind": "Prune",
                    "metadata": {"name": "weekly", "namespace": "shop"},
                    "status": {"conditions": [{"type": "Completed", "status": "True",
                        "reason": "Failed", "message": "unable to open repository"}]}
                }))
                .unwrap(),
            );
        });
        let object = get(
            &cluster,
            "/api/v1/projects/shop/objects/k8up.io/v1/prunes/weekly",
        )
        .await;
        assert_eq!(
            object["readiness"],
            json!({"status": "failed", "reason": "conditionFailed"})
        );
        assert_eq!(object["failedCondition"], "Completed");
    }

    #[tokio::test]
    async fn a_status_that_does_not_read_is_an_error_not_no_readiness() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "k8up.io", "v1", "prunes", "Prune", true,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "k8up.io/v1", "kind": "Prune",
                    "metadata": {"name": "weekly", "namespace": "shop"},
                    "status": {"conditions": "Completed"}
                }))
                .unwrap(),
            );
        });
        let object = get(
            &cluster,
            "/api/v1/projects/shop/objects/k8up.io/v1/prunes/weekly",
        )
        .await;
        assert_eq!(object["readiness"], Value::Null);
        assert_eq!(object["errors"][0]["code"], 422);
        assert_eq!(object["errors"][0]["details"]["name"], "weekly");
    }

    #[tokio::test]
    async fn an_object_opens_by_its_kind_as_by_its_plural() {
        let cluster = cluster_with_a_certificate();
        let by_plural = get(
            &cluster,
            "/api/v1/projects/shop/objects/cert-manager.io/v1/certificates/shop-tls",
        )
        .await;
        let by_kind = get(
            &cluster,
            "/api/v1/projects/shop/objects/cert-manager.io/v1/Certificate/shop-tls",
        )
        .await;
        assert_eq!(by_kind, by_plural);
        let (status, _, body) = call(
            app(&cluster),
            "GET",
            "/api/v1/projects/shop/objects/cert-manager.io/v1/Widget/shop-tls",
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    #[tokio::test]
    async fn every_object_of_a_project_is_readable_as_yaml() {
        let cluster = cluster_with_a_certificate();
        let object = get(
            &cluster,
            "/api/v1/projects/shop/objects/cert-manager.io/v1/certificates/shop-tls",
        )
        .await;
        let yaml = object["yaml"].as_str().unwrap();
        assert!(
            yaml.starts_with("apiVersion: cert-manager.io/v1\nkind: Certificate\n"),
            "{yaml}"
        );
        assert!(yaml.contains("secretName: shop-tls"), "{yaml}");
        assert!(
            !yaml.contains("status") && !yaml.contains("creationTimestamp"),
            "{yaml}"
        );
        assert_eq!(object["origin"]["namespace"], "shop");
        assert_eq!(object["origin"]["uid"], "u-1");
        assert_eq!(object["provenance"]["tool"], "Helm");
        assert_eq!(
            object["status"],
            json!({"conditions": [{"type": "Ready", "status": "True"}]}),
            "the status comes beside the YAML"
        );

        for missing in [
            "/api/v1/projects/shop/objects/core/v1/secrets/nope",
            "/api/v1/projects/shop/objects/example.com/v1/widgets/a",
            "/api/v1/projects/shop/objects/core/v1/nodes/vps-1",
        ] {
            let (status, _, body) = call(app(&cluster), "GET", missing).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{missing}: {body}");
        }

        cluster.update(|s| {
            s.forbidden_namespaces.insert("shop".to_owned());
        });
        let (status, ..) = call(app(&cluster), "GET", "/api/v1/projects/shop/objects").await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // Every usual kind refused, but the rules review lists a custom kind: the refusals are
        // answered kind by kind, not as a project out of reach.
        cluster.update(|s| {
            s.access_rules.insert(
                "shop".to_owned(),
                Some(zeabur_kube::AccessRules {
                    rules: vec![zeabur_kube::AccessRule {
                        verbs: vec!["list".to_owned()],
                        groups: vec!["example.com".to_owned()],
                    }],
                    incomplete: false,
                }),
            );
        });
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/projects/shop/objects").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_ne!(json(&body)["errors"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn an_object_says_whether_you_may_change_and_delete_it() {
        let cluster = cluster_with_a_certificate();
        let uri = "/api/v1/projects/shop/objects/cert-manager.io/v1/certificates/shop-tls";
        let object = get(&cluster, uri).await;
        assert_eq!(
            (&object["canEdit"], &object["canDelete"]),
            (&json!({"allowed": true}), &json!({"allowed": true}))
        );

        cluster.update(|s| {
            s.refused_rights.insert("delete certificates".to_owned());
        });
        let object = get(&cluster, uri).await;
        assert_eq!(
            (&object["canEdit"], &object["canDelete"]),
            (
                &json!({"allowed": true}),
                &json!({"allowed": false, "denied": true})
            )
        );
    }

    #[tokio::test]
    async fn a_secret_yaml_has_its_values_in_base64_for_a_person_who_may_read_them() {
        use base64::Engine as _;
        let cluster = cluster();
        let binary = vec![0xFF, 0x00, 0x80, b'\n'];
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().secrets[0]
                .secret
                .metadata
                .resource_version = Some("v-read".to_owned());
            s.secret_values
                .get_mut("shop/db")
                .unwrap()
                .insert("blob".to_owned(), binary.clone());
        });
        let secret = get(&cluster, "/api/v1/projects/shop/objects/core/v1/secrets/db").await;
        assert_eq!(
            secret.pointer("/origin/resourceVersion"),
            Some(&json!("v-read"))
        );
        assert!(secret.get("status").is_none(), "a Secret has no status");
        let yaml = secret["yaml"].as_str().unwrap();
        let value = |key: &str| {
            let line = yaml
                .lines()
                .find_map(|l| l.strip_prefix(&format!("  {key}: ")))
                .unwrap_or_else(|| panic!("no {key} under data"));
            base64::engine::general_purpose::STANDARD
                .decode(line.trim_matches('"'))
                .unwrap()
        };
        assert!(yaml.contains("\ndata:\n"), "the YAML has data");
        assert_eq!(value("password"), SECRET_VALUE.as_bytes());
        assert_eq!(value("blob"), binary);
        let data = |key: &str| {
            base64::engine::general_purpose::STANDARD
                .decode(secret["secretData"][key].as_str().unwrap())
                .unwrap()
        };
        assert_eq!(data("password"), SECRET_VALUE.as_bytes());
        assert_eq!(data("blob"), binary);
        assert!(
            !yaml.contains("stringData"),
            "the cluster never returns stringData"
        );

        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let (status, cache, body) = call(
            app(&cluster),
            "GET",
            "/api/v1/projects/shop/objects/core/v1/secrets/db",
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(cache.as_deref(), Some("no-store"));
        let problem = json(&body);
        assert_eq!(problem["kind"], "forbidden");
        assert_eq!(
            problem["denied"],
            json!({"verb": "get", "group": "", "resource": "secrets", "namespace": "shop", "name": "db"})
        );
        assert!(!body.contains("yaml"), "a refusal is not an empty object");
    }

    #[tokio::test]
    async fn secret_values_stay_out_of_lists_and_pages_and_are_never_cached() {
        let cluster = cluster();
        for uri in [
            "/api/v1/projects",
            "/api/v1/projects/shop",
            "/api/v1/projects/shop/configmaps",
            "/api/v1/projects/shop/objects",
        ] {
            let (_, _, body) = call(app(&cluster), "GET", uri).await;
            assert!(!body.contains(SECRET_VALUE), "{uri} leaked the value");
        }
        assert_eq!(cluster.inspect(|s| s.secret_reads), Some(0));

        let (status, _, body) = call(
            app(&cluster),
            "GET",
            "/api/v1/projects/shop/secrets/db/reveal",
        )
        .await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");
        assert!(body.contains("does not accept GET"), "{body}");

        let (status, cache, body) = call(
            app(&cluster),
            "POST",
            "/api/v1/projects/shop/secrets/db/reveal",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(cache.as_deref(), Some("no-store"));
        let revealed = json(&body);
        assert_eq!(revealed["values"]["password"]["value"], SECRET_VALUE);
        assert_eq!(revealed["origin"]["kind"], "Secret");
        assert_eq!(cluster.inspect(|s| s.secret_reads), Some(1));
    }

    #[tokio::test]
    async fn the_secret_list_gives_names_and_keys_and_no_values() {
        let cluster = cluster();
        let (status, cache, body) =
            call(app(&cluster), "GET", "/api/v1/projects/shop/secrets").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(cache.as_deref(), Some("no-store"));
        assert!(!body.contains(SECRET_VALUE), "{body}");
        let list = json(&body);
        let db = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "db")
            .unwrap();
        assert_eq!(db, &json!({"name": "db", "keys": ["password"]}));

        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/projects/shop/secrets").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(
            json(&body)["denied"],
            json!({"verb": "list", "group": "", "resource": "secrets", "namespace": "shop"})
        );
    }

    #[tokio::test]
    async fn removing_the_right_denies_the_next_request_with_kubernetes_own_answer() {
        let cluster = cluster();
        let (status, ..) = call(app(&cluster), "GET", "/api/v1/projects/shop").await;
        assert_eq!(status, StatusCode::OK);

        cluster.update(|s| {
            s.forbidden_namespaces.insert("shop".to_owned());
        });
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/projects/shop").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let problem = json(&body);
        assert_eq!(problem["kind"], "forbidden");
        assert_eq!(problem["kubernetes"]["reason"], "Forbidden");
        assert!(problem["fix"].as_str().unwrap().contains("administrator"));
        // Every kind was refused; the first one read names the missing right.
        assert_eq!(
            problem["denied"],
            json!({"verb": "list", "group": "apps", "resource": "deployments", "namespace": "shop"})
        );

        // The list still answers; the project it cannot read has no health counts.
        let list = get(&cluster, "/api/v1/projects").await;
        assert_eq!(list["items"][0]["name"], "shop");
        assert!(list["items"][0].get("health").is_none());
    }

    #[tokio::test]
    async fn without_namespace_listing_the_person_is_told_how_to_go_on() {
        let cluster = cluster();
        cluster.update(|s| s.forbid_everything = true);
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/projects").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let problem = json(&body);
        let fix = problem["fix"].as_str().unwrap();
        assert!(fix.contains("`list` on `namespaces`"));
        assert_eq!(problem["kubernetes"]["reason"], "Forbidden");
        assert_eq!(
            problem["denied"],
            json!({"verb": "list", "group": "", "resource": "namespaces"})
        );
    }

    #[tokio::test]
    async fn logs_are_returned_as_lines() {
        let (status, _, body) = call(
            app(&cluster()),
            "GET",
            "/api/v1/projects/shop/pods/web-1/logs?container=web",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let body = json(&body);
        assert_eq!(body["lines"], json!(["one", "two"]));
        assert_eq!(body["origin"]["fieldPath"], "spec.containers{web}");
        assert_eq!(body["origin"]["namespace"], "shop");

        let (status, _, body) = call(
            app(&cluster()),
            "GET",
            "/api/v1/projects/shop/pods/web-1/logs/follow",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "data: one\n\ndata: two\n\n");
    }

    #[tokio::test]
    async fn a_log_stream_is_reported_when_it_opens_and_a_refused_one_or_a_snapshot_is_not() {
        let cluster = cluster();
        let (used, seen) = recorder();
        let app = || TestApi::new(&cluster).with_used(Arc::clone(&used)).router();
        for path in ["logs", "logs/follow?previous=true"] {
            let uri = format!("/api/v1/projects/shop/pods/web-1/{path}");
            call(app(), "GET", &uri).await;
            assert_eq!(taken(&seen), [], "{path}");
        }
        let uri = "/api/v1/projects/shop/pods/web-1/logs/follow";
        let (status, ..) = call(app(), "GET", uri).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(taken(&seen), [Feature::LogsViewed]);
    }

    #[tokio::test]
    async fn a_log_the_kubelet_cannot_give_is_a_problem_not_a_line() {
        let cluster = cluster();
        // The pod has not restarted: kube-apiserver passes the kubelet's 400 on.
        for path in ["logs?previous=true", "logs/follow?previous=true"] {
            let (status, _, body) = call(
                app(&cluster),
                "GET",
                &format!("/api/v1/projects/shop/pods/web-1/{path}"),
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            let problem = json(&body);
            assert_eq!(problem["kind"], "log-unavailable", "{path}");
            assert_eq!(problem["unavailableLog"], "no-previous-run", "{path}");
            assert_eq!(problem["kubernetes"]["code"], 400, "{path}");
        }
    }

    #[tokio::test]
    async fn the_cluster_has_a_version_and_capabilities_for_those_who_can_see_it_all() {
        let cluster = cluster();
        cluster.update(|s| {
            s.name = "k3d-zeabur".to_owned();
            s.version = "v1.36.5+k3s1".to_owned();
        });
        let about = get(&cluster, "/api/v1/cluster").await;
        assert_eq!(
            about,
            json!({"name": "k3d-zeabur", "nameSource": "kubeconfig",
                   "kubernetesVersion": "v1.36.5+k3s1", "distribution": "k3s", "domains": {}, "builds": {},
                   "can": {"changeNodes": {"allowed": true}, "deleteNodes": {"allowed": true}, "changeBackups": {"allowed": true}}})
        );

        let capabilities = get(&cluster, "/api/v1/cluster/capabilities").await;
        assert!(capabilities["items"][0]["name"].is_string());
        let mut sorted = names(&capabilities);
        sorted.sort();
        assert_eq!(names(&capabilities), sorted);
        assert!(capabilities["catalogueCommit"].is_string());
        assert!(capabilities.get("recommended").is_none(), "{capabilities}");

        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "apiextensions.k8s.io",
                "v1",
                "customresourcedefinitions",
                "CustomResourceDefinition",
                false,
            ));
            s.forbidden_resources
                .insert("customresourcedefinitions.apiextensions.k8s.io".to_owned());
        });
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/cluster/capabilities").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(!body.contains("\"items\""), "{body}");
        assert_eq!(get(&cluster, "/api/v1/cluster").await, about);
    }

    fn node(name: &str, kubelet: &str, cordoned: bool) -> Node {
        serde_json::from_value(json!({
            "metadata": {"name": name, "labels": {"node-role.kubernetes.io/control-plane": "true"}},
            "spec": {"unschedulable": cordoned},
            "status": {
                "capacity": {"cpu": "2", "memory": "2Gi", "pods": "110"},
                "allocatable": {"cpu": "1900m", "memory": "1800Mi", "pods": "110"},
                "conditions": [{"type": "Ready", "status": "True"},
                               {"type": "MemoryPressure", "status": "True", "reason": "KubeletHasInsufficientMemory"}],
                "nodeInfo": {"kubeletVersion": kubelet, "kubeProxyVersion": "", "osImage": "Debian",
                    "kernelVersion": "6.12", "architecture": "arm64", "operatingSystem": "linux",
                    "containerRuntimeVersion": "containerd://2.1", "machineID": "", "systemUUID": "", "bootID": ""}
            }
        }))
        .unwrap()
    }

    fn with_nodes() -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| {
            s.version = "v1.34.10+k3s1".to_owned();
            s.nodes = vec![node("vps-1", "v1.34.10+k3s1", false)];
            if let Some(shop) = s.objects.get_mut("shop") {
                let mut pod = serde_json::to_value(&shop.pods[0]).unwrap();
                pod["spec"]["nodeName"] = json!("vps-1");
                pod["spec"]["containers"][0]["resources"] =
                    json!({"requests": {"cpu": "250m", "memory": "512Mi"}, "limits": {"memory": "1Gi"}});
                shop.pods = vec![serde_json::from_value(pod).unwrap()];
            }
        });
        cluster
    }

    #[tokio::test]
    async fn nodes_sum_their_pods_requests_against_allocatable() {
        let cluster = with_nodes();
        let list = get(&cluster, "/api/v1/cluster/nodes").await;
        let node = &list["items"][0];
        assert_eq!(node["id"], "cluster/nodes/vps-1");
        assert_eq!(node["roles"], json!(["control-plane"]));
        assert_eq!(
            node["readiness"],
            json!({"status": "current", "reason": "ready"})
        );
        assert!(
            node["conditions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["type"] == "MemoryPressure" && c["status"] == "True"),
            "{node}"
        );
        assert_eq!(
            node["allocatable"],
            json!({"cpu": "1900m", "memory": "1800Mi", "pods": "110"})
        );
        assert_eq!(
            node["requests"],
            json!({"cpu": "250m", "memory": "512Mi", "pods": "1"})
        );
        assert_eq!(node["limits"]["memory"], "1Gi");
        assert!(node.get("usage").is_none());
        assert_eq!(list["usageError"]["code"], 404);
        assert_eq!(list["podScan"], "complete");
        assert_eq!(list["totals"]["requests"]["cpu"], "250m");

        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "metrics.k8s.io",
                "v1beta1",
                "nodes",
                "NodeMetrics",
                false,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "metrics.k8s.io/v1beta1", "kind": "NodeMetrics",
                    "metadata": {"name": "vps-1"},
                    "usage": {"cpu": "480m", "memory": "1Gi"}
                }))
                .unwrap(),
            );
            s.forbidden_resources.insert("pods".to_owned());
        });
        let list = get(&cluster, "/api/v1/cluster/nodes").await;
        assert_eq!(list["items"][0]["usage"]["cpu"], "480m");
        assert_eq!(list["items"][0]["usage"]["memory"], "1Gi");
        assert!(list.get("usageError").is_none());
        assert_eq!(list["podScan"], "unreadable");
        assert!(list["items"][0].get("requests").is_none());
        assert_eq!(list["errors"][0]["details"]["kind"], "pods");

        cluster.update(|s| {
            s.forbidden_resources
                .insert("nodes.metrics.k8s.io".to_owned());
        });
        assert_eq!(
            get(&cluster, "/api/v1/cluster/nodes").await["usageError"]["details"]["kind"],
            "nodes"
        );
        cluster.update(|s| {
            s.forbidden_resources.insert("nodes".to_owned());
        });
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/cluster/nodes").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("`list` on `nodes`"), "{body}");
    }

    #[tokio::test]
    async fn a_service_on_two_nodes_has_its_projects_rights() {
        let cluster = with_nodes();
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.deployments
                .first_mut()
                .unwrap()
                .metadata
                .creation_timestamp =
                Some(serde_json::from_value(json!("2026-01-02T03:04:05Z")).unwrap());
            let first = shop.pods.first_mut().unwrap();
            first
                .metadata
                .labels
                .as_mut()
                .unwrap()
                .insert("pod-template-hash".to_owned(), "5d8f".to_owned());
            let mut other = first.clone();
            other.metadata.name = Some("web-2".to_owned());
            other.spec.as_mut().unwrap().node_name = Some("vps-2".to_owned());
            shop.pods.push(other);
            s.forbidden_writes.insert("Namespace/shop".to_owned());
            s.refused_rights.insert("get pods/log".to_owned());
        });
        let data = get(&cluster, "/api/v1/cluster/nodes/vps-1/services").await;
        let actions = data.pointer("/items/0/actions").unwrap();
        assert_eq!(actions.get("name"), Some(&json!("web")));
        assert_eq!(actions.get("kind"), Some(&json!("Deployment")));
        assert_eq!(actions.get("elsewhere"), Some(&json!(true)));
        assert_eq!(actions.get("canChange"), Some(&json!(false)));
        assert_eq!(actions.get("canReadLogs"), Some(&json!(false)));
        assert!(data.pointer("/items/0/usage").is_none());
        assert_eq!(
            actions.get("createdAt"),
            Some(&json!("2026-01-02T03:04:05Z"))
        );
    }

    #[tokio::test]
    async fn incomplete_placement_is_unknown() {
        let cluster = with_nodes();
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.pods
                .first_mut()
                .unwrap()
                .metadata
                .labels
                .as_mut()
                .unwrap()
                .insert("pod-template-hash".to_owned(), "5d8f".to_owned());
            s.forbidden_resources.insert("pods".to_owned());
        });
        let data = get(&cluster, "/api/v1/cluster/nodes/vps-1/services").await;
        let actions = data.pointer("/items/0/actions").unwrap();
        assert!(actions.get("elsewhere").is_none(), "{actions}");
    }

    #[tokio::test]
    async fn missing_cpu_does_not_hide_node_memory() {
        let cluster = with_nodes();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "metrics.k8s.io",
                "v1beta1",
                "nodes",
                "NodeMetrics",
                false,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "metrics.k8s.io/v1beta1", "kind": "NodeMetrics",
                    "metadata": {"name": "vps-1"}, "usage": {"memory": "1Gi"}
                }))
                .unwrap(),
            );
        });
        let list = get(&cluster, "/api/v1/cluster/nodes").await;
        assert_eq!(
            list.pointer("/items/0/usage"),
            Some(&json!({"memory": "1Gi"}))
        );
    }

    #[tokio::test]
    async fn health_names_only_the_failing_checks_and_a_refusal_is_its_own_403() {
        let cluster = with_nodes();
        let health = get(&cluster, "/api/v1/cluster/health").await;
        assert_eq!(health["failing"], json!([]));
        assert_eq!(health["leaders"], json!([]));

        cluster.update(|s| {
            s.readyz = "[+]ping ok\n[-]etcd failed: reason withheld\n[+]log ok\n\
                        readyz check failed\n"
                .to_owned();
        });
        let health = get(&cluster, "/api/v1/cluster/health").await;
        assert_eq!(health["checks"], 3);
        assert_eq!(
            health["failing"],
            json!([{"name": "etcd", "reason": "reason withheld"}])
        );

        cluster.update(|s| {
            s.forbidden_resources.insert("/readyz".to_owned());
        });
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/cluster/health").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("`/readyz`"), "{body}");
    }

    #[tokio::test]
    async fn upgrades_warn_of_end_of_life_from_the_bundled_table() {
        let cluster = with_nodes();
        let on = |clock: fn() -> Timestamp| {
            let app = TestApi::new(&cluster).with_clock(clock).router();
            async move {
                let (status, _, body) = call(app, "GET", "/api/v1/cluster/upgrades").await;
                assert_eq!(status, StatusCode::OK, "{body}");
                json(&body)
            }
        };
        let before = on(|| "2026-10-15T00:00:00Z".parse().unwrap()).await;
        assert_eq!(before["minor"], "1.34");
        assert_eq!(before["release"]["endOfLifeOn"], "2026-10-27");
        assert!(before.get("patch").is_none() && before.get("nextMinor").is_none());
        assert!(before.get("updateCheck").is_none() && before.get("latestFrom").is_none());
        assert_eq!(before["states"], json!(["maintenance"]));
        let after = on(|| "2026-10-28T00:00:00Z".parse().unwrap()).await;
        assert_eq!(after["states"], json!(["end-of-life"]));
    }

    fn plans_served() -> ServedResource {
        ServedResource::readable("upgrade.cattle.io", "v1", "plans", "Plan", true)
    }

    #[tokio::test]
    async fn upgrades_take_newer_versions_from_the_plans() {
        let cluster = with_nodes();
        cluster.update(|s| {
            s.served.push(plans_served());
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
                    "metadata": {"name": "server", "namespace": "system-upgrade"},
                    "spec": {"channel": "https://update.k3s.io/v1-release/channels/stable",
                             "upgrade": {"image": "rancher/k3s-upgrade"}},
                    "status": {"latestVersion": "v1.34.12-k3s1"}
                }))
                .unwrap(),
            );
        });
        let upgrades = get(&cluster, "/api/v1/cluster/upgrades").await;
        assert_eq!(upgrades["patch"], "v1.34.12-k3s1");
        assert!(
            upgrades["states"]
                .as_array()
                .unwrap()
                .contains(&json!("patch-available"))
        );

        // Nodes the person may not list leave the version picture standing.
        cluster.update(|s| {
            s.forbidden_resources.insert("nodes".to_owned());
        });
        let upgrades = get(&cluster, "/api/v1/cluster/upgrades").await;
        assert_eq!(upgrades["errors"][0]["details"]["kind"], "nodes");
        assert_eq!(upgrades["kubernetesVersion"], "v1.34.10+k3s1");
    }

    #[tokio::test]
    async fn upgrades_with_plans_refused_say_so() {
        let cluster = with_nodes();
        cluster.update(|s| {
            s.forbidden_resources
                .insert("plans.upgrade.cattle.io".to_owned());
        });
        // Not installed: discovery says so before any permission matters, so nothing is called
        // missing.
        let upgrades = get(&cluster, "/api/v1/cluster/upgrades").await;
        assert!(
            upgrades.get("errors").is_none_or(|u| u == &json!([])),
            "{upgrades}"
        );

        // Installed but refused: say which permission is missing.
        cluster.update(|s| s.served.push(plans_served()));
        let upgrades = get(&cluster, "/api/v1/cluster/upgrades").await;
        assert_eq!(upgrades["errors"][0]["details"]["kind"], "plans");
        assert!(upgrades.get("patch").is_none());
    }

    #[tokio::test]
    async fn a_plan_that_does_not_read_is_named() {
        let cluster = with_nodes();
        cluster.update(|s| {
            s.served.push(plans_served());
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
                    "metadata": {"name": "server", "namespace": "system-upgrade"},
                    "spec": {"channel": 7, "upgrade": {"image": "rancher/k3s-upgrade"}}
                }))
                .unwrap(),
            );
        });
        let upgrades = get(&cluster, "/api/v1/cluster/upgrades").await;
        assert_eq!(upgrades["errors"][0]["details"]["kind"], "Plan");
        assert_eq!(upgrades["errors"][0]["details"]["name"], "server");
    }

    #[tokio::test]
    async fn cluster_events_filter_by_type_and_age_and_say_what_to_ask_for() {
        let cluster = cluster();
        let recent: Event = serde_json::from_value(json!({
            "metadata": {"name": "recent", "namespace": "kube-system"},
            "eventTime": crate::support::now().to_string(),
            "regarding": {"kind": "Node", "name": "vps-1", "apiVersion": "v1"},
            "type": "Warning", "reason": "NodeNotReady", "note": "x",
            "reportingController": "test", "reportingInstance": "test", "action": "x"
        }))
        .unwrap();
        cluster.update(|s| {
            let mut expired = recent.clone();
            expired.metadata.name = Some("expired".to_owned());
            expired.event_time.as_mut().unwrap().0 =
                crate::support::now() - SignedDuration::from_secs(3601);
            s.events
                .insert("kube-system".to_owned(), vec![expired, recent]);
        });
        let all = get(&cluster, "/api/v1/cluster/events").await;
        assert!(names(&all).iter().any(|name| name == "expired"));
        let newest = get(&cluster, "/api/v1/cluster/events?limit=1").await;
        assert_eq!(names(&newest), ["recent"]);
        assert_eq!(newest["totalSize"], all["totalSize"]);
        assert_eq!(all["items"][0]["id"], "projects/kube-system/events/recent");
        assert_eq!(all["partial"], false);
        let warnings = get(
            &cluster,
            "/api/v1/cluster/events?type=warning&sinceSeconds=3600",
        )
        .await;
        assert_eq!(names(&warnings), ["recent"]);
        let (status, ..) = call(
            app(&cluster),
            "GET",
            "/api/v1/cluster/events?sinceSeconds=x",
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        cluster.update(|s| {
            s.forbidden_resources
                .insert("events.events.k8s.io".to_owned());
        });
        let (status, _, body) = call(app(&cluster), "GET", "/api/v1/cluster/events").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("events.k8s.io"), "{body}");
    }

    /// Three warnings and two normal events in two namespaces, about a node, a Deployment's pod, a
    /// pod that is gone, a Deployment and its `ReplicaSet`.
    fn cluster_with_events() -> MemoryCluster {
        let cluster = cluster();
        let event =
            |namespace: &str, r#type: &str, reason: &str, kind: &str, about: &str| -> Event {
                serde_json::from_value(json!({
                    "metadata": {"name": format!("{about}.{reason}"), "namespace": namespace},
                    "eventTime": crate::support::now().to_string(),
                    "regarding": {"kind": kind, "name": about,
                        "apiVersion": if matches!(kind, "Deployment" | "ReplicaSet") { "apps/v1" }
                                      else { "v1" },
                        "namespace": (kind != "Node").then_some(namespace)},
                    "type": r#type, "reason": reason, "note": format!("Something about {reason}"),
                    "reportingController": "test", "reportingInstance": "test", "action": "x"
                }))
                .unwrap()
            };
        cluster.update(|s| {
            s.events.clear();
            s.events.insert(
                "default".to_owned(),
                vec![event("default", "Warning", "NodeNotReady", "Node", "vps-1")],
            );
            s.events.insert(
                "shop".to_owned(),
                vec![
                    event("shop", "Warning", "BackOff", "Pod", "web-5d4f-x"),
                    event("shop", "Warning", "Unhealthy", "Pod", "gone"),
                    event("shop", "Normal", "ScalingReplicaSet", "Deployment", "web"),
                    event("shop", "Normal", "SuccessfulCreate", "ReplicaSet", "web-5d4f"),
                ],
            );
            if let Some(shop) = s.objects.get_mut("shop") {
                shop.pods = vec![
                    serde_json::from_value(json!({
                        "metadata": {"name": "web-5d4f-x", "namespace": "shop",
                            "labels": {"pod-template-hash": "5d4f"},
                            "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                                "name": "web-5d4f", "uid": "1", "controller": true}]},
                        "spec": {"containers": [{"name": "app"}]},
                        "status": {"phase": "Running", "conditions": [{"type": "Ready",
                            "status": "True",
                            "lastTransitionTime": (crate::support::now() + SignedDuration::from_secs(5)).to_string()}]}
                    }))
                    .unwrap(),
                ];
            }
        });
        cluster
    }

    #[tokio::test]
    async fn cluster_events_are_filtered_before_the_limit() {
        let cluster = cluster_with_events();
        for (query, expected) in [
            ("namespace=default", vec![]),
            ("kind=node", vec!["vps-1.NodeNotReady"]),
            ("text=node", vec!["vps-1.NodeNotReady"]),
            ("reason=backoff", vec!["web-5d4f-x.BackOff"]),
            ("text=ABOUT%20UNHEALTHY", vec!["gone.Unhealthy"]),
            ("text=5d4f-x", vec!["web-5d4f-x.BackOff"]),
            ("type=warning&namespace=shop&text=scaling", vec![]),
        ] {
            let list = get(&cluster, &format!("/api/v1/cluster/events?{query}")).await;
            assert_eq!(names(&list), expected, "{query}");
        }
        let one = get(
            &cluster,
            "/api/v1/cluster/events?type=warning&namespace=shop&limit=1",
        )
        .await;
        assert_eq!(names(&one).len(), 1);
        assert_eq!(one["totalSize"], 2);
    }

    #[tokio::test]
    async fn cluster_events_say_what_the_type_asked_for_can_be_filtered_by() {
        let cluster = cluster_with_events();
        let warnings = get(
            &cluster,
            "/api/v1/cluster/events?type=warning&namespace=default",
        )
        .await;
        assert_eq!(warnings["namespaces"], json!(["shop"]));
        assert_eq!(warnings["kinds"], json!(["Node", "Pod"]));
        assert_eq!(
            warnings["reasons"],
            json!(["BackOff", "NodeNotReady", "Unhealthy"])
        );
    }

    #[tokio::test]
    async fn a_cluster_event_names_the_service_it_is_about() {
        let cluster = cluster_with_events();
        cluster.update(|s| {
            let events = s.events.get_mut("shop").unwrap();
            let mut other = events.last().unwrap().clone();
            other.metadata.name = Some("other-group".to_owned());
            other.regarding.as_mut().unwrap().api_version = Some("example.com/v1".to_owned());
            events.push(other);
        });
        let services = |list: &Value| -> BTreeMap<String, Value> {
            list["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    let name = e["origin"]["name"].as_str().unwrap().to_owned();
                    (name, e["service"]["name"].clone())
                })
                .collect()
        };
        let all = services(&get(&cluster, "/api/v1/cluster/events").await);
        assert_eq!(all["web-5d4f-x.BackOff"], "web");
        assert_eq!(all["web.ScalingReplicaSet"], "web");
        assert_eq!(all["web-5d4f.SuccessfulCreate"], "web");
        assert_eq!(all["other-group"], Value::Null);
        assert_eq!(all["gone.Unhealthy"], Value::Null);
        assert_eq!(all["vps-1.NodeNotReady"], Value::Null);

        cluster.update(|s| {
            s.forbidden_resources.insert("pods".to_owned());
        });
        let unread = services(&get(&cluster, "/api/v1/cluster/events").await);
        assert_eq!(unread["web-5d4f-x.BackOff"], Value::Null);
        assert_eq!(unread["web.ScalingReplicaSet"], "web");
    }

    #[tokio::test]
    async fn installed_components_carry_versions_and_upgrades() {
        let cluster = cluster();
        cluster.update(|s| {
            s.version = "v1.36.5+k3s1".to_owned();
            s.dynamic.push(serde_json::from_value(json!({"apiVersion":"apps/v1","kind":"Deployment","metadata":{"name":"cert-manager","namespace":"cert-manager","labels":{"helm.sh/chart":"cert-manager-v1.19.1"}}})).unwrap());
        });
        let certificates = |list: &Value| {
            list["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == "certificates")
                .unwrap()["installations"][0]
                .clone()
        };
        let installed = certificates(&get(&cluster, "/api/v1/cluster/capabilities").await);
        assert_eq!(installed["source"], "helm");
        assert_eq!(installed["version"], "v1.19.1");
        assert_eq!(installed["upgrade"], "behind-minor");
        assert_eq!(installed["tested"], "v1.22.0");
    }

    #[tokio::test]
    async fn kube_apiservers_retry_after_is_passed_on() {
        let cluster = cluster();
        cluster.update(|s| s.busy = Some(2));
        let (status, headers, _) = send(app(&cluster), "GET", "/api/v1/projects", &[]).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(headers.get("retry-after").unwrap(), "2");
    }

    #[tokio::test]
    async fn a_malformed_log_parameter_is_a_bad_request() {
        let (status, _, body) = call(
            app(&cluster()),
            "GET",
            "/api/v1/projects/shop/pods/web-1/logs?tailLines=ten",
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }

    #[tokio::test]
    async fn unknown_api_paths_are_problems() {
        for uri in [
            "/api/v1/nothing",
            "/api/v1/projects/shop/services/deployment/web/nothing",
        ] {
            let (status, _, body) = call(app(&cluster()), "GET", uri).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
            assert_eq!(json(&body)["type"], "/problems/not-found");
        }
    }

    #[test]
    fn every_operation_has_its_own_verb_first_id() {
        // The web client's functions are named after these, so a handler's own name (`get`,
        // `list`) must never become one, and two handlers sharing an id would type one path's
        // answer as the other's.
        const VERBS: &[&str] = &[
            "abort", "allow", "apply", "check", "complete", "convert", "copy", "count", "create",
            "delete", "download", "export", "follow", "get", "inspect", "list", "make", "move",
            "open", "plan", "preview", "remove", "reveal", "revoke", "search", "send", "set",
            "start", "trace", "upload",
        ];
        let description = serde_json::to_value(zeabur_api::openapi()).unwrap();
        let mut seen = BTreeSet::new();
        for (path, item) in description["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                let Some(id) = operation.get("operationId").and_then(Value::as_str) else {
                    continue;
                };
                let verb = id
                    .split(|c: char| c.is_ascii_uppercase())
                    .next()
                    .unwrap_or_default();
                assert!(
                    VERBS.contains(&verb) && id.chars().all(|c| c.is_ascii_alphanumeric()),
                    "{method} {path}: operationId {id} is not a verb in camelCase"
                );
                assert!(seen.insert(id), "operationId {id} is used twice");
            }
        }
    }

    /// Every schema an answer uses is in the description as that type describes it.
    ///
    /// The description gathers component schemas by name, and a second type with the same name
    /// silently replaces the first (a module's `Upgrades` once replaced the cluster's), leaving
    /// generated clients with the wrong shape. Comparing each answer type's own schemas, nested
    /// ones included, with the description catches that.
    #[test]
    fn no_schema_is_replaced_by_another_of_the_same_name() {
        use utoipa::ToSchema;
        use zeabur_api::views::*;

        fn own<T: ToSchema>(into: &mut Vec<(String, Value)>) {
            let mut schemas = vec![(T::name().into_owned(), T::schema())];
            T::schemas(&mut schemas);
            into.extend(
                schemas
                    .into_iter()
                    .map(|(name, schema)| (name, serde_json::to_value(schema).unwrap())),
            );
        }
        let mut expected = Vec::new();
        own::<WhoAmI>(&mut expected);
        own::<Cluster>(&mut expected);
        own::<CapabilityList>(&mut expected);
        own::<NodeList>(&mut expected);
        own::<Upgrades>(&mut expected);
        own::<ClusterEventList>(&mut expected);
        own::<zeabur_api::resources::objects::ObjectList>(&mut expected);
        own::<zeabur_api::resources::objects::ObjectDocument>(&mut expected);
        own::<zeabur_api::services::releases::ReleaseList>(&mut expected);
        own::<zeabur_plan::PlanRequest>(&mut expected);
        own::<zeabur_api::projects::writes::PlanResponse>(&mut expected);
        own::<zeabur_api::projects::writes::ApplyRequest>(&mut expected);
        own::<zeabur_api::projects::writes::ApplyResponse>(&mut expected);
        own::<zeabur_api::gaps::GapList>(&mut expected);
        own::<ProjectList>(&mut expected);
        own::<ProjectDocument>(&mut expected);
        own::<EventList>(&mut expected);
        own::<LogSnapshot>(&mut expected);
        own::<ConfigMapList>(&mut expected);
        own::<RevealedSecret>(&mut expected);
        own::<zeabur_api::projects::usage::ProjectUsage>(&mut expected);
        own::<zeabur_api::services::metrics::ServiceMetrics>(&mut expected);
        own::<zeabur_api::services::requests::ServiceRequests>(&mut expected);
        own::<zeabur_api::settings::MetricsStoreSetting>(&mut expected);
        own::<zeabur_api::settings::MetricsStoreChange>(&mut expected);
        own::<zeabur_core::problem::Problem>(&mut expected);

        let description = serde_json::to_value(zeabur_api::openapi()).unwrap();
        let components = &description["components"]["schemas"];
        for (name, schema) in expected {
            assert_eq!(
                components.get(&name),
                Some(&schema),
                "the description's schema {name:?} is not the one its type gives"
            );
        }
    }

    /// Recent events count by the server's clock, not the machine's, so a fixed clock (tests,
    /// the demo's screenshots) sees the same diagnoses on every run.
    #[tokio::test]
    async fn diagnoses_count_recent_events_by_the_servers_clock() {
        let cluster = cluster();
        let unhealthy: Event = serde_json::from_value(json!({
            "metadata": {"name": "unhealthy", "namespace": "shop"},
            "eventTime": "2026-10-14T08:05:00.000000Z",
            "regarding": {"apiVersion": "v1", "kind": "Pod", "name": "web-1", "namespace": "shop",
                "fieldPath": "spec.containers{web}"},
            "type": "Warning", "reason": "Unhealthy",
            "note": "Readiness probe failed: dial tcp 10.42.2.31:8080: connect: connection refused",
            "reportingController": "kubelet", "reportingInstance": "vps-1", "action": "Unhealthy"
        }))
        .unwrap();
        cluster.update(|s| s.events.get_mut("shop").unwrap().push(unhealthy));
        let kinds = |clock: fn() -> Timestamp| {
            let app = TestApi::new(&cluster).with_clock(clock).router();
            async move {
                let (status, _, body) = call(app, "GET", "/api/v1/projects/shop").await;
                assert_eq!(status, StatusCode::OK, "{body}");
                json(&body)["services"][0]["diagnoses"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|d| d["kind"].as_str().unwrap().to_owned())
                    .collect::<Vec<_>>()
            }
        };
        let soon = kinds(|| "2026-10-14T08:06:00Z".parse().unwrap()).await;
        assert!(soon.contains(&"probeFailure".to_owned()), "{soon:?}");
        let later = kinds(|| "2026-10-15T08:06:00Z".parse().unwrap()).await;
        assert!(!later.contains(&"probeFailure".to_owned()), "{later:?}");
    }

    #[tokio::test]
    async fn a_crash_looping_service_carries_its_diagnosis() {
        let document = get(&cluster(), "/api/v1/projects/shop").await;
        let diagnoses = &document["services"][0]["diagnoses"];
        assert_eq!(diagnoses[0]["kind"], "crashLoop", "{diagnoses:#}");
        assert_eq!(diagnoses[0]["container"], "web");
        assert!(
            diagnoses[0]["cause"]["key"]
                .as_str()
                .unwrap()
                .starts_with("diagnosis.")
        );
    }

    #[tokio::test]
    async fn a_missing_setting_is_no_suggestion_and_a_healthy_cluster_has_none() {
        // The web container sets no resources and no health check.
        let gaps = get(&cluster(), "/api/v1/projects/shop/gaps").await;
        let rules: Vec<&str> = gaps["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["rule"].as_str().unwrap())
            .collect();
        assert_eq!(rules, ["no-network-policy", "pod-security-warn"]);
        let cluster_gaps = get(&cluster(), "/api/v1/cluster/gaps").await;
        assert_eq!(cluster_gaps["items"], json!([]));
    }

    /// A suggestion that a person skipped stays in the list, marked, and is open again without
    /// the entry on the Namespace.
    #[tokio::test]
    async fn a_skipped_suggestion_is_marked_until_it_is_restored() {
        let cluster = cluster();
        let warn = async || {
            let gaps = get(&cluster, "/api/v1/projects/shop/gaps").await;
            let items = gaps["items"].as_array().unwrap();
            let found = items.iter().find(|g| g["rule"] == "pod-security-warn");
            found.unwrap().clone()
        };
        let skip = |entry: Option<String>| {
            cluster.update(|s| {
                let shop = s
                    .namespaces
                    .iter_mut()
                    .find(|n| n.metadata.name.as_deref() == Some("shop"))
                    .unwrap();
                shop.metadata.annotations =
                    entry.map(|e| [("zeabur.com/skipped-suggestions".to_owned(), e)].into());
            });
        };
        let open = warn().await;
        assert_eq!(
            (&open["group"], &open["skipped"]),
            (&json!("security"), &json!(false))
        );
        assert_eq!(open["about"], "Namespace/shop");
        skip(Some("pod-security-warn/Namespace/shop".to_owned()));
        assert_eq!(warn().await["skipped"], true);
        skip(None);
        assert_eq!(warn().await["skipped"], false);
    }

    /// A project without the Pod Security warn label is advised to add it; one with any warn
    /// level is not.
    #[tokio::test]
    async fn a_project_without_a_warn_label_is_advised_to_warn_at_restricted() {
        let cluster = cluster();
        let advice = |gaps: &Value| {
            gaps["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["rule"] == "pod-security-warn")
                .cloned()
        };
        let gap = advice(&get(&cluster, "/api/v1/projects/shop/gaps").await)
            .expect("shop has no warn label");
        assert_eq!(gap["severity"], "advice");
        assert_eq!(gap["subject"]["kind"], "Namespace");
        assert_eq!(gap["fix"]["type"], "warnRestricted");

        cluster.update(|s| {
            let shop = s
                .namespaces
                .iter_mut()
                .find(|n| n.metadata.name.as_deref() == Some("shop"))
                .unwrap();
            shop.metadata.labels.get_or_insert_default().insert(
                "pod-security.kubernetes.io/warn".to_owned(),
                "baseline".to_owned(),
            );
        });
        let labelled = get(&cluster, "/api/v1/projects/shop/gaps").await;
        assert_eq!(advice(&labelled), None, "{labelled}");
    }

    /// A route to a Service the namespace lacks is a gap, unless the Services could not be
    /// listed: then their absence from the read proves nothing.
    #[tokio::test]
    async fn a_missing_backend_is_a_gap_only_when_the_services_could_be_listed() {
        let cluster = cluster();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().http_routes.push(
                serde_json::from_value(json!({
                    "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                    "metadata": {"name": "typo", "namespace": "shop"},
                    "spec": {"rules": [{"backendRefs": [{"name": "frontned", "port": 80}]}]}
                }))
                .unwrap(),
            );
        });
        let no_service = |gaps: &Value| {
            gaps["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["message"]["key"] == "gap.danglingRoute.noService")
                .cloned()
        };
        let readable = get(&cluster, "/api/v1/projects/shop/gaps").await;
        let gap = no_service(&readable).expect("frontned does not exist");
        assert_eq!(gap["message"]["params"]["services"], "frontned");

        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("services".to_owned());
        });
        let refused = get(&cluster, "/api/v1/projects/shop/gaps").await;
        assert_eq!(no_service(&refused), None, "{refused}");
        assert!(
            refused["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u["details"]["kind"] == "services"),
            "{refused}"
        );
    }

    /// A workload a route sends to by name is diagnosed as having no Service, unless the
    /// Services could not be listed: then their absence from the read proves nothing. The other
    /// diagnoses stay.
    #[tokio::test]
    async fn no_service_is_diagnosed_only_when_the_services_could_be_listed() {
        let cluster = cluster();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().http_routes.push(
                serde_json::from_value(json!({
                    "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                    "metadata": {"name": "web", "namespace": "shop"},
                    "spec": {"rules": [{"backendRefs": [{"name": "web", "port": 80}]}]}
                }))
                .unwrap(),
            );
        });
        let causes = |document: &Value| -> Vec<String> {
            document["services"][0]["diagnoses"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| d["cause"]["key"].as_str().unwrap().to_owned())
                .collect()
        };
        let no_service = "diagnosis.unreachable.cause.noService".to_owned();
        let readable = get(&cluster, "/api/v1/projects/shop").await;
        assert!(causes(&readable).contains(&no_service), "{readable}");

        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("services".to_owned());
        });
        let refused = get(&cluster, "/api/v1/projects/shop").await;
        let refused_causes = causes(&refused);
        assert!(!refused_causes.contains(&no_service), "{refused}");
        assert!(
            refused_causes
                .iter()
                .any(|c| c.starts_with("diagnosis.crashLoop.")),
            "{refused}"
        );
        assert!(
            refused["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u["details"]["kind"] == "services"),
            "{refused}"
        );
    }

    /// The problems of a project tell it, and the suggestions no longer do. With the Deployments
    /// unread, the Service can select the pods of one of them.
    #[tokio::test]
    async fn a_service_that_selects_no_pod_is_told_once() {
        let cluster = cluster();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().services.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "web", "namespace": "shop"},
                    "spec": {"selector": {"app": "wbe"}, "ports": [{"port": 80}]}
                }))
                .unwrap(),
            );
        });
        let told = async || {
            let problems = get(&cluster, "/api/v1/projects/shop/problems").await;
            let gaps = get(&cluster, "/api/v1/projects/shop/gaps").await;
            let causes = problems["items"].as_array().unwrap().iter();
            let rules = gaps["items"].as_array().unwrap().iter();
            (
                causes
                    .filter(|p| {
                        p["diagnosis"]["cause"]["key"] == "diagnosis.unreachable.cause.selectsNone"
                    })
                    .count(),
                rules.filter(|g| g["rule"] == "service-selector").count(),
            )
        };
        assert_eq!(told().await, (1, 0));
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("statefulsets.apps".to_owned());
        });
        assert_eq!(told().await, (0, 0));
    }

    /// Whether a policy blocks anything is up to the network plugin, so the two rules that say so
    /// are silent where it is known to ignore policies.
    #[tokio::test]
    async fn a_policy_that_nothing_enforces_blocks_neither_dns_nor_a_connection() {
        let cluster = cluster();
        cluster.update(|s| {
            let api: Value = json!({
                "metadata": {"name": "api", "namespace": "shop"},
                "spec": {"selector": {"matchLabels": {"app": "api"}},
                    "template": {"metadata": {"labels": {"app": "api"}},
                        "spec": {"containers": [{"name": "api", "image": "api",
                            "env": [{"name": "WEB_URL", "value": "http://web:80"}]}]}}}
            });
            let shop = s.objects.get_mut("shop").unwrap();
            shop.deployments.push(serde_json::from_value(api).unwrap());
            shop.services.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "web", "namespace": "shop"},
                    "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
                }))
                .unwrap(),
            );
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                    "metadata": {"name": "closed", "namespace": "shop"},
                    "spec": {"podSelector": {"matchLabels": {"app": "api"}},
                        "policyTypes": ["Egress"]}
                }))
                .unwrap(),
            );
        });
        let rules = async || -> Vec<String> {
            let gaps = get(&cluster, "/api/v1/projects/shop/gaps").await;
            let items = gaps["items"].as_array().unwrap().iter();
            items
                .map(|g| g["rule"].as_str().unwrap().to_owned())
                .filter(|rule| ["dns-egress", "blocked-connection"].contains(&rule.as_str()))
                .collect()
        };
        assert_eq!(rules().await, ["blocked-connection", "dns-egress"]);
        cluster.update(|s| "v1.34.0+kubesolo".clone_into(&mut s.version));
        assert_eq!(rules().await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_project_without_network_policy_is_one_advice_gap() {
        let cluster = cluster();
        let find = |gaps: &Value| {
            gaps["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["rule"] == "no-network-policy")
                .cloned()
        };
        let gap = find(&get(&cluster, "/api/v1/projects/shop/gaps").await).unwrap();
        assert_eq!(gap["severity"], "advice");
        assert_eq!(gap["subject"]["name"], "shop");
        assert_eq!(gap["message"]["params"], json!({"services": "web"}));
        assert_eq!(gap["fix"], json!({"type": "limitConnections"}));
        cluster.update(|s| {
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                    "metadata": {"name": "default-deny", "namespace": "shop"},
                    "spec": {"podSelector": {}}
                }))
                .unwrap(),
            );
        });
        assert!(find(&get(&cluster, "/api/v1/projects/shop/gaps").await).is_none());
    }

    /// The version settles that `KubeSolo` ignores policies, so `kube-system`, which a project's
    /// Developer may not read, is left alone.
    #[tokio::test]
    async fn kube_system_is_not_read_when_the_version_settles_enforcement() {
        let cluster = cluster();
        cluster.update(|s| "v1.34.0+kubesolo".clone_into(&mut s.version));
        let recording = zeabur_kube::recording::Recording::new(cluster);
        let (status, _, body) = call(app(&recording), "GET", "/api/v1/projects/shop/gaps").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains("network-policy-not-enforced"), "{body}");
        let calls = recording.calls();
        assert!(
            !calls.iter().any(|c| c.ends_with(" kube-system")),
            "{calls:?}"
        );
    }

    /// What `kube-system` declares is told only to someone who may read it; the other gaps stay.
    #[tokio::test]
    async fn a_refused_read_of_kube_system_leaves_the_other_gaps() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces.push(
                serde_json::from_value(json!({"metadata": {"name": "kube-system",
                    "annotations": {"zeabur.com/network-policy-enforcement": "disabled"}}}))
                .unwrap(),
            );
        });
        let rules = async || -> Vec<String> {
            let gaps = get(&cluster, "/api/v1/projects/shop/gaps").await;
            let items = gaps["items"].as_array().unwrap().iter();
            items
                .map(|g| g["rule"].as_str().unwrap().to_owned())
                .collect()
        };
        let readable = rules().await;
        assert!(
            !readable.contains(&"no-network-policy".to_owned()),
            "{readable:?}"
        );

        cluster.update(|s| {
            s.forbidden_resources.insert("namespaces".to_owned());
        });
        let refused = rules().await;
        assert!(
            refused.contains(&"no-network-policy".to_owned()),
            "{refused:?}"
        );
    }

    #[test]
    fn the_described_limits_are_the_ones_the_server_checks() {
        let description = serde_json::to_value(zeabur_api::openapi()).unwrap();
        let schemas = &description["components"]["schemas"];
        let variant = |schema: &str, op: &str| -> Value {
            schemas[schema]["oneOf"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["properties"]["op"]["enum"][0] == op)
                .unwrap()["properties"]
                .clone()
        };
        let max = zeabur_model::DESCRIPTION_MAX;
        assert_eq!(
            variant("Change", "details")["description"]["maxLength"],
            max
        );
        let name = &schemas["GitHubManifestRequest"]["properties"]["name"];
        assert_eq!(name["maxLength"], zeabur_api::cluster::github_app::NAME_MAX);
        assert_eq!(name["minLength"], 1);
        let keep = &variant("BackupsPlanRequest", "schedule")["keepDays"];
        let days = zeabur_modules::velero::cluster::KEEP_DAYS;
        assert_eq!(keep["minimum"], *days.start());
        assert_eq!(keep["maximum"], *days.end());
        assert_eq!(
            variant("BackupsPlanRequest", "restore")["into"]["maxLength"],
            zeabur_model::kernel::dns::LABEL_MAX
        );
    }

    /// Every change draft answers with one `Draft`, and the shapes it replaced are gone; usage
    /// over time is `getServiceMetrics`.
    #[test]
    fn change_drafts_share_one_shape() {
        let description = serde_json::to_value(zeabur_api::openapi()).unwrap();
        let schemas = &description["components"]["schemas"];
        for gone in ["ServiceYaml", "PrivateAddress", "ServiceHistory"] {
            assert!(schemas.get(gone).is_none(), "{gone} is still described");
        }
        let operations: Vec<&Value> = description["paths"]
            .as_object()
            .unwrap()
            .values()
            .flat_map(|path| path.as_object().unwrap().values())
            .collect();
        let answer = |id: &str| {
            operations.iter().find(|o| o["operationId"] == id).map(|o| {
                o["responses"]["200"]["content"]["application/json"]["schema"]["$ref"].clone()
            })
        };
        assert_eq!(answer("getServiceHistory"), None);
        assert_eq!(
            answer("getServiceMetrics"),
            Some(json!("#/components/schemas/ServiceMetrics"))
        );
        for id in [
            "getReachChanges",
            "previewImageService",
            "getPrivateAddress",
        ] {
            assert_eq!(
                answer(id),
                Some(json!("#/components/schemas/Draft")),
                "{id}"
            );
        }
    }

    fn described_schemas() -> Value {
        serde_json::to_value(zeabur_api::openapi()).unwrap()["components"]["schemas"].clone()
    }

    /// An object's readiness is kstatus in every schema: a `readiness` field is
    /// `ObjectReadiness`, no other schema is a readiness of its own, and conditions as written
    /// come with the readiness or the phase they are read with, and no `ready` flag next to them.
    #[test]
    fn every_readiness_is_kstatus() {
        let schemas = described_schemas();
        let condition = json!({"$ref": "#/components/schemas/Condition"});
        for (name, schema) in schemas.as_object().unwrap() {
            assert!(
                !name.ends_with("Readiness") || name == "ObjectReadiness",
                "{name} is a readiness of its own"
            );
            let fields = &schema["properties"];
            // A container's readiness probe is a probe, not an object's readiness.
            if let Some(readiness) = fields.get("readiness").filter(|_| name != "Probes") {
                assert!(
                    readiness
                        .to_string()
                        .contains("#/components/schemas/ObjectReadiness"),
                    "{name}.readiness is {readiness}"
                );
            }
            if fields
                .get("conditions")
                .is_some_and(|c| c["items"] == condition)
            {
                assert!(
                    fields.get("readiness").is_some() || fields.get("phase").is_some(),
                    "{name} sends conditions without a readiness or a phase"
                );
                let ready = fields.get("ready").map(|r| r["type"].to_string());
                assert!(
                    !ready.is_some_and(|t| t.contains("boolean") || t.contains("string")),
                    "{name} sends a ready of its own next to its conditions"
                );
            }
        }
    }

    /// `schema` itself, or the schema it refers to.
    fn resolved<'a>(schemas: &'a Value, schema: &'a Value) -> &'a Value {
        schema["$ref"].as_str().map_or(schema, |r| {
            &schemas[r.trim_start_matches("#/components/schemas/")]
        })
    }

    /// The required properties of a union's variant that hold a single value: its tags.
    fn tags_of(schemas: &Value, variant: &Value) -> BTreeSet<String> {
        let variant = resolved(schemas, variant);
        let required: Vec<&str> = variant["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let own = variant["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, field)| {
                required.contains(&name.as_str())
                    && resolved(schemas, field)["enum"]
                        .as_array()
                        .is_some_and(|e| e.len() == 1)
            })
            .map(|(name, _)| name.clone());
        let parts = variant["allOf"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|part| tags_of(schemas, part));
        own.chain(parts).collect()
    }

    /// Every union the server sends tags its variants by `type`. Request unions tag them by
    /// `op`, as JSON Patch does.
    #[test]
    fn every_response_union_tags_by_type() {
        const REQUESTS: [(&str, &str); 11] = [
            ("AiBuilderRequest", "the body of the AI builder plan"),
            ("Change", "the changes of a project plan request"),
            ("EnvEdit", "the edits of an environment change"),
            (
                "EnvEdit_SecretValueFrom",
                "the edits of the build variables",
            ),
            ("DataEdit", "the edits of a ConfigMap or Secret change"),
            ("MemberChange", "the changes of a members plan request"),
            ("BackupsPlanRequest", "the body of the cluster backups plan"),
            ("OpenTerminal", "the terminal to open"),
            (
                "NotificationsPlanRequest",
                "the body of the notifications plan",
            ),
            (
                "S3DestinationsPlanRequest",
                "the body of the S3 destinations plan",
            ),
            ("PatchOperation", "an operation of a JSON Patch"),
        ];
        let schemas = described_schemas();
        let mut unions = BTreeMap::new();
        for (name, schema) in schemas.as_object().unwrap() {
            let Some(variants) = schema["oneOf"].as_array() else {
                continue;
            };
            let shared = variants
                .iter()
                .map(|v| tags_of(&schemas, v))
                .reduce(|a, b| &a & &b)
                .unwrap_or_default();
            if !shared.is_empty() {
                unions.insert(name.as_str(), shared);
            }
        }
        for (name, tag) in &unions {
            let expected = if REQUESTS.iter().any(|(r, _)| r == name) {
                "op"
            } else {
                "type"
            };
            assert_eq!(
                tag,
                &BTreeSet::from([expected.to_owned()]),
                "{name} tags by {tag:?}"
            );
        }
        for (name, _) in REQUESTS {
            assert!(unions.contains_key(name), "{name} is no request union");
        }
    }

    /// The fields of the Git variant of `BuildSource`.
    fn git_source(schemas: &Value) -> Value {
        schemas["BuildSource"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["type"]["enum"][0] == "git")
            .unwrap()["properties"]
            .clone()
    }

    /// The fields of the `op` variant of `schema`.
    fn variant_of(schemas: &Value, schema: &str, op: &str) -> Value {
        schemas[schema]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["op"]["enum"][0] == op)
            .unwrap()["properties"]
            .clone()
    }

    /// Each name pattern a form reads is the one the server checks: the same constant.
    #[test]
    fn the_described_names_are_the_server_checks() {
        use zeabur_model::kernel::dns::{
            DNS_LABEL_PATTERN, DNS_SUBDOMAIN_PATTERN, LABEL_MAX, RFC1035_LABEL_PATTERN,
            SUBDOMAIN_MAX,
        };
        use zeabur_model::kernel::s3::BUCKET_PATTERN;
        use zeabur_plan::builds::{BUILD_PATH_PATTERN, MAX_BUILD_PATH};

        let schemas = described_schemas();
        let variant = |schema: &str, op: &str| variant_of(&schemas, schema, op);
        let field = |schema: &str, name: &str| schemas[schema]["properties"][name].clone();
        let rule = |found: &Value, max: usize, pattern: &str| {
            assert_eq!(found["maxLength"], max, "{found}");
            assert_eq!(found["pattern"], pattern, "{found}");
        };
        rule(
            &variant("BackupsPlanRequest", "restore")["into"],
            LABEL_MAX,
            DNS_LABEL_PATTERN,
        );
        rule(&schemas["ProjectName"], LABEL_MAX, DNS_LABEL_PATTERN);
        rule(
            &schemas["DatabaseName"],
            zeabur_model::kernel::names::DATABASE_NAME_MAX,
            RFC1035_LABEL_PATTERN,
        );
        rule(
            &variant("Change", "scheduleTask")["name"],
            zeabur_plan::TASK_NAME_MAX,
            DNS_LABEL_PATTERN,
        );
        rule(
            &field("VolumeRequest", "name"),
            LABEL_MAX,
            DNS_LABEL_PATTERN,
        );
        rule(
            &field("VolumeRequest", "claimName"),
            SUBDOMAIN_MAX,
            DNS_SUBDOMAIN_PATTERN,
        );
        rule(
            &variant("MemberChange", "invite")["username"],
            LABEL_MAX,
            DNS_SUBDOMAIN_PATTERN,
        );
        rule(
            &variant("MemberChange", "createToken")["name"],
            LABEL_MAX,
            DNS_LABEL_PATTERN,
        );
        rule(
            &variant("NotificationsPlanRequest", "add")["name"],
            zeabur_modules::alertmanager::NAME_MAX,
            RFC1035_LABEL_PATTERN,
        );
        for schema in ["BuiltServiceChange", "ImageServiceChange"] {
            rule(
                &field(schema, "name"),
                zeabur_plan::compose::SERVICE_NAME_MAX,
                RFC1035_LABEL_PATTERN,
            );
        }
        assert_eq!(
            field("ImageServiceChange", "image")["pattern"],
            zeabur_plan::IMAGE_PATTERN
        );
        assert_eq!(
            git_source(&schemas)["branch"]["pattern"],
            zeabur_plan::BRANCH_PATTERN
        );
        for (schema, name) in [
            ("BuildInput", "directory"),
            ("BuildInput", "dockerfile"),
            ("BuildOptionsChange", "contextDir"),
            ("BuildOptionsChange", "dockerfile"),
        ] {
            rule(&field(schema, name), MAX_BUILD_PATH, BUILD_PATH_PATTERN);
        }
        rule(
            &field("S3DestinationFields", "name"),
            LABEL_MAX,
            DNS_LABEL_PATTERN,
        );
        assert_eq!(
            field("S3DestinationFields", "bucket")["pattern"],
            BUCKET_PATTERN
        );
        assert_eq!(
            variant("BackupsPlanRequest", "location")["bucket"]["pattern"],
            BUCKET_PATTERN
        );
    }

    /// Each number limit and default a form reads is the one the server uses.
    #[test]
    fn the_described_limits_and_defaults_are_the_server_ones() {
        let schemas = described_schemas();
        let variant = |schema: &str, op: &str| variant_of(&schemas, schema, op);
        let field = |schema: &str, name: &str| schemas[schema]["properties"][name].clone();
        for op in ["createProject", "details"] {
            assert_eq!(
                variant("Change", op)["displayName"]["maxLength"],
                zeabur_model::DISPLAY_NAME_MAX
            );
        }
        assert_eq!(
            field("ClusterNameChange", "name")["maxLength"],
            zeabur_api::settings::CLUSTER_NAME_MAX
        );
        for (op, field) in [
            ("scheduleTask", "keepSucceeded"),
            ("scheduleTask", "keepFailed"),
            ("editTask", "keepSucceeded"),
            ("editTask", "keepFailed"),
        ] {
            let kept = &variant("Change", op)[field];
            assert_eq!(kept["minimum"], 0);
            assert_eq!(kept["maximum"], zeabur_plan::KEPT_RUNS_MAX);
        }
        let replicas = field("ImageServiceChange", "replicas");
        assert_eq!(replicas["minimum"], 1);
        assert_eq!(replicas["maximum"], zeabur_plan::compose::MAX_REPLICAS);
        let schedule = variant("BackupsPlanRequest", "schedule");
        assert_eq!(
            schedule["cron"]["default"],
            zeabur_modules::velero::cluster::DEFAULT_CRON
        );
        assert_eq!(
            schedule["keepDays"]["default"],
            zeabur_modules::velero::cluster::DEFAULT_KEEP_DAYS
        );
    }

    #[test]
    fn the_committed_description_is_current() {
        let clashes = zeabur_api::schema_clashes();
        assert!(
            clashes.is_empty(),
            "two types share a schema name, so the description would keep only one of them; \
             rename one with #[schema(as = …)]:\n{}",
            clashes.join("\n")
        );
        let committed =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/openapi.yaml"))
                .unwrap_or_default();
        let generated = serde_saphyr::to_string(&zeabur_api::openapi()).unwrap();
        if std::env::var_os("ZEABUR_UPDATE_OPENAPI").is_some() {
            std::fs::write(
                concat!(env!("CARGO_MANIFEST_DIR"), "/openapi.yaml"),
                &generated,
            )
            .unwrap();
            return;
        }
        assert!(
            committed == generated,
            "crates/zeabur-api/openapi.yaml is stale; regenerate it and the web interface's API \
             client with cargo xtask openapi"
        );
    }
}
