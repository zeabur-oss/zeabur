//! The `VerticalPodAutoscaler` of each service, against an in-memory cluster: a new service gets
//! one that changes nothing where the cluster serves the kind, deleting the service with what it
//! made deletes it, and the project's recommendations read what the recommender suggests.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource, WriteBody};

    use crate::common::{app, send};
    use crate::support::planned_and_applied;

    fn cluster() -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        let deployment = |name: &str| -> Deployment {
            serde_json::from_value(json!({
                "metadata": {"name": name, "namespace": "shop", "resourceVersion": "7",
                    "uid": format!("u-{name}")},
                "spec": {"selector": {"matchLabels": {"app": name}},
                         "template": {"metadata": {"labels": {"app": name}},
                                      "spec": {"containers": [{"name": name, "image": "web:1"}]}}}
            }))
            .unwrap()
        };
        MemoryCluster::new(State {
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
                    deployments: vec![deployment("web"), deployment("api")],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn serve_autoscalers(cluster: &MemoryCluster) {
        cluster.update(|s| {
            s.served.push(ServedResource {
                verbs: ["create", "delete", "get", "list", "watch"]
                    .map(str::to_owned)
                    .to_vec(),
                ..ServedResource::readable(
                    "autoscaling.k8s.io",
                    "v1",
                    "verticalpodautoscalers",
                    "VerticalPodAutoscaler",
                    true,
                )
            });
        });
    }

    fn autoscaler(
        name: &str,
        target: &str,
        labelled: bool,
        recommendation: Option<Value>,
    ) -> Value {
        let mut object = json!({
            "apiVersion": "autoscaling.k8s.io/v1", "kind": "VerticalPodAutoscaler",
            "metadata": {"name": name, "namespace": "shop", "resourceVersion": "3"},
            "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": target},
                     "updatePolicy": {"updateMode": "Off"}}
        });
        if labelled {
            object["metadata"]["labels"] =
                json!({"app.kubernetes.io/name": target, "zeabur.com/service": target});
        }
        if let Some(recommendation) = recommendation {
            object["status"] = json!({"recommendation": recommendation});
        }
        object
    }

    fn add(cluster: &MemoryCluster, objects: Vec<Value>) {
        cluster.update(|s| {
            for object in objects {
                s.dynamic.push(serde_json::from_value(object).unwrap());
            }
        });
    }

    fn image_service(name: &str) -> Value {
        json!([{"op": "createImageService", "name": name, "image": "nginx:1.27",
            "replicas": 1, "secretVariables": true, "security": "baseline"}])
    }

    fn created_kinds(cluster: &MemoryCluster) -> Vec<(String, Value)> {
        cluster
            .inspect(|s| s.writes.clone())
            .unwrap()
            .into_iter()
            .filter_map(|w| {
                let WriteBody::Create(body) = w.body else {
                    return None;
                };
                Some((w.target.kind, body))
            })
            .collect()
    }

    /// Given a cluster that serves `VerticalPodAutoscaler`, when a service is created, then the
    /// plan and the apply also create its autoscaler, which only measures the Deployment.
    #[tokio::test]
    async fn a_new_service_gets_an_autoscaler_that_changes_nothing() {
        let cluster = cluster();
        serve_autoscalers(&cluster);
        let app = app(&cluster);
        let planned = planned_and_applied(&app, "shop", image_service("site")).await;
        assert!(
            planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["target"]["kind"] == "VerticalPodAutoscaler"),
            "{planned}"
        );
        let created = created_kinds(&cluster);
        let (_, body) = created
            .iter()
            .find(|(kind, _)| kind == "VerticalPodAutoscaler")
            .expect("the apply creates the autoscaler");
        assert_eq!(body["metadata"]["name"], "site");
        assert_eq!(
            body["metadata"]["labels"],
            json!({"app.kubernetes.io/name": "site", "zeabur.com/service": "site"})
        );
        assert_eq!(
            body["spec"],
            json!({"targetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "site"},
                   "updatePolicy": {"updateMode": "Off"}})
        );
    }

    /// Given a person who may read autoscalers but not create them, when a service is created,
    /// then the service is, without its autoscaler.
    #[tokio::test]
    async fn a_person_who_may_not_create_an_autoscaler_still_creates_the_service() {
        let cluster = cluster();
        serve_autoscalers(&cluster);
        cluster.update(|s| {
            s.refused_rights
                .insert("create verticalpodautoscalers".to_owned());
        });
        let app = app(&cluster);
        planned_and_applied(&app, "shop", image_service("site")).await;
        let kinds: Vec<String> = created_kinds(&cluster)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(kinds, ["Deployment"]);
    }

    /// Given a cluster without the component, when a service is created, then nothing else is.
    #[tokio::test]
    async fn without_the_component_a_new_service_gets_no_autoscaler() {
        let cluster = cluster();
        let app = app(&cluster);
        planned_and_applied(&app, "shop", image_service("site")).await;
        let kinds: Vec<String> = created_kinds(&cluster)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(kinds, ["Deployment"]);
    }

    /// Given the autoscaler Zeabur made for `web`, two someone else made for it, one labelled
    /// `app.kubernetes.io/name: web`, and one for `api`, when `web` is deleted with what it made,
    /// then only Zeabur's autoscaler goes too.
    #[tokio::test]
    async fn deleting_a_service_deletes_the_autoscaler_zeabur_made_for_it() {
        let cluster = cluster();
        serve_autoscalers(&cluster);
        let mut labelled_by_hand = autoscaler("web-labelled", "web", false, None);
        labelled_by_hand["metadata"]["labels"] = json!({"app.kubernetes.io/name": "web"});
        add(
            &cluster,
            vec![
                autoscaler("web", "web", true, None),
                autoscaler("web-by-hand", "web", false, None),
                labelled_by_hand,
                autoscaler("api", "api", true, None),
            ],
        );
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "delete", "name": "web", "owned": true,
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"}}]});
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let deleted: Vec<(&Value, &Value)> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (&o["target"]["kind"], &o["target"]["name"]))
            .filter(|(kind, _)| *kind == "VerticalPodAutoscaler")
            .collect();
        assert_eq!(
            deleted,
            [(&json!("VerticalPodAutoscaler"), &json!("web"))],
            "{planned}"
        );
    }

    /// Given an autoscaler Zeabur made that does not read, deleting its service with what it made
    /// fails and names it, and deleting another service does not.
    #[tokio::test]
    async fn an_autoscaler_that_does_not_read_is_not_left_behind_unsaid() {
        let cluster = cluster();
        serve_autoscalers(&cluster);
        let mut odd = autoscaler("web", "web", true, None);
        odd["spec"]["targetRef"] = json!("web");
        add(&cluster, vec![odd, autoscaler("api", "api", true, None)]);
        let app = app(&cluster);
        let plan = async |name: &str| {
            let request = json!({"changes": [{"op": "delete", "name": name, "owned": true,
                "resource": {"group": "apps", "version": "v1", "resource": "deployments"}}]});
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await
        };
        let (status, refused) = plan("web").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert!(
            refused.to_string().contains("VerticalPodAutoscaler"),
            "{refused}"
        );
        let (status, planned) = plan("api").await;
        assert_eq!(status, StatusCode::OK, "{planned}");

        // The request may delete the autoscaler itself.
        let both = json!({"changes": [
            {"op": "delete", "name": "web", "owned": true,
             "resource": {"group": "apps", "version": "v1", "resource": "deployments"}},
            {"op": "delete", "name": "web", "resource":
             {"group": "autoscaling.k8s.io", "version": "v1", "resource": "verticalpodautoscalers"}},
        ]});
        let (status, planned) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(&both)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
    }

    /// Given a person who may read autoscalers but not delete them, when `web` is deleted with
    /// what it made, then the plan deletes the Deployment and leaves the autoscaler.
    #[tokio::test]
    async fn a_person_who_may_not_delete_an_autoscaler_still_deletes_the_service() {
        let cluster = cluster();
        serve_autoscalers(&cluster);
        add(&cluster, vec![autoscaler("web", "web", true, None)]);
        cluster.update(|s| {
            s.refused_rights
                .insert("delete verticalpodautoscalers".to_owned());
        });
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "delete", "name": "web", "owned": true,
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"}}]});
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert!(
            planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|o| o["target"]["kind"] != "VerticalPodAutoscaler"),
            "{planned}"
        );
    }

    /// Given an autoscaler for `web` that Helm manages, when `web` is deleted with what it made,
    /// then the plan deletes the Deployment and leaves the autoscaler to Helm.
    #[tokio::test]
    async fn an_autoscaler_a_tool_manages_stays_when_the_service_is_deleted() {
        let cluster = cluster();
        serve_autoscalers(&cluster);
        let mut managed = autoscaler("web", "web", true, None);
        managed["metadata"]["labels"]["app.kubernetes.io/managed-by"] = json!("Helm");
        add(&cluster, vec![managed]);
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "delete", "name": "web", "owned": true,
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"}}]});
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert!(
            planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|o| o["target"]["kind"] != "VerticalPodAutoscaler"),
            "{planned}"
        );
    }

    /// Given no `VerticalPodAutoscaler` kind, the recommendations say the component is not
    /// installed.
    #[tokio::test]
    async fn without_the_component_there_are_no_recommendations() {
        let cluster = cluster();
        let app = app(&cluster);
        let (status, answer) =
            send(&app, "GET", "/api/v1/projects/shop/recommendations", None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(crate::read_error(&answer), "NotFound");
        assert_eq!(answer["measured"], json!([]));
        assert_eq!(answer["unmeasured"], json!([]));
    }

    /// Given an autoscaler with a suggestion for `web` and none for `api`, the recommendations
    /// give `web`'s suggestion rounded up, and the autoscaler `api` would get.
    #[tokio::test]
    async fn the_recommendations_give_each_suggestion_and_what_is_not_measured() {
        let cluster = cluster();
        serve_autoscalers(&cluster);
        add(
            &cluster,
            vec![autoscaler(
                "web",
                "web",
                true,
                Some(json!({"containerRecommendations": [
                    {"containerName": "web", "target": {"cpu": "15m", "memory": "262144k"}}]})),
            )],
        );
        let app = app(&cluster);
        let (status, answer) =
            send(&app, "GET", "/api/v1/projects/shop/recommendations", None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(crate::read_error(&answer), "");
        assert_eq!(
            answer["measured"][0]["workload"],
            json!({"kind": "Deployment", "name": "web"})
        );
        assert_eq!(
            answer["measured"][0]["containers"],
            json!([{"container": "web", "cpu": "15m", "memory": "250Mi"}])
        );
        assert_eq!(
            answer["unmeasured"][0]["workload"],
            json!({"kind": "Deployment", "name": "api"})
        );
        assert_eq!(
            answer["unmeasured"][0]["autoscaler"]["spec"]["targetRef"]["name"],
            "api"
        );
        assert_eq!(answer["unmeasured"].as_array().unwrap().len(), 1);
        assert_eq!(answer["errors"], json!([]));
    }

    /// Given an autoscaler that does not read, the recommendations name it and still give the
    /// others.
    #[tokio::test]
    async fn the_recommendations_name_an_autoscaler_that_does_not_read() {
        let cluster = cluster();
        serve_autoscalers(&cluster);
        let mut odd = autoscaler("web", "web", true, None);
        odd["spec"]["targetRef"] = json!("web");
        add(&cluster, vec![odd, autoscaler("api", "api", true, None)]);
        let app = app(&cluster);
        let (status, answer) =
            send(&app, "GET", "/api/v1/projects/shop/recommendations", None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["errors"][0]["details"]["name"], "web", "{answer}");
        assert_eq!(answer["measured"][0]["workload"]["name"], "api");
        assert_eq!(answer["unmeasured"], json!([]));
    }
}
