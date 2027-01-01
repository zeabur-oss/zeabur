//! A domain's own certificate: the plan checks it and hides its key, the apply stores it in a
//! `kubernetes.io/tls` Secret, and the dates endpoint answers without the key.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Service};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource, WriteBody};

    use crate::common::{app, apply_body, send};

    const CERT: &str = include_str!("../../src/projects/writes/testdata/shop.crt");
    const KEY: &str = include_str!("../../src/projects/writes/testdata/shop.key");

    fn cluster() -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        let web: Deployment = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "7"},
            "spec": {"selector": {"matchLabels": {"app": "web"}},
                     "template": {"metadata": {"labels": {"app": "web"}},
                                  "spec": {"containers": [{"name": "web", "image": "web:1"}]}}}
        }))
        .unwrap();
        let service: Service = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"selector": {"app": "web"}, "ports": [{"port": 8080}]}
        }))
        .unwrap();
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
                    deployments: vec![web],
                    services: vec![service],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn key_line() -> &'static str {
        KEY.lines().nth(1).unwrap()
    }

    /// The key goes into the Secret the apply writes and never into an answer.
    #[tokio::test]
    async fn an_own_certificate_is_stored_and_its_key_never_comes_back() {
        let cluster = cluster();
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "addDomain",
            "workload": {"kind": "Deployment", "name": "web"}, "hostname": "shop.example.test",
            "route": {"type": "ingress",
                "certificate": {"type": "own", "certificate": CERT, "key": KEY}}}]});
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(
            planned["warnings"],
            json!([{"type": "ownCertificate", "hostname": "shop.example.test",
                    "notAfter": "2126-01-01T00:00:00Z"}])
        );
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert!(!applied.to_string().contains(key_line()));
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let secret = writes
            .iter()
            .find(|w| w.target.resource.kind == "Secret")
            .and_then(|w| {
                if let WriteBody::Create(body) = &w.body {
                    Some(body.clone())
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(secret["type"], "kubernetes.io/tls");
        assert_eq!(secret["metadata"]["name"], "web-shop-example-test-cert");
        let stored = BTreeMap::from([
            ("tls.crt".to_owned(), CERT.as_bytes().to_vec()),
            ("tls.key".to_owned(), KEY.as_bytes().to_vec()),
        ]);
        cluster.update(|s| {
            s.secret_values
                .insert("shop/web-shop-example-test-cert".to_owned(), stored);
        });

        let (status, dates) = send(
            &app,
            "GET",
            "/api/v1/projects/shop/certificates/web-shop-example-test-cert",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{dates}");
        assert_eq!(
            dates,
            json!({"secretName": "web-shop-example-test-cert",
                   "notAfter": "2126-01-01T00:00:00Z"})
        );
        assert!(!dates.to_string().contains(key_line()));
    }

    /// An own certificate goes when its hostname moves to an issuer, and stays while the pods that
    /// could mount it cannot be read.
    #[tokio::test]
    async fn an_own_certificate_goes_with_the_move_to_an_issuer_unless_pods_are_unread() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "cert-manager.io",
                "v1",
                "clusterissuers",
                "ClusterIssuer",
                false,
            ));
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
                    "metadata": {"name": "letsencrypt"},
                    "spec": {"acme": {"server": "https://acme.example.test/directory",
                        "privateKeySecretRef": {"name": "letsencrypt"},
                        "solvers": [{"http01": {"ingress": {}}}]}},
                    "status": {"conditions": [{"type": "Ready", "status": "True"}]}
                }))
                .unwrap(),
            );
        });
        let app = app(&cluster);
        let own = json!([{"op": "addDomain",
            "workload": {"kind": "Deployment", "name": "web"}, "hostname": "shop.example.test",
            "route": {"type": "ingress",
                "certificate": {"type": "own", "certificate": CERT, "key": KEY}}}]);
        let base = "/api/v1/projects/shop";
        let ask = json!({"changes": own});
        let (status, planned) = send(&app, "POST", &format!("{base}/plan"), Some(&ask)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let body = apply_body(&own, &planned);
        let (status, applied) = send(&app, "POST", &format!("{base}/apply"), Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");

        let objects = planned["objects"].as_array().unwrap().iter();
        let route = objects
            .map(|o| &o["target"])
            .find(|t| t["kind"] == "Ingress")
            .unwrap();
        let ask = json!({"changes": [{"op": "certificate",
            "route": {"kind": "Ingress", "name": route["name"]}, "hostname": "shop.example.test",
            "certificate": {"type": "issuer", "name": "letsencrypt"}}]});
        let deleted = |planned: &Value| -> Vec<Value> {
            let objects = planned["objects"].as_array().unwrap().iter();
            let deletes = objects.filter(|o| o["write"]["type"] == "delete");
            deletes.map(|o| o["target"]["name"].clone()).collect()
        };
        let (status, planned) = send(&app, "POST", &format!("{base}/plan"), Some(&ask)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(deleted(&planned), ["web-shop-example-test-cert"]);

        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("pods".to_owned());
        });
        let (status, planned) = send(&app, "POST", &format!("{base}/plan"), Some(&ask)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(deleted(&planned), Vec::<Value>::new());
        let stays = json!({"type": "stays", "reason": "notSelected",
            "object": {"kind": "Secret", "name": "web-shop-example-test-cert"}});
        assert!(
            planned["warnings"].as_array().unwrap().contains(&stays),
            "{planned}"
        );
    }

    /// A key that is not the certificate's is refused at its field, without echoing it.
    #[tokio::test]
    async fn a_mismatched_key_is_refused_at_its_field() {
        let cluster = cluster();
        let app = app(&cluster);
        let other = include_str!("../../src/projects/writes/testdata/other.key");
        let request = json!({"changes": [{"op": "addDomain",
            "workload": {"kind": "Deployment", "name": "web"}, "hostname": "shop.example.test",
            "route": {"type": "ingress",
                "certificate": {"type": "own", "certificate": CERT, "key": other}}}]});
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["at"], json!({"change": 0, "field": "key"}));
        assert!(!problem.to_string().contains(other.lines().nth(1).unwrap()));
    }
}
