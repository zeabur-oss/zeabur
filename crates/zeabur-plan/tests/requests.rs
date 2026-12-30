//! A change request that has no meaning does not parse, and the refusal names the field.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use serde_json::{Value, from_value, json, to_value};
    use zeabur_plan::Change;

    fn refusal(change: Value) -> String {
        from_value::<Change>(change).unwrap_err().to_string()
    }

    fn env(edit: &Value) -> Value {
        json!({"op": "env", "workload": {"kind": "Deployment", "name": "web"}, "changes": [edit]})
    }

    fn data(edit: &Value) -> Value {
        json!({"op": "data", "kind": "Secret", "name": "web", "changes": [edit]})
    }

    fn domain(route: &Value) -> Value {
        json!({"op": "addDomain", "workload": {"kind": "Deployment", "name": "web"},
            "hostname": "web.example.com", "route": route})
    }

    fn probe(set: &Value) -> Value {
        json!({"op": "probe", "workload": {"kind": "Deployment", "name": "web"},
            "probe": "readiness", "set": set})
    }

    fn service(field: &str, value: &Value) -> Value {
        json!({"op": "createImageService", "name": "web", "image": "nginx",
            "security": "restricted", field: value})
    }

    fn variable(variable: &Value) -> Value {
        service("variables", &json!([variable]))
    }

    fn build_env(edit: &Value) -> Value {
        json!({"op": "buildOptions", "build": "web", "env": [edit]})
    }

    #[test]
    fn a_request_without_a_meaning_is_refused_by_name() {
        let secret = json!({"secretKeyRef": {"name": "db", "key": "uri"}});
        let config = json!({"configMapKeyRef": {"name": "db", "key": "uri"}});
        for (change, named) in [
            (env(&json!({"op": "toggle", "name": "A"})), "`toggle`"),
            (
                env(&json!({"op": "set", "name": "A"})),
                "`value` or `valueFrom` of A",
            ),
            (
                env(&json!({"op": "set", "name": "A", "value": "1", "valueFrom": secret})),
                "`value` or `valueFrom` of A",
            ),
            (
                env(&json!({"op": "set", "name": "A", "valueFrom": {}})),
                "`valueFrom`: set one of",
            ),
            (
                env(&json!({"op": "set", "name": "A", "valueFrom": {
                    "secretKeyRef": {"name": "db", "key": "uri"},
                    "fieldRef": {"fieldPath": "metadata.name"}}})),
                "`valueFrom`: set one of",
            ),
            (
                env(
                    &json!({"op": "set", "name": "A", "valueFrom": {"secretKeyRef": {"name": "db"}}}),
                ),
                "`valueFrom`: missing field `key`",
            ),
            (
                env(&json!({"op": "set", "name": "A", "valueFrom": {"secretName": "db"}})),
                "`valueFrom`: unknown field `secretName`",
            ),
            (
                env(&json!({"op": "remove", "name": "A", "value": "1"})),
                "`value`",
            ),
            (
                build_env(&json!({"op": "set", "name": "A", "valueFrom": config})),
                "`configMapKeyRef`",
            ),
            (data(&json!({"op": "set", "key": "A"})), "`value`"),
            (
                data(&json!({"op": "remove", "key": "A", "value": "1"})),
                "`value`",
            ),
            (
                domain(
                    &json!({"type": "gateway", "namespace": "edge", "name": "public",
                    "certificate": {"type": "issuer", "name": "letsencrypt"}}),
                ),
                "`certificate`",
            ),
            (
                domain(&json!({"type": "ingress", "namespace": "edge"})),
                "`namespace`",
            ),
            (
                probe(&json!({"httpGet": {"port": 80}, "exec": {"command": ["true"]}})),
                "`httpGet`, `tcpSocket`, `grpc` and `exec`",
            ),
            (
                probe(&json!({"tcpSocket": {"port": 80, "path": "/"}})),
                "`path`",
            ),
            (
                probe(&json!({"httpGet": {"port": 80, "scheme": "FTP"}})),
                "`FTP`",
            ),
            (probe(&json!({"exec": {}})), "`command`"),
            (
                variable(&json!({"name": "A"})),
                "`value` or `valueFrom` of A",
            ),
            (
                variable(&json!({"name": "A", "value": "1", "valueFrom": secret})),
                "`value` or `valueFrom` of A",
            ),
            (
                variable(&json!({"name": "A", "valueFrom": config})),
                "`configMapKeyRef`",
            ),
            (
                variable(&json!({"name": "A", "valueFrom": secret, "expands": true})),
                "`expands` of A",
            ),
            (service("pullSecret", &json!("team")), "`pullSecret`"),
            (
                service(
                    "pull",
                    &json!({"type": "secret", "name": "team", "password": "x"}),
                ),
                "`password`",
            ),
        ] {
            let refusal = refusal(change.clone());
            assert!(refusal.contains(named), "{change}: {refusal}");
        }
    }

    /// The answer for a Compose file holds changes that the panel sends back as they are.
    #[test]
    fn a_change_is_written_as_it_is_read() {
        for change in [
            env(&json!({"op": "set", "name": "A", "value": "1"})),
            env(
                &json!({"op": "set", "name": "A", "valueFrom": {"fieldRef": {"fieldPath": "metadata.name"}}}),
            ),
            env(&json!({"op": "remove", "name": "A"})),
            data(&json!({"op": "add", "key": "A", "value": "1"})),
            domain(
                &json!({"type": "ingress", "certificate": {"type": "issuer", "name": "letsencrypt"}}),
            ),
            domain(&json!({"type": "gateway", "namespace": "edge", "name": "public"})),
            probe(&json!({"httpGet": {"port": 80, "scheme": "HTTPS"}, "periodSeconds": 5})),
            probe(&json!({"timeoutSeconds": 5})),
        ] {
            let mut written = to_value(from_value::<Change>(change.clone()).unwrap()).unwrap();
            written
                .as_object_mut()
                .unwrap()
                .retain(|_, value| !value.is_null());
            assert_eq!(written, change);
        }
    }
}
