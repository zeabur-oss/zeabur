//! A change of one setting of a health check, of the resources or of the start command leaves the
//! others as they are.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use serde_json::{Value, from_value, json};
    use zeabur_graph::Snapshot;
    use zeabur_plan::json::apply_patch;
    use zeabur_plan::{Input, PlanError, PlanRequest, Write, plan};

    const CONTAINER: &str = "/spec/template/spec/containers/0";

    /// A Deployment whose container has every field of the checks and the resources set.
    fn web() -> Value {
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "3", "generation": 1},
            "spec": {"selector": {"matchLabels": {"app": "web"}}, "template": {
                "metadata": {"labels": {"app": "web"}},
                "spec": {"containers": [{
                    "name": "web", "image": "example/web:1",
                    "command": ["/web"], "args": ["--listen", "8443"],
                    "ports": [{"name": "https", "containerPort": 8443}, {"containerPort": 9000}],
                    "readinessProbe": {
                        "httpGet": {
                            "path": "/healthz", "port": "https", "scheme": "HTTPS",
                            "host": "web.example.com",
                            "httpHeaders": [{"name": "X-Check", "value": "zeabur"}]
                        },
                        "initialDelaySeconds": 60, "periodSeconds": 15, "timeoutSeconds": 5,
                        "successThreshold": 2, "failureThreshold": 4,
                        "terminationGracePeriodSeconds": 30
                    },
                    "livenessProbe": {
                        "exec": {"command": ["sh", "-c", "a && b"]},
                        "initialDelaySeconds": 60, "timeoutSeconds": 5
                    },
                    "startupProbe": {
                        "grpc": {"port": 9000, "service": "ready"}, "failureThreshold": 30
                    },
                    "resources": {
                        "requests": {"cpu": "100m", "memory": "128Mi", "nvidia.com/gpu": "1"},
                        "limits": {
                            "cpu": "1", "memory": "256Mi", "ephemeral-storage": "2Gi",
                            "nvidia.com/gpu": "1"
                        },
                        "claims": [{"name": "device"}]
                    }
                }]}
            }}
        })
    }

    /// A namespace that holds the Deployment.
    fn snapshot() -> Snapshot {
        Snapshot {
            namespace: "shop".to_owned(),
            deployments: vec![from_value(web()).unwrap()],
            ..Snapshot::default()
        }
    }

    /// The request for `change` of the Deployment.
    fn requested(mut change: Value) -> PlanRequest {
        change["workload"] = json!({"kind": "Deployment", "name": "web"});
        from_value(json!({"changes": [change]})).unwrap()
    }

    /// The Deployment with `operations` applied to it.
    fn patched(operations: &[json_patch::PatchOperation]) -> Value {
        apply_patch(&web(), operations).unwrap()
    }

    /// What the write of `change` leaves in the cluster.
    fn written(change: Value) -> Result<Value, PlanError> {
        let input = snapshot();
        let plan = plan(
            Input::new(&input, "2026-10-23T00:00:00Z"),
            &requested(change),
        )?;
        let Write::Patch { operations, .. } = &plan.objects[0].write else {
            panic!("the Deployment is patched");
        };
        Ok(patched(operations))
    }

    /// The stored Deployment with each value set at its place in the container.
    fn stored_with(values: &[(&str, Value)]) -> Value {
        let mut object = web();
        for (at, value) in values {
            *object.pointer_mut(&format!("{CONTAINER}{at}")).unwrap() = value.clone();
        }
        object
    }

    fn probe(kind: &str, set: &Value) -> Result<Value, PlanError> {
        written(json!({"op": "probe", "probe": kind, "set": set}))
    }

    #[test]
    fn an_edit_of_a_check_changes_only_the_field_it_names() {
        let cases = [
            (
                "readiness",
                json!({"path": "/ready"}),
                "/readinessProbe/httpGet/path",
                json!("/ready"),
            ),
            (
                "readiness",
                json!({"port": 9000}),
                "/readinessProbe/httpGet/port",
                json!(9000),
            ),
            (
                "readiness",
                json!({"periodSeconds": 20}),
                "/readinessProbe/periodSeconds",
                json!(20),
            ),
            (
                "liveness",
                json!({"command": ["sh", "-c", "a && c"]}),
                "/livenessProbe/exec/command",
                json!(["sh", "-c", "a && c"]),
            ),
            (
                "startup",
                json!({"port": 8443}),
                "/startupProbe/grpc/port",
                json!(8443),
            ),
        ];
        for (kind, set, at, value) in cases {
            assert_eq!(
                probe(kind, &set).unwrap(),
                stored_with(&[(at, value)]),
                "{set}"
            );
        }
    }

    #[test]
    fn another_kind_of_check_keeps_when_and_how_often_it_runs() {
        let set = json!({"handler": "Exec", "command": ["cat", "/tmp/ready file"]});
        assert_eq!(
            probe("readiness", &set).unwrap(),
            stored_with(&[(
                "/readinessProbe",
                json!({
                    "exec": {"command": ["cat", "/tmp/ready file"]},
                    "initialDelaySeconds": 60, "periodSeconds": 15, "timeoutSeconds": 5,
                    "successThreshold": 2, "failureThreshold": 4,
                    "terminationGracePeriodSeconds": 30
                })
            )])
        );
    }

    #[test]
    fn a_field_that_the_present_check_does_not_have_is_refused() {
        for (kind, set) in [
            ("liveness", json!({"path": "/ready"})),
            ("liveness", json!({"port": 9000})),
            ("startup", json!({"scheme": "HTTPS"})),
            ("readiness", json!({"command": ["true"]})),
        ] {
            let refused = probe(kind, &set).unwrap_err();
            assert_eq!(refused.code, "probe_field_mismatch", "{set}");
        }
    }

    #[test]
    fn an_edit_of_the_resources_changes_only_the_amounts_it_names() {
        let resources = |set: Value| {
            let mut change = set;
            change["op"] = json!("resources");
            written(change).unwrap()
        };
        assert_eq!(
            resources(json!({"limits": {"memory": "512Mi"}})),
            stored_with(&[("/resources/limits/memory", json!("512Mi"))])
        );
        assert_eq!(
            resources(json!({"requests": {"cpu": null}, "limits": {"cpu": null}})),
            stored_with(&[
                (
                    "/resources/requests",
                    json!({"memory": "128Mi", "nvidia.com/gpu": "1"})
                ),
                (
                    "/resources/limits",
                    json!({"memory": "256Mi", "ephemeral-storage": "2Gi", "nvidia.com/gpu": "1"})
                ),
            ])
        );
    }
    #[test]
    fn a_start_command_replaces_command_and_args_together() {
        let set = |set: Value| written(json!({"op": "startCommand", "set": set}));
        let without = |fields: &[&str]| {
            let mut object = web();
            let container = object.pointer_mut(CONTAINER).unwrap();
            for field in fields {
                container.as_object_mut().unwrap().remove(*field);
            }
            object
        };
        let mut shell = without(&["args"]);
        shell.pointer_mut(CONTAINER).unwrap()["command"] =
            json!(["/bin/sh", "-c", "echo $$$ $$(PORT) $$(date +%F)"]);
        assert_eq!(
            set(json!({"type": "shell", "line": "echo $$ $(PORT) $(date +%F)"})).unwrap(),
            shell
        );
        for own in [
            json!(null),
            json!({"type": "shell", "line": " \n"}),
            json!({"type": "program"}),
        ] {
            assert_eq!(set(own).unwrap(), without(&["command", "args"]));
        }
    }
}
