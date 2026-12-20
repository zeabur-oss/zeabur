//! The component Jobs: each Job in `zeabur-components` with its steps and objects from its newest
//! Pod's log, read again after the page closes, never from a Pod of the Job it replaced, and the
//! refusal of someone who is not a cluster administrator.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects};

    use crate::common::{app, send};

    const NAMESPACE: &str = "zeabur-components";

    fn job() -> Value {
        let spec = json!({
            "component": "cert-manager",
            "sourceDigest": "sha256:0",
            "catalogVersion": "v0.8.0", "action": "install",
            "releases": [
                {"type": "helm", "component": "cert-manager", "name": "cert-manager", "releaseName": "cert-manager",
                 "namespace": "cert-manager", "chart": "oci://quay.io/jetstack/charts/cert-manager",
                 "version": "v1.19.1", "chartDigest": "sha256:1", "values": []},
                {"type": "inline", "name": "issuers", "namespace": "cert-manager",
                 "file": "/values/issuers/objects.yaml"},
            ],
        });
        json!({
            "metadata": {"name": "component-cert-manager", "namespace": NAMESPACE,
                         "uid": "current", "creationTimestamp": "2026-12-21T01:00:00Z"},
            "spec": {"template": {"spec": {"containers": [{"name": "job", "args": [spec.to_string()]}]}}},
        })
    }

    fn pod(name: &str, created: &str, job: &str) -> Value {
        json!({"metadata": {"name": name, "namespace": NAMESPACE, "creationTimestamp": created,
            "labels": {"batch.kubernetes.io/job-name": "component-cert-manager"},
            "ownerReferences": [{"apiVersion": "batch/v1", "kind": "Job",
                "name": "component-cert-manager", "uid": job, "controller": true}]}})
    }

    fn cluster(admin: bool) -> MemoryCluster {
        let log = [
            json!({"event": "started", "release": "cert-manager", "step": "pull", "time": "2026-12-21T01:00:05Z"}),
            json!({"event": "objects", "release": "cert-manager", "objects": [
                {"apiVersion": "apps/v1", "kind": "Deployment", "namespace": "cert-manager", "name": "cert-manager-webhook"}]}),
            json!({"event": "started", "release": "cert-manager", "step": "wait", "time": "2026-12-21T01:01:00Z"}),
            json!({"event": "waiting", "release": "cert-manager", "object":
                {"apiVersion": "apps/v1", "kind": "Deployment", "namespace": "cert-manager", "name": "cert-manager-webhook"},
                "message": "0 of 1 replicas are ready"}),
        ]
        .map(|e| e.to_string())
        .join("\n");
        let cluster = MemoryCluster::new(State {
            identity: Identity {
                username: "zeabur:alice@example.com".to_owned(),
                ..Identity::default()
            },
            objects: BTreeMap::from([(
                NAMESPACE.to_owned(),
                NamespaceObjects {
                    namespace: NAMESPACE.to_owned(),
                    jobs: vec![serde_json::from_value(job()).unwrap()],
                    pods: vec![
                        serde_json::from_value(pod(
                            "component-cert-manager-old",
                            "2026-12-21T00:00:00Z",
                            "current",
                        ))
                        .unwrap(),
                        serde_json::from_value(pod(
                            "component-cert-manager-new",
                            "2026-12-21T01:00:01Z",
                            "current",
                        ))
                        .unwrap(),
                        // The replaced Job's Pod, which garbage collection has not deleted yet.
                        serde_json::from_value(pod(
                            "component-cert-manager-replaced",
                            "2026-12-21T01:00:02Z",
                            "replaced",
                        ))
                        .unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            )]),
            logs: BTreeMap::from([
                (format!("{NAMESPACE}/component-cert-manager-new/job"), log),
                (
                    format!("{NAMESPACE}/component-cert-manager-old/job"),
                    "{}".to_owned(),
                ),
            ]),
            ..State::default()
        });
        cluster.update(|s| s.cluster_wide_denied = !admin);
        cluster
    }

    #[tokio::test]
    async fn a_job_shows_its_steps_and_the_objects_it_waits_for() {
        let app = app(&cluster(true));
        let (status, list) = send(&app, "GET", "/api/v1/cluster/component-jobs", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let job = &list["items"][0];
        assert_eq!(job["component"], "cert-manager");
        assert_eq!(job["state"], "running");
        assert_eq!(job["pod"], "component-cert-manager-new");
        let chart = &job["releases"][0];
        let steps: Vec<String> = chart["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                format!(
                    "{}={}",
                    s["step"].as_str().unwrap(),
                    s["state"].as_str().unwrap()
                )
            })
            .collect();
        assert_eq!(
            steps,
            [
                "pull=done",
                "template=done",
                "crds=done",
                "upgrade=done",
                "wait=running"
            ]
        );
        assert_eq!(chart["objects"][0]["waiting"], "0 of 1 replicas are ready");
        assert_eq!(job["releases"][1]["steps"][0]["state"], "pending");
        // Reading again, as a page that opens later does, shows the same.
        let (_, again) = send(&app, "GET", "/api/v1/cluster/component-jobs", None).await;
        assert_eq!(again, list);
    }

    #[tokio::test]
    async fn someone_who_is_not_a_cluster_administrator_is_refused() {
        let app = app(&cluster(false));
        let (status, refused) = send(&app, "GET", "/api/v1/cluster/component-jobs", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(
            refused["denied"],
            json!({"verb": "*", "group": "*", "resource": "*"})
        );
    }
}
