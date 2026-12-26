//! `GET /projects/{p}/scaling` against an in-memory cluster: each `ScaledObject`'s rule, and why
//! there is none.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};

    use crate::common::{app, send};
    use crate::read_error;

    fn from<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn cluster(objects: Vec<Value>) -> MemoryCluster {
        MemoryCluster::new(State {
            served: vec![ServedResource::readable(
                "keda.sh",
                "v1alpha1",
                "scaledobjects",
                "ScaledObject",
                true,
            )],
            dynamic: objects.into_iter().map(from).collect(),
            ..State::default()
        })
    }

    fn scaled(name: &str, spec: &Value) -> Value {
        json!({"apiVersion": "keda.sh/v1alpha1", "kind": "ScaledObject",
            "metadata": {"name": name, "namespace": "shop", "resourceVersion": "3"},
            "spec": spec,
            "status": {"conditions": [{"type": "Ready", "status": "True"},
                                      {"type": "Active", "status": "False"}]}})
    }

    async fn scaling(cluster: &MemoryCluster) -> Value {
        let (status, body) =
            send(&app(cluster), "GET", "/api/v1/projects/shop/scaling", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn a_service_has_its_range_its_triggers_and_its_state() {
        let trigger = json!({"type": "cron", "metadata": {"timezone": "Asia/Taipei",
            "start": "0 9 * * *", "end": "0 18 * * *", "desiredReplicas": "3"}});
        let body = scaling(&cluster(vec![scaled(
            "web",
            &json!({"scaleTargetRef": {"name": "web"}, "maxReplicaCount": 3,
                "triggers": [trigger]}),
        )]))
        .await;
        assert_eq!(
            body["items"],
            json!([{"workload": {"kind": "Deployment", "name": "web"}, "name": "web",
                "minimum": 0, "maximum": 3, "triggers": [trigger], "queue": false,
                "state": "idle"}])
        );
    }

    #[tokio::test]
    async fn horizontal_scaling_names_its_target_without_keda() {
        let cluster = cluster(vec![json!({
            "apiVersion": "autoscaling/v2", "kind": "HorizontalPodAutoscaler",
            "metadata": {"name": "queue-size", "namespace": "shop"},
            "spec": {"maxReplicas": 5, "scaleTargetRef": {
                "apiVersion": "apps/v1", "kind": "StatefulSet", "name": "queue"
            }}
        })]);
        cluster.update(|s| s.served.clear());
        let body = scaling(&cluster).await;
        assert_eq!(
            body["horizontal"],
            json!([{"kind":"StatefulSet","name":"queue"}])
        );
    }

    #[tokio::test]
    async fn unreadable_horizontal_rules_are_reported() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("horizontalpodautoscalers.autoscaling".to_owned());
        });
        let body = scaling(&cluster).await;
        assert_eq!(body["errors"][0]["code"], 403);
    }

    /// Zeabur made the first one for `web`; Helm manages the other.
    #[tokio::test]
    async fn a_deleted_service_takes_the_rule_zeabur_made_along() {
        let spec = json!({"scaleTargetRef": {"name": "web"}, "triggers": []});
        let mut ours = scaled("web", &spec);
        ours["metadata"]["labels"] = json!({"zeabur.com/service": "web"});
        let mut helms = scaled("web-queue", &spec);
        helms["metadata"]["labels"] =
            json!({"zeabur.com/service": "web", "app.kubernetes.io/managed-by": "Helm"});
        let cluster = cluster(vec![ours, helms]);
        cluster.update(|s| {
            s.served[0].verbs.push("delete".to_owned());
            s.namespaces.push(from(json!({"metadata": {"name": "shop",
                "labels": {"zeabur.com/project": "true"}}})));
            let web = from(json!({
                "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "7",
                    "uid": "web"},
                "spec": {"selector": {"matchLabels": {"app": "web"}},
                    "template": {"metadata": {"labels": {"app": "web"}},
                        "spec": {"containers": [{"name": "web", "image": "web:1"}]}}}
            }));
            let shop = NamespaceObjects {
                namespace: "shop".to_owned(),
                deployments: vec![web],
                ..NamespaceObjects::default()
            };
            s.objects.insert("shop".to_owned(), shop);
        });
        let request = json!({"changes": [{"op": "delete", "name": "web", "owned": true,
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"}}]});
        let path = "/api/v1/projects/shop/plan";
        let (status, planned) = send(&app(&cluster), "POST", path, Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let rules: Vec<&Value> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["target"]["kind"] == "ScaledObject")
            .map(|o| &o["target"]["name"])
            .collect();
        assert_eq!(rules, ["web"], "{planned}");
    }

    /// `triggers` is missing, so nobody can say what scales the service.
    #[tokio::test]
    async fn an_object_that_does_not_read_is_named() {
        let broken = scaled("web", &json!({"scaleTargetRef": {"name": "web"}}));
        let body = scaling(&cluster(vec![broken])).await;
        assert_eq!(body["items"], json!([]));
        assert_eq!(body["errors"][0]["details"]["name"], "web", "{body}");
    }

    #[tokio::test]
    async fn without_keda_the_answer_says_so() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| s.served.clear());
        assert_eq!(read_error(&scaling(&cluster).await), "NotFound");
    }

    const AUTOSCALERS: &str = "horizontalpodautoscalers.autoscaling";

    /// `StatefulSet` `worker` with `replicas`, which KEDA scales on a queue of 71 messages.
    fn on_a_queue(replicas: i32) -> MemoryCluster {
        on_a_queue_read_at(replicas, replicas)
    }

    /// The same, when the autoscaler read the queue while `seen` replicas ran.
    fn on_a_queue_read_at(seen: i32, replicas: i32) -> MemoryCluster {
        let mut object = scaled(
            "worker",
            &json!({"scaleTargetRef": {"kind": "StatefulSet", "name": "worker"},
                "triggers": [{"type": "rabbitmq",
                    "metadata": {"queueName": "orders", "mode": "QueueLength", "value": "50"}}]}),
        );
        object["metadata"]["uid"] = json!("worker-rule");
        let read = if replicas == 0 { "False" } else { "True" };
        let autoscaler = |name: &str, owner: &str, average: &str| {
            json!({"apiVersion": "autoscaling/v2", "kind": "HorizontalPodAutoscaler",
                "metadata": {"name": name, "namespace": "shop", "ownerReferences": [
                    {"apiVersion": "keda.sh/v1alpha1", "kind": "ScaledObject", "name": "worker",
                     "uid": owner, "controller": true}]},
                "spec": {"maxReplicas": 8, "scaleTargetRef": {"kind": "StatefulSet", "name": "worker"}},
                "status": {"desiredReplicas": 1, "currentReplicas": seen,
                    "conditions": [{"type": "AbleToScale", "status": "True"},
                                   {"type": "ScalingActive", "status": read}],
                    "currentMetrics": [{"type": "External", "external": {
                        "metric": {"name": "s0-rabbitmq-orders"},
                        "current": {"averageValue": average}}}]}})
        };
        let cluster = cluster(vec![
            object,
            // Of a rule that was deleted and made again under the same name.
            autoscaler("keda-hpa-earlier", "earlier-rule", "9000"),
            autoscaler("keda-hpa-worker", "worker-rule", "35500m"),
        ]);
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "autoscaling",
                "v2",
                "horizontalpodautoscalers",
                "HorizontalPodAutoscaler",
                true,
            ));
            let worker = from(json!({
                "metadata": {"name": "worker", "namespace": "shop"},
                "spec": {"serviceName": "", "selector": {}, "template": {}, "replicas": replicas},
                "status": {"replicas": replicas}
            }));
            let shop = NamespaceObjects {
                namespace: "shop".to_owned(),
                stateful_sets: vec![worker],
                ..NamespaceObjects::default()
            };
            s.objects.insert("shop".to_owned(), shop);
        });
        cluster
    }

    #[tokio::test]
    async fn a_rule_on_a_queue_has_the_work_that_waits() {
        let rule = &scaling(&on_a_queue(2)).await["items"][0];
        assert_eq!(
            (&rule["queue"], &rule["waiting"]),
            (&json!(true), &json!(71))
        );
    }

    #[tokio::test]
    async fn work_that_is_not_known_is_left_out_and_not_zero() {
        let refused = on_a_queue(2);
        refused.update(|s| {
            s.forbidden_resources.insert(AUTOSCALERS.to_owned());
            s.forbidden_in_namespaces.insert(AUTOSCALERS.to_owned());
        });
        let unserved = on_a_queue(2);
        unserved.update(|s| s.served.retain(|r| r.group != "autoscaling"));
        for cluster in [on_a_queue(0), on_a_queue_read_at(2, 6), refused, unserved] {
            let body = scaling(&cluster).await;
            let rule = body["items"][0].as_object().unwrap();
            assert_eq!(rule["queue"], true);
            assert!(!rule.contains_key("waiting"), "{body}");
        }
    }

    /// The autoscalers never answer, so a read of them would not either.
    #[tokio::test(start_paused = true)]
    async fn the_autoscalers_are_not_read_without_a_queue() {
        let asks = |cluster: MemoryCluster| async move {
            cluster.update(|s| {
                s.hanging.insert(AUTOSCALERS.to_owned());
            });
            let wait = std::time::Duration::from_secs(60);
            tokio::time::timeout(wait, scaling(&cluster)).await.is_err()
        };
        assert!(asks(on_a_queue(2)).await);
        let cron = scaled(
            "web",
            &json!({"scaleTargetRef": {"name": "web"}, "triggers": [{"type": "cron", "metadata": {}}]}),
        );
        assert!(!asks(cluster(vec![cron])).await);
    }
}
