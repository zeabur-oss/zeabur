//! What deleting a service takes with it, for snapshot objects the fixtures cannot hold.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json};
    use zeabur_graph::{OtherObject, Snapshot, evidence};
    use zeabur_model::{WorkloadKind, WorkloadRef};
    use zeabur_plan::owned;

    fn deployment(name: &str) -> serde_json::Value {
        json!({
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "metadata": {"name": name, "namespace": "demo", "uid": format!("d-{name}")},
            "spec": {
                "selector": {"matchLabels": {"app": name}},
                "template": {
                    "metadata": {"labels": {"app": name}},
                    "spec": {"containers": [{"name": "app", "image": "example/app:1"}]}
                }
            }
        })
    }

    #[test]
    fn a_custom_kind_named_like_a_service_does_not_share_it() {
        let snapshot = Snapshot {
            namespace: "demo".to_owned(),
            deployments: vec![
                from_value(deployment("web")).unwrap(),
                from_value(deployment("api")).unwrap(),
            ],
            services: vec![
                from_value(json!({
                    "apiVersion": "v1",
                    "kind": "Service",
                    "metadata": {
                        "name": "web",
                        "namespace": "demo",
                        "labels": {"app.kubernetes.io/name": "web"}
                    },
                    "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
                }))
                .unwrap(),
            ],
            others: vec![OtherObject {
                api_version: "example.com/v1".to_owned(),
                kind: "Service".to_owned(),
                metadata: from_value(json!({
                    "name": "web",
                    "namespace": "demo",
                    "ownerReferences": [{
                        "apiVersion": "apps/v1", "kind": "Deployment", "name": "api",
                        "uid": "d-api", "controller": true
                    }]
                }))
                .unwrap(),
            }],
            ..Snapshot::default()
        };
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let plan = owned(&snapshot, &evidence(&snapshot), &[], &web);
        let deleted: Vec<&str> = plan.offered.iter().map(|(_, name)| name.as_str()).collect();
        assert_eq!(deleted, ["web"]);
    }
}
