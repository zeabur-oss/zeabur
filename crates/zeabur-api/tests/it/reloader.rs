//! Stakater Reloader: the cluster says whether it runs, a service's setting turns it on through a
//! plan, and a plan that changes a ConfigMap says Reloader restarts the services that follow it.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, WriteBody};
    use zeabur_model::readiness::Condition;

    use crate::common::{app, send};
    use crate::support::planned_and_applied;

    fn reader(name: &str, annotations: &Value) -> Deployment {
        serde_json::from_value(json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": "shop", "resourceVersion": "41",
                         "generation": 2, "annotations": annotations},
            "spec": {
                "selector": {"matchLabels": {"app": name}},
                "template": {
                    "metadata": {"labels": {"app": name}},
                    "spec": {"containers": [{"name": "app", "image": "example/app:1",
                        "envFrom": [{"configMapRef": {"name": "settings"}}]}]}
                }
            }
        }))
        .unwrap()
    }

    fn cluster() -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        let settings: ConfigMap = serde_json::from_value(json!({
            "metadata": {"name": "settings", "namespace": "shop", "resourceVersion": "7"},
            "data": {"MODE": "production"}
        }))
        .unwrap();
        MemoryCluster::new(State {
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![
                        reader("web", &json!({"reloader.stakater.com/auto": "true"})),
                        reader("worker", &json!({})),
                    ],
                    config_maps: vec![settings],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn reloader(available: i64) -> DynamicObject {
        serde_json::from_value(json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "reloader-reloader", "namespace": "reloader",
                         "labels": {"app.kubernetes.io/name": "reloader"}},
            "status": {"availableReplicas": available}
        }))
        .unwrap()
    }

    async fn state(cluster: &MemoryCluster) -> Value {
        let (status, body) =
            send(&app(cluster), "GET", "/api/v1/cluster/config-reload", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn the_cluster_says_whether_reloader_runs_and_never_refuses() {
        let cluster = cluster();
        let absent = state(&cluster).await;
        assert_eq!(
            (&absent["health"], &absent["deployments"]),
            (&json!("idle"), &json!([]))
        );
        cluster.update(|s| s.dynamic.push(reloader(0)));
        assert_eq!(state(&cluster).await["health"], "fail");
        cluster.update(|s| s.dynamic = vec![reloader(1)]);
        let running = state(&cluster).await;
        assert_eq!(running["health"], "ok");
        let deployment = &running["deployments"][0];
        assert_eq!(deployment["object"]["namespace"], "reloader");
        assert!(
            deployment["readiness"]["status"].is_string(),
            "{deployment}"
        );
        cluster.update(|s| {
            s.forbidden_resources.insert("deployments.apps".to_owned());
        });
        assert_eq!(state(&cluster).await["health"], Value::Null);
    }

    #[tokio::test]
    async fn reloaders_readiness_follows_its_deployment_and_its_conditions_are_sent_as_written() {
        let cases = [
            (
                json!([{"type": "Available", "status": "True", "reason": "MinimumReplicasAvailable"}]),
                json!({"status": "current", "reason": "available"}),
            ),
            (
                json!([{"type": "Progressing", "status": "False", "reason": "ProgressDeadlineExceeded"}]),
                json!({"status": "failed", "reason": "progressDeadlineExceeded"}),
            ),
            (
                json!(null),
                json!({"status": "inProgress", "reason": "deploymentNotAvailable"}),
            ),
        ];
        let cluster = cluster();
        for (conditions, readiness) in cases {
            let mut object = reloader(1);
            object.data["spec"] = json!({"replicas": 1});
            object.data["status"] = json!({"replicas": 1, "updatedReplicas": 1, "readyReplicas": 1, "availableReplicas": 1});
            if !conditions.is_null() {
                object.data["status"]["conditions"] = conditions.clone();
            }
            cluster.update(|s| s.dynamic = vec![object]);
            let deployment = state(&cluster).await["deployments"][0].clone();
            assert_eq!(deployment["readiness"], readiness, "{deployment}");
            let written: Vec<Condition> = serde_json::from_value(conditions).unwrap_or_default();
            let sent: Vec<Condition> =
                serde_json::from_value(deployment["conditions"].clone()).unwrap();
            assert_eq!(sent, written);
        }
    }

    fn change_settings() -> Value {
        json!({"changes": [{"op": "data", "kind": "ConfigMap", "name": "settings",
            "changes": [{"op": "set", "key": "MODE", "value": "maintenance"}]}]})
    }

    async fn plan_of_settings(cluster: &MemoryCluster) -> Value {
        let (status, planned) = send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&change_settings()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        planned
    }

    async fn warnings(cluster: &MemoryCluster) -> Value {
        plan_of_settings(cluster).await["warnings"].clone()
    }

    #[tokio::test]
    async fn a_change_asks_only_when_reloader_leaves_a_moment_without_a_pod() {
        let cluster = cluster();
        cluster.update(|s| s.dynamic.push(reloader(1)));
        let rolls = plan_of_settings(&cluster).await;
        assert_eq!(rolls["decision"]["answer"], "apply", "{rolls}");
        cluster.update(|s| {
            let web = &mut s.objects.get_mut("shop").unwrap().deployments[0];
            let spec = web.spec.as_mut().unwrap();
            spec.replicas = Some(1);
            spec.strategy = serde_json::from_value(json!({"type": "Recreate"})).unwrap();
        });
        let stops = plan_of_settings(&cluster).await;
        assert_eq!(
            stops["decision"]["reasons"],
            json!([{"reason": "interrupts",
                "workloads": [{"kind": "Deployment", "name": "web"}]}])
        );
    }

    #[tokio::test]
    async fn a_data_change_names_who_reloader_restarts_and_who_still_needs_a_restart() {
        let cluster = cluster();
        cluster.update(|s| s.dynamic.push(reloader(1)));
        let web = json!([{"kind": "Deployment", "name": "web"}]);
        let worker = json!([{"kind": "Deployment", "name": "worker"}]);
        assert_eq!(
            warnings(&cluster).await,
            json!([
                {"type": "reloaderRestarts", "workloads": web, "confirmed": true},
                {"type": "restartNeeded", "workloads": worker},
            ])
        );
        // Someone who may not see Reloader is told it restarts web, unconfirmed.
        cluster.update(|s| {
            s.forbidden_resources.insert("deployments.apps".to_owned());
        });
        assert_eq!(warnings(&cluster).await[0]["confirmed"], false);
        // Without Reloader the annotation restarts nothing.
        cluster.update(|s| {
            s.forbidden_resources.clear();
            s.dynamic.clear();
        });
        assert_eq!(
            warnings(&cluster).await,
            json!([{"type": "restartNeeded",
                "workloads": [{"kind": "Deployment", "name": "web"},
                              {"kind": "Deployment", "name": "worker"}]}])
        );
    }

    #[tokio::test]
    async fn the_setting_is_one_annotation_on_the_workload() {
        let cluster = cluster();
        let app = app(&cluster);
        planned_and_applied(
            &app,
            "shop",
            json!([{"op": "configReload",
                "workload": {"kind": "Deployment", "name": "worker"}, "enabled": true}]),
        )
        .await;
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let WriteBody::JsonPatch(operations) = &writes[0].body else {
            panic!("the setting is a JSON Patch");
        };
        assert_eq!(
            operations.get(2),
            Some(&zeabur_plan::json::test("/metadata/annotations", json!({})))
        );
        assert_eq!(
            operations.get(3),
            Some(&zeabur_plan::json::add(
                "/metadata/annotations/reloader.stakater.com~1auto",
                json!("true")
            ))
        );
        let (_, project) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(project["services"][0]["configReload"]["auto"], true);
    }
}
