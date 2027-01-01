//! The cluster suggestions that fence the stores from Zeabur Catalog, and its plan, against an
//! in-memory cluster.

#[cfg(test)]
pub(crate) mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::Settings;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, Identity};

    use crate::common::send;
    use crate::support::{TestApi, apply_setting};

    const PLAN: &str = "/api/v1/cluster/store-fences/zeabur-metrics-store/plan";
    const NAME: &str = "zeabur-metrics-store";

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    pub(crate) fn cluster() -> MemoryCluster {
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec![],
                ..Identity::default()
            },
            dynamic: vec![
                object(json!({"apiVersion": "v1", "kind": "Service",
                    "metadata": {"name": "vmsingle-vm-victoria-metrics-k8s-stack",
                                 "namespace": "observability"}})),
                object(json!({"apiVersion": "v1", "kind": "Service",
                    "metadata": {"name": "vlsingle-victoria-logs", "namespace": "observability"}})),
            ],
            ..State::default()
        })
    }

    pub(crate) fn in_cluster() -> Settings {
        Settings {
            namespace: Some("zeabur".to_owned()),
            ..Settings::default()
        }
    }

    fn open(gaps: &Value, fence: &str) -> Option<Value> {
        gaps["items"]
            .as_array()?
            .iter()
            .find(|g| g["rule"] == "store-open" && g["fix"]["store"] == fence)
            .cloned()
    }

    #[tokio::test]
    async fn an_open_metrics_store_is_a_cluster_suggestion_whose_plan_creates_its_policy() {
        let cluster = cluster();
        let router = TestApi::new(&cluster).with_settings(in_cluster()).router();
        let (status, gaps) = send(&router, "GET", "/api/v1/cluster/gaps", None).await;
        assert_eq!(status, StatusCode::OK, "{gaps}");
        let gap = open(&gaps, "zeabur-metrics-store").expect("the store is installed and open");
        assert_eq!(gap["severity"], "warning");
        assert_eq!(
            gap["subject"]["name"],
            "vmsingle-vm-victoria-metrics-k8s-stack"
        );
        assert_eq!(gap["fix"]["type"], "fenceStore");
        let logs = open(&gaps, "zeabur-log-store").expect("the log store is open too");
        assert_eq!(logs["subject"]["name"], "vlsingle-victoria-logs");

        let (status, plan) = send(&router, "POST", PLAN, None).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let write = &plan["writes"][0];
        assert_eq!(write["target"]["namespace"], "observability");
        assert_eq!(write["target"]["name"], "zeabur-metrics-store");
        let body = &write["write"]["body"];
        assert_eq!(body["kind"], "NetworkPolicy");
        assert!(
            body["spec"]["ingress"][0]["from"]
                .as_array()
                .unwrap()
                .iter()
                .any(
                    |peer| peer["namespaceSelector"]["matchLabels"]["kubernetes.io/metadata.name"]
                        == "zeabur"
                ),
            "{body}"
        );

        // Only the policy Zeabur plans is created.
        let mut changed = plan.clone();
        changed["writes"][0]["write"]["body"]["spec"]["ingress"] = json!([{}]);
        let (status, problem) = apply_setting(
            &router,
            json!({"type": "storeFence", "name": NAME}),
            &changed,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));

        let (status, body) =
            apply_setting(&router, json!({"type": "storeFence", "name": NAME}), &plan).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].target.name, "zeabur-metrics-store");

        let policy = object(write["write"]["body"].clone());
        cluster.update(|s| s.dynamic.push(policy));
        let (_, gaps) = send(&router, "GET", "/api/v1/cluster/gaps", None).await;
        assert_eq!(open(&gaps, "zeabur-metrics-store"), None);
        assert!(open(&gaps, "zeabur-log-store").is_some());
    }

    #[tokio::test]
    async fn the_store_policy_from_an_upgrade_needs_no_change() {
        let cluster = cluster();
        let router = TestApi::new(&cluster).with_settings(in_cluster()).router();
        let (_, plan) = send(&router, "POST", PLAN, None).await;
        let mut policy = object(plan["writes"][0]["write"]["body"].clone());
        let from = policy
            .data
            .pointer_mut("/spec/ingress/0/from")
            .unwrap()
            .as_array_mut()
            .unwrap();
        from.push(json!({
            "namespaceSelector":{"matchLabels":{"kubernetes.io/metadata.name":"zeabur"}},
            "podSelector":{"matchLabels":{"app.kubernetes.io/name":"zeabur-proxy"}}
        }));
        cluster.update(|s| s.dynamic.push(policy));
        let (_, gaps) = send(&router, "GET", "/api/v1/cluster/gaps", None).await;
        assert!(
            !gaps["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["rule"] == "store-policy"),
            "{gaps}"
        );
    }

    #[tokio::test]
    async fn a_store_policy_with_other_content_is_said_and_not_overwritten() {
        let cluster = cluster();
        cluster.update(|s| {
            s.dynamic.push(object(json!({
                "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                "metadata": {"name": "zeabur-metrics-store", "namespace": "observability"},
                "spec": {"podSelector": {}, "policyTypes": ["Ingress"], "ingress": [{}]}
            })));
        });
        let router = TestApi::new(&cluster).with_settings(in_cluster()).router();
        let (status, gaps) = send(&router, "GET", "/api/v1/cluster/gaps", None).await;
        assert_eq!(status, StatusCode::OK, "{gaps}");
        assert_eq!(open(&gaps, "zeabur-metrics-store"), None);
        let gap = gaps["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gap| gap["rule"] == "store-policy")
            .expect("the policy has other content");
        assert_eq!(gap["fix"]["type"], "manual");
        assert_eq!(
            gap["subject"]["name"],
            "vmsingle-vm-victoria-metrics-k8s-stack"
        );
    }

    #[tokio::test]
    async fn zeabur_on_a_persons_computer_offers_no_fence() {
        let cluster = cluster();
        let router = TestApi::new(&cluster).router();
        let (_, gaps) = send(&router, "GET", "/api/v1/cluster/gaps", None).await;
        assert_eq!(open(&gaps, "zeabur-metrics-store"), None);
        let (status, problem) = send(&router, "POST", PLAN, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
    }
}
