//! A container reads every key of a Secret (`envFrom`), also of one the same plan creates, as
//! the variables tab does when it adds the first secret variable of a service.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{Value, from_value, json};
    use zeabur_graph::Snapshot;
    use zeabur_model::{WorkloadKind, WorkloadRef};
    use zeabur_plan::{
        Change, ClusterInputs, DataKind, EnvImportChange, Input, Plan, PlanError, PlanRequest,
        ServedKind, plan,
    };

    fn snapshot() -> Snapshot {
        let deployment = json!({
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "shop", "uid": "d1", "resourceVersion": "1"},
            "spec": {
                "selector": {"matchLabels": {"app": "web"}},
                "template": {
                    "metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{"name": "web", "image": "nginx:1.27"}]}
                }
            }
        });
        Snapshot {
            namespace: "shop".to_owned(),
            deployments: vec![from_value(deployment).unwrap()],
            ..Snapshot::default()
        }
    }

    fn import() -> Change {
        Change::EnvImport(EnvImportChange {
            workload: WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: "web".to_owned(),
            },
            container: None,
            kind: DataKind::Secret,
            name: "web-env".to_owned(),
            remove: false,
        })
    }

    fn create_secret() -> Change {
        Change::Create {
            object: json!({
                "apiVersion": "v1",
                "kind": "Secret",
                "metadata": {"name": "web-env", "labels": {"app.kubernetes.io/name": "web"}},
                "type": "Opaque",
                "stringData": {"API_KEY": "s3cret"}
            }),
            yaml: None,
            generate: BTreeMap::new(),
            copy_from: None,
        }
    }

    fn planned(changes: Vec<Change>) -> Result<Plan, PlanError> {
        let snapshot = snapshot();
        let kinds = [ServedKind {
            group: String::new(),
            kind: "Secret".to_owned(),
            plural: "secrets".to_owned(),
            namespaced: true,
        }];
        plan(
            Input {
                cluster: ClusterInputs {
                    kinds: &kinds,
                    ..ClusterInputs::default()
                },
                ..Input::new(&snapshot, "2026-12-10T00:00:00Z")
            },
            &PlanRequest { changes },
        )
    }

    #[test]
    fn a_secret_the_plan_creates_can_be_imported() {
        let plan = planned(vec![import(), create_secret()]).unwrap();
        let kinds: Vec<&str> = plan
            .objects
            .iter()
            .map(|o| o.target.kind.as_str())
            .collect();
        assert!(kinds.contains(&"Secret"), "{kinds:?}");
        assert!(kinds.contains(&"Deployment"), "{kinds:?}");
        let deployment = plan
            .objects
            .iter()
            .find(|o| o.target.kind == "Deployment")
            .unwrap();
        let after: &Value = deployment.after.as_ref().unwrap();
        assert_eq!(
            after.pointer("/spec/template/spec/containers/0/envFrom"),
            Some(&json!([{"secretRef": {"name": "web-env"}}]))
        );
    }

    #[test]
    fn a_secret_nobody_makes_is_refused() {
        let error = planned(vec![import()]).unwrap_err();
        assert_eq!(error.code, "unknown_object");
    }

    #[test]
    fn a_config_map_of_the_same_name_is_not_the_secret() {
        let config_map = Change::Create {
            object: json!({
                "apiVersion": "v1",
                "kind": "ConfigMap",
                "metadata": {"name": "web-env"},
            }),
            yaml: None,
            generate: BTreeMap::new(),
            copy_from: None,
        };
        let error = planned(vec![import(), config_map]).unwrap_err();
        assert_eq!(error.code, "unknown_object");
    }
}
