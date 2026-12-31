//! A service's route trace against an in-memory cluster and fixed DNS answers: every hop from DNS
//! to a ready pod, the first failure as a diagnosis, and the plan that fixes a wrong target port.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Pod, Secret, Service};
    use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, SecretSummary, ServedResource};
    use zeabur_telemetry::Feature;

    use crate::common::{apply_body, send};
    use crate::support::{TestApi, of_replica_set, recorder, replica_set, taken};

    const TRACE: &str = "/api/v1/projects/shop/services/deployment/web/trace";

    fn from<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn shop() -> NamespaceObjects {
        NamespaceObjects {
            namespace: "shop".to_owned(),
            deployments: vec![from(json!({
                "metadata": {"name": "web", "namespace": "shop", "uid": "web-uid"},
                "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "web"}},
                    "template": {"metadata": {"labels": {"app": "web"}},
                        "spec": {"containers": [{"name": "web", "image": "nginx:1.29",
                            "ports": [{"containerPort": 8080}]}]}}},
                "status": {"replicas": 1, "readyReplicas": 1}
            }))],
            pods: vec![from::<Pod>(json!({
                "metadata": {"name": "web-1", "namespace": "shop", "labels": {"app": "web"},
                    "ownerReferences": of_replica_set("web-5d8f")},
                "spec": {"nodeName": "node-a", "containers": [{"name": "web", "image": "nginx:1.29"}]},
                "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}],
                    "containerStatuses": [{"name": "web", "image": "nginx:1.29", "imageID": "",
                        "ready": true, "restartCount": 0, "state": {"running": {}}}]}
            }))],
            services: vec![from::<Service>(json!({
                "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "7"},
                "spec": {"selector": {"app": "web"}, "ports": [{"port": 80, "targetPort": "http"}]}
            }))],
            secrets: vec![SecretSummary {
                secret: from::<Secret>(
                    json!({"metadata": {"name": "web-tls", "namespace": "shop"},
                    "type": "kubernetes.io/tls"}),
                ),
                key_count: 2,
            }],
            ingresses: vec![from::<Ingress>(json!({
                "metadata": {"name": "web", "namespace": "shop"},
                "spec": {"ingressClassName": "traefik",
                    "tls": [{"hosts": ["shop.example.test"], "secretName": "web-tls"}],
                    "rules": [{"host": "shop.example.test", "http": {"paths": [{"path": "/",
                        "pathType": "Prefix",
                        "backend": {"service": {"name": "web", "port": {"number": 80}}}}]}}]},
                "status": {"loadBalancer": {"ingress": [{"ip": "203.0.113.10"}]}}
            }))],
            ..NamespaceObjects::default()
        }
    }

    fn system(ready: i32) -> NamespaceObjects {
        NamespaceObjects {
            namespace: "kube-system".to_owned(),
            deployments: vec![from::<Deployment>(json!({
                "metadata": {"name": "traefik", "namespace": "kube-system",
                    "labels": {"app.kubernetes.io/name": "traefik"}},
                "spec": {"replicas": 1, "selector": {}, "template": {}},
                "status": {"replicas": 1, "readyReplicas": ready}
            }))],
            ..NamespaceObjects::default()
        }
    }

    fn cluster(ready: i32) -> MemoryCluster {
        let class: DynamicObject = from(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "IngressClass",
            "metadata": {"name": "traefik"},
            "spec": {"controller": "traefik.io/ingress-controller"}
        }));
        MemoryCluster::new(State {
            namespaces: vec![from::<Namespace>(json!({"metadata": {"name": "shop",
                "labels": {"zeabur.com/project": "true"}}}))],
            objects: BTreeMap::from([
                ("shop".to_owned(), shop()),
                ("kube-system".to_owned(), system(ready)),
            ]),
            replica_sets: BTreeMap::from([(
                "shop".to_owned(),
                vec![replica_set("web", "web-5d8f")],
            )]),
            dynamic: vec![class],
            ..State::default()
        })
    }

    fn app(cluster: &MemoryCluster, dns: &[(&str, &str)]) -> Router {
        let answers = dns
            .iter()
            .map(|(name, address)| ((*name).to_owned(), vec![(*address).to_owned()]))
            .collect();
        TestApi::new(cluster).with_dns(answers).router()
    }

    fn hops(route: &Value) -> Vec<(String, String)> {
        route["hops"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| {
                (
                    h["step"].as_str().unwrap().to_owned(),
                    h["status"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[tokio::test]
    async fn a_wrong_target_port_is_found_on_every_way_and_its_plan_fixes_it() {
        let cluster = cluster(1);
        let app = app(&cluster, &[("shop.example.test", "203.0.113.10")]);
        let (status, trace) = send(&app, "GET", TRACE, None).await;
        assert_eq!(status, StatusCode::OK, "{trace}");
        assert_eq!(trace["id"], "projects/shop/services/deployment/web/trace");

        let domain = &trace["routes"][0];
        assert_eq!(domain["kind"], "domain");
        assert_eq!(domain["address"], "shop.example.test");
        assert_eq!(domain["status"], "failed");
        assert_eq!(
            hops(domain),
            pairs(&[
                ("dns", "ok"),
                ("address", "ok"),
                ("controller", "ok"),
                ("certificate", "unknown"),
                ("route", "ok"),
                ("service", "ok"),
                ("targetPort", "failed"),
                ("ready", "ok"),
            ])
        );
        let target = &domain["hops"][6];
        assert_eq!(target["expected"], "8080");
        assert_eq!(target["saw"], "http");

        let private = &trace["routes"][1];
        assert_eq!(private["kind"], "private");
        assert_eq!(private["address"], "web.shop.svc.cluster.local");
        assert_eq!(
            hops(private),
            pairs(&[("service", "ok"), ("targetPort", "failed"), ("ready", "ok")])
        );

        // One mistake is told once, by the service, on however many addresses it shows.
        assert_eq!(trace["diagnoses"], json!([]), "{trace}");
        let (_, project) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        let told = project["services"][0]["diagnoses"].as_array().unwrap();
        assert_eq!(told.len(), 1, "{project}");
        assert_eq!(
            told[0]["cause"]["key"],
            "diagnosis.unreachable.cause.targetPort"
        );

        let fix = &domain["fix"];
        assert_eq!(fix["changes"][0]["op"], "edit");
        let (status, planned) = send(&app, "POST", "/api/v1/projects/shop/plan", Some(fix)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let after = &planned["objects"][0]["after"];
        assert_eq!(after["spec"]["ports"][0]["targetPort"], 8080, "{planned}");
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&fix["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let (_, again) = send(&app, "GET", TRACE, None).await;
        assert_eq!(again["routes"][0]["status"], "unknown", "{again}");
        assert_eq!(again["diagnoses"], json!([]));
    }

    #[tokio::test]
    async fn a_target_port_the_containers_do_not_declare_is_unknown_and_nothing_is_offered() {
        let cluster = cluster(1);
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.services[0].spec = Some(from(
                json!({"selector": {"app": "web"}, "ports": [{"port": 80, "targetPort": 3000}]}),
            ));
        });
        let app = app(&cluster, &[]);
        let (status, trace) = send(&app, "GET", TRACE, None).await;
        assert_eq!(status, StatusCode::OK, "{trace}");
        let private = &trace["routes"][1];
        assert_eq!(
            hops(private),
            pairs(&[
                ("service", "ok"),
                ("targetPort", "unknown"),
                ("ready", "ok")
            ])
        );
        assert_eq!(private["hops"][1]["saw"], "3000");
        assert_eq!(private["fix"], Value::Null, "{private}");
        let (_, project) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(project["services"][0]["diagnoses"], json!([]), "{project}");
    }

    #[tokio::test]
    async fn a_target_port_is_offered_only_from_the_ports_of_its_protocol() {
        for (ports, offered) in [
            (
                json!([{"name": "http", "containerPort": 5353, "protocol": "UDP"}]),
                None,
            ),
            (
                json!([{"name": "http", "containerPort": 5353, "protocol": "UDP"},
                    {"name": "web", "containerPort": 8080}]),
                Some(8080),
            ),
        ] {
            let cluster = cluster(1);
            cluster.update(|s| {
                let shop = s.objects.get_mut("shop").unwrap();
                let spec = shop.deployments[0].spec.as_mut().unwrap();
                spec.template.spec.as_mut().unwrap().containers[0].ports = Some(from(ports));
                shop.services[0].spec = Some(from(json!({"selector": {"app": "web"}, "ports": [
                    {"name": "http", "port": 80, "targetPort": "http"},
                    {"name": "dns", "port": 53, "targetPort": "http", "protocol": "UDP"}]})));
            });
            let app = app(&cluster, &[]);
            let (_, trace) = send(&app, "GET", TRACE, None).await;
            let private = &trace["routes"][1];
            assert_eq!(private["status"], "failed", "{trace}");
            let written = private["fix"]["changes"][0]["yaml"].as_str().map(|yaml| {
                let service: Value = serde_json::from_str(yaml).unwrap();
                service["spec"]["ports"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|port| port["targetPort"].clone())
                    .collect::<Vec<_>>()
            });
            assert_eq!(
                written,
                offered.map(|port: i32| vec![json!(port), json!("http")]),
                "{trace}"
            );
        }
    }

    #[tokio::test]
    async fn a_domain_that_does_not_resolve_here_is_unknown_and_a_controller_that_is_down_fails() {
        let cluster = cluster(0);
        let app = app(&cluster, &[]);
        let (status, trace) = send(&app, "GET", TRACE, None).await;
        assert_eq!(status, StatusCode::OK, "{trace}");
        let domain = &trace["routes"][0];
        assert_eq!(domain["hops"][0]["status"], "unknown");
        assert_eq!(domain["hops"][2]["status"], "failed");
        assert_eq!(domain["hops"][2]["saw"], "0/1");
        let problem = &domain["problem"];
        assert_eq!(
            problem["cause"]["key"],
            "diagnosis.unreachable.cause.controllerDown"
        );
        assert_eq!(problem["fault"]["layer"], "component");
        assert_eq!(domain["state"], "noRecord");
        assert_eq!(domain["health"], "fail");
        // The domain has it, so nothing else does.
        assert_eq!(trace["diagnoses"], json!([]));
    }

    #[tokio::test]
    async fn a_refused_list_leaves_its_hop_unknown_and_is_named() {
        let cluster = cluster(1);
        cluster.update(|s| {
            s.forbidden_resources.insert("deployments.apps".to_owned());
        });
        let app = app(&cluster, &[("shop.example.test", "198.51.100.7")]);
        let (status, trace) = send(&app, "GET", TRACE, None).await;
        assert_eq!(status, StatusCode::OK, "{trace}");
        let domain = &trace["routes"][0];
        assert_eq!(domain["hops"][1]["status"], "unknown");
        assert_eq!(
            domain["hops"][1]["message"]["key"],
            "trace.address.elsewhere"
        );
        assert_eq!(domain["hops"][2]["status"], "unknown");
        assert_eq!(trace["errors"][0]["details"]["kind"], "deployments");
    }

    #[tokio::test]
    async fn a_domain_names_its_dns_target_and_what_its_certificate_waits_for() {
        let cluster = cluster(1);
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "cert-manager.io",
                "v1",
                "certificates",
                "Certificate",
                true,
            ));
            s.served.push(ServedResource::readable(
                "acme.cert-manager.io",
                "v1",
                "challenges",
                "Challenge",
                true,
            ));
            s.dynamic.push(from(json!({
                "apiVersion": "cert-manager.io/v1", "kind": "Certificate",
                "metadata": {"name": "web-tls", "namespace": "shop"},
                "spec": {"secretName": "web-tls", "dnsNames": ["shop.example.test"]},
                "status": {"conditions": [
                    {"type": "Ready", "status": "False", "reason": "DoesNotExist"},
                    {"type": "Issuing", "status": "True", "reason": "DoesNotExist"}]}
            })));
            s.dynamic.push(from(json!({
                "apiVersion": "acme.cert-manager.io/v1", "kind": "Challenge",
                "metadata": {"name": "web-tls-1-2-3", "namespace": "shop"},
                "spec": {"dnsName": "shop.example.test", "type": "HTTP-01"},
                "status": {"state": "pending",
                    "reason": "Waiting for HTTP-01 challenge propagation: connection refused"}
            })));
        });
        let app = app(&cluster, &[("shop.example.test", "198.51.100.7")]);
        let (status, trace) = send(&app, "GET", TRACE, None).await;
        assert_eq!(status, StatusCode::OK, "{trace}");
        assert_eq!(
            trace["ingressRecords"],
            json!([{"type": "A", "value": "203.0.113.10"}])
        );
        let domain = &trace["routes"][0]["domain"];
        assert_eq!(
            domain["records"],
            json!([{"type": "A", "value": "203.0.113.10"}]),
            "{trace}"
        );
        assert_eq!(domain["dns"], "elsewhere");
        assert_eq!(domain["resolved"], json!(["198.51.100.7"]));
        assert_eq!(domain["certificate"]["health"], "progress");
        assert_eq!(domain["certificate"]["name"], "web-tls");
        assert_eq!(
            domain["certificate"]["message"],
            "Waiting for HTTP-01 challenge propagation: connection refused"
        );
        assert!(trace["routes"][1].get("domain").is_none());
    }

    #[tokio::test]
    async fn a_trace_is_sent_once_read_and_a_missing_service_is_not() {
        let cluster = cluster(1);
        let (used, seen) = recorder();
        let app = TestApi::new(&cluster).with_used(used).router();
        let (status, _) = send(
            &app,
            "GET",
            "/api/v1/projects/shop/services/deployment/gone/trace",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(taken(&seen), Vec::<Feature>::new());
        let (status, body) = send(&app, "GET", TRACE, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(taken(&seen), [Feature::TraceViewed]);
    }
}
