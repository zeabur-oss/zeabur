//! A CronJob's runs against an in-memory cluster: which Jobs are its runs, and what is read.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, from_value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{Identity, NamespaceObjects};

    use crate::common::{app, send};

    const RUNS: &str = "/api/v1/projects/shop/services/cronjob/nightly/runs";

    fn owned(name: &str, kind: &str, owner: &str) -> Value {
        json!({"name": name, "namespace": "shop",
            "creationTimestamp": "2026-10-23T03:00:00Z",
            "ownerReferences": [{"apiVersion": "batch/v1", "kind": kind, "name": owner,
                "uid": "u", "controller": true}]})
    }

    fn shop() -> State {
        let job = |name: &str, owner: &str| {
            from_value(json!({"metadata": owned(name, "CronJob", owner), "status": {"active": 1}}))
                .unwrap()
        };
        State {
            identity: Identity {
                username: "alice".to_owned(),
                ..Identity::default()
            },
            namespaces: vec![from_value(json!({"metadata": {"name": "shop"}})).unwrap()],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    cron_jobs: vec![
                        from_value(json!({"metadata": {"name": "nightly", "namespace": "shop"},
                            "spec": {"schedule": "0 3 * * *", "jobTemplate": {}}}))
                        .unwrap(),
                    ],
                    jobs: vec![job("nightly-1", "nightly"), job("hourly-1", "hourly")],
                    pods: vec![
                        from_value(json!({"metadata": owned("nightly-1-a", "Job", "nightly-1")}))
                            .unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        }
    }

    #[tokio::test]
    async fn the_runs_of_a_cron_job_are_read_without_the_rest_of_the_project() {
        let recorded = Recording::new(MemoryCluster::new(shop()));
        let (status, body) = send(&app(&recorded), "GET", RUNS, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let runs: Vec<_> = body["runs"].as_array().unwrap().iter().collect();
        assert_eq!(runs.len(), 1, "{body}");
        assert_eq!(runs[0]["name"], "nightly-1");
        assert_eq!(runs[0]["pods"], json!(["nightly-1-a"]));
        assert!(!recorded.tally().contains_key("namespace_objects shop"));
    }
}
