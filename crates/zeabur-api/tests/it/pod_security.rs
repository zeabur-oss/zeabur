//! Pod Security through the API: a new project enforces `baseline`, and switching a service's
//! profile writes only the service, whatever the project enforces.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::json;
    use zeabur_kube::NamespaceObjects;
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};

    use crate::common::{app, send};
    use crate::support::planned_and_applied;

    const ENFORCE: &str = "pod-security.kubernetes.io/enforce";

    fn cluster(enforce: &str) -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "resourceVersion": "5",
            "labels": {"zeabur.com/project": "true", ENFORCE: enforce}}}))
        .unwrap();
        let web: Deployment = serde_json::from_value(json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "41",
                         "generation": 2},
            "spec": {
                "selector": {"matchLabels": {"app": "web"}},
                "template": {
                    "metadata": {"labels": {"app": "web"}},
                    "spec": {
                        "securityContext": {"runAsNonRoot": true,
                                            "seccompProfile": {"type": "RuntimeDefault"}},
                        "containers": [{"name": "web", "image": "nginx",
                            "securityContext": {"allowPrivilegeEscalation": false,
                                                "capabilities": {"drop": ["ALL"]}}}]
                    }
                }
            }
        }))
        .unwrap();
        MemoryCluster::new(State {
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![web],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    #[tokio::test]
    async fn a_new_project_enforces_baseline_and_says_so() {
        let cluster = MemoryCluster::new(State::default());
        let app = app(&cluster);
        planned_and_applied(&app, "my-app", json!([{"op": "createProject"}])).await;
        let (status, namespace) =
            send(&app, "GET", "/api/v1/projects/my-app/namespace", None).await;
        assert_eq!(status, StatusCode::OK, "{namespace}");
        assert_eq!(namespace["podSecurity"], "baseline", "{namespace}");
    }

    #[tokio::test]
    async fn a_service_that_can_reach_the_host_has_no_profile_and_takes_none() {
        let cluster = cluster("privileged");
        cluster.update(|s| {
            let web = &mut s.objects.get_mut("shop").unwrap().deployments[0];
            let spec = web.spec.as_mut().unwrap().template.spec.as_mut().unwrap();
            spec.host_network = Some(true);
        });
        let app = app(&cluster);
        let (_, project) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(project["services"][0]["name"], "web", "{project}");
        assert!(project["services"][0].get("podSecurity").is_none());
        assert_eq!(project["services"][0]["reachesHost"], true, "{project}");

        let web = json!({"kind": "Deployment", "name": "web"});
        let change = json!([{"op": "securityProfile", "workload": web, "profile": "baseline"}]);
        let body = json!({"changes": change});
        let (status, refused) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(
            refused["summary"]["key"], "problem.summary.podSecurity.reachesHost",
            "{refused}"
        );
    }

    #[tokio::test]
    async fn a_service_with_an_added_capability_is_not_strict_and_says_why() {
        let cluster = cluster("baseline");
        let app = app(&cluster);
        let (_, project) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        let web = &project["services"][0];
        assert_eq!(web["podSecurity"], "restricted", "{project}");
        assert!(web.get("breaksRestricted").is_none(), "{project}");

        cluster.update(|s| {
            let web = &mut s.objects.get_mut("shop").unwrap().deployments[0];
            let spec = web.spec.as_mut().unwrap().template.spec.as_mut().unwrap();
            let own = spec.containers[0].security_context.as_mut().unwrap();
            own.capabilities.as_mut().unwrap().add = Some(vec!["CHOWN".to_owned()]);
        });
        let app = crate::common::app(&cluster);
        let (_, project) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        let web = &project["services"][0];
        assert!(web.get("podSecurity").is_none(), "{project}");
        assert!(web.get("reachesHost").is_none(), "{project}");
        assert_eq!(
            web["breaksRestricted"],
            json!([{"container": "web", "field": "capabilities.add", "value": "CHOWN"}]),
            "{project}"
        );
    }

    #[tokio::test]
    async fn switching_a_service_writes_only_the_service() {
        let cluster = cluster("restricted");
        let app = app(&cluster);
        let (status, project) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(status, StatusCode::OK, "{project}");
        assert_eq!(
            project["services"][0]["runAs"],
            json!({"nonRoot": true}),
            "{project}"
        );

        let web = json!({"kind": "Deployment", "name": "web"});
        planned_and_applied(
            &app,
            "shop",
            json!([{"op": "securityProfile", "workload": web, "profile": "baseline"}]),
        )
        .await;
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let order: Vec<&str> = writes
            .iter()
            .map(|w| w.target.resource.kind.as_str())
            .collect();
        assert_eq!(order, ["Deployment"]);

        let (_, namespace) = send(&app, "GET", "/api/v1/projects/shop/namespace", None).await;
        assert_eq!(namespace["podSecurity"], "restricted", "{namespace}");
        let (_, project) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(
            project["services"][0]["runAs"],
            serde_json::Value::Null,
            "{project}"
        );
    }
}
