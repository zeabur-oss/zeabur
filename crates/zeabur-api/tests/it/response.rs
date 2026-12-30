//! `GET /projects/{p}/services/{kind}/{name}/response` against an in-memory cluster: which address
//! is asked, where the server may connect, and what of the answer is given back.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::SocketAddr;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::http::{StatusCode, Uri};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use zeabur_api::services::response::Sites;
    use zeabur_http::{Answered, Proxies, Reach, Resolver, Unanswered};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};

    use crate::common::send;
    use crate::support::TestApi;

    const RESPONSE: &str = "/api/v1/projects/shop/services/deployment/web/response";

    fn from<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    /// Project `shop` with `web`, `api` and a Service of the same name for each.
    fn cluster(routes: impl FnOnce(&mut NamespaceObjects)) -> MemoryCluster {
        let workload = |name: &str| {
            from(json!({
                "metadata": {"name": name, "namespace": "shop", "uid": name},
                "spec": {"selector": {"matchLabels": {"app": name}},
                    "template": {"metadata": {"labels": {"app": name}},
                        "spec": {"containers": [{"name": name, "image": "example:1"}]}}}
            }))
        };
        let service = |name: &str| {
            from(json!({"metadata": {"name": name, "namespace": "shop"},
                "spec": {"selector": {"app": name}, "ports": [{"port": 80}]}}))
        };
        let mut objects = NamespaceObjects {
            namespace: "shop".to_owned(),
            deployments: vec![workload("web"), workload("api")],
            services: vec![service("web"), service("api")],
            ..NamespaceObjects::default()
        };
        routes(&mut objects);
        MemoryCluster::new(State {
            namespaces: vec![from(json!({"metadata": {"name": "shop",
                "labels": {"zeabur.com/project": "true"}}}))],
            objects: BTreeMap::from([("shop".to_owned(), objects)]),
            served: vec![ServedResource::readable(
                "gateway.networking.k8s.io",
                "v1",
                "gateways",
                "Gateway",
                true,
            )],
            ..State::default()
        })
    }

    /// Ingress `name`: each of `rules` is a host, a path, its type and a Service.
    fn ingress(name: &str, rules: &[(&str, &str, &str, &str)], tls: &[&str]) -> Value {
        let rules: Vec<Value> = rules
            .iter()
            .map(|(host, path, kind, service)| {
                json!({"host": host, "http": {"paths": [{"path": path, "pathType": kind,
                    "backend": {"service": {"name": service, "port": {"number": 80}}}}]}})
            })
            .collect();
        json!({"metadata": {"name": name, "namespace": "shop"},
            "spec": {"rules": rules, "tls": [{"hosts": tls, "secretName": "tls"}]}})
    }

    fn on_registry_test() -> Value {
        ingress(
            "web",
            &[("registry.test", "/", "Prefix", "web")],
            &["registry.test"],
        )
    }

    /// Answers each ask with `answer`, and keeps what was asked.
    struct Stub {
        answer: Result<Answered, Unanswered>,
        asked: Mutex<Vec<(String, Vec<String>)>>,
    }

    impl Stub {
        fn new(answer: Result<Answered, Unanswered>) -> Arc<Self> {
            Arc::new(Self {
                answer,
                asked: Mutex::default(),
            })
        }
    }

    impl Sites for Stub {
        fn ask(
            &self,
            uri: Uri,
            served: Vec<String>,
        ) -> Pin<Box<dyn Future<Output = Result<Answered, Unanswered>> + Send + '_>> {
            self.asked.lock().unwrap().push((uri.to_string(), served));
            Box::pin(std::future::ready(self.answer))
        }
    }

    const ANSWERED: Result<Answered, Unanswered> = Ok(Answered {
        status: 200,
        after: Duration::from_millis(250),
    });

    async fn get(cluster: &MemoryCluster, sites: Arc<dyn Sites>) -> (StatusCode, Value) {
        let app = TestApi::new(cluster).with_sites(sites).router();
        send(&app, "GET", RESPONSE, None).await
    }

    /// The URL that is asked for `web` with these Ingresses.
    async fn url(ingresses: Vec<Value>) -> Option<String> {
        let cluster = cluster(|o| o.ingresses = ingresses.into_iter().map(from).collect());
        let (_, body) = get(&cluster, Stub::new(ANSWERED)).await;
        body["url"].as_str().map(str::to_owned)
    }

    #[tokio::test]
    async fn the_first_host_that_is_no_wildcard_and_no_redirect_is_asked() {
        let mut routed = ingress(
            "web",
            &[
                ("*.example.test", "/", "Prefix", "web"),
                ("www.example.test", "/", "Prefix", "web"),
                ("api.example.test", "/", "Prefix", "api"),
                ("example.test", "/", "Prefix", "web"),
                ("later.example.test", "/", "Prefix", "web"),
            ],
            &["example.test"],
        );
        routed["metadata"]["annotations"] = json!({
            "traefik.ingress.kubernetes.io/router.middlewares":
                "shop-web-redirect-www-example-test@kubernetescrd"});
        assert_eq!(
            url(vec![routed]).await.as_deref(),
            Some("https://example.test/")
        );
    }

    #[tokio::test]
    async fn the_path_is_the_root_where_the_service_has_it_and_else_its_first_path() {
        let host = "example.test";
        for (rules, expected) in [
            (
                vec![
                    (host, "/api", "Prefix", "web"),
                    (host, "/", "Prefix", "web"),
                ],
                "http://example.test/",
            ),
            (
                vec![
                    (host, "/", "Prefix", "api"),
                    (host, "/shop", "Prefix", "web"),
                ],
                "http://example.test/shop",
            ),
            (
                vec![
                    (host, "/", "Exact", "api"),
                    (host, "/", "Prefix", "web"),
                    (host, "/docs", "Prefix", "web"),
                ],
                "http://example.test/docs",
            ),
            (
                vec![
                    (host, "/api", "Exact", "api"),
                    (host, "/api", "Prefix", "web"),
                    (host, "/docs/", "Prefix", "web"),
                ],
                "http://example.test/docs/",
            ),
        ] {
            let found = url(vec![ingress("web", &rules, &[])]).await;
            assert_eq!(found.as_deref(), Some(expected), "{rules:?}");
        }
    }

    #[tokio::test]
    async fn the_root_of_a_host_counts_with_the_other_routes_of_the_project() {
        let ours = ingress("web", &[("example.test", "/shop", "Prefix", "web")], &[]);
        let theirs = ingress("api", &[("example.test", "/", "Prefix", "api")], &[]);
        assert_eq!(
            url(vec![ours, theirs]).await.as_deref(),
            Some("http://example.test/shop")
        );
    }

    #[tokio::test]
    async fn a_path_that_another_service_has_too_is_not_asked() {
        for (ours, theirs) in [
            ("Prefix", "Exact"),
            ("Exact", "Prefix"),
            ("Prefix", "Prefix"),
        ] {
            let ours = ingress("web", &[("example.test", "/api", ours, "web")], &[]);
            let theirs = ingress("api", &[("example.test", "/api/", theirs, "api")], &[]);
            assert_eq!(url(vec![ours, theirs]).await, None);
        }
    }

    /// The URL that is asked for `web` with an `HTTPRoute` of these rules.
    async fn url_of_rules(rules: Value) -> Option<String> {
        let mut route = http_route("True");
        route["spec"]["rules"] = rules;
        let route = zeabur_model::http_route::HttpRoute::from_value(route).unwrap();
        let cluster = cluster(|o| o.http_routes = vec![route]);
        let (_, body) = get(&cluster, Stub::new(ANSWERED)).await;
        body["url"].as_str().map(str::to_owned)
    }

    /// The request has no header, query or other method, and Zeabur does not know what a pattern
    /// matches.
    #[tokio::test]
    async fn an_http_route_is_asked_only_for_a_path_that_every_request_reaches() {
        let to = |service: &str, matched: Value| json!({"matches": [matched], "backendRefs": [{"name": service, "port": 80}]});
        let path = |kind: &str, value: &str| json!({"path": {"type": kind, "value": value}});
        let header = json!([{"name": "env", "value": "canary"}]);
        let root = "https://registry.test/";
        for asks_for in [
            json!({"headers": header}),
            json!({"queryParams": header}),
            json!({"method": "POST"}),
        ] {
            for other in ["api", "web"] {
                let rules = json!([to("web", asks_for.clone()), to(other, json!({}))]);
                assert_eq!(url_of_rules(rules).await, None, "{asks_for} {other}");
            }
        }
        let pattern = path("RegularExpression", "/.*");
        for (rules, expected) in [
            (json!([to("web", json!({}))]), Some(root)),
            (json!([to("web", pattern.clone())]), None),
            (json!([to("web", json!({})), to("api", pattern)]), None),
            (
                json!([
                    to("web", path("PathPrefix", "/")),
                    to("api", path("PathPrefix", "/api"))
                ]),
                Some(root),
            ),
            (
                json!([{"backendRefs": [{"name": "web", "port": 80}, {"name": "api", "port": 80}]}]),
                None,
            ),
            (
                json!([{"backendRefs": [{"name": "web", "port": 80}, {"name": "web", "namespace": "shared", "port": 80}]}]),
                None,
            ),
            (
                json!([{"backendRefs": [{"name": "web", "port": 80}, {"name": "web", "group": "example.test", "kind": "Bucket"}]}]),
                None,
            ),
            (
                json!([{"backendRefs": [{"name": "web", "port": 80, "weight": 5}, {"name": "api", "port": 80, "weight": 0}]}]),
                Some(root),
            ),
            (
                json!([{"backendRefs": [{"name": "web", "port": 80}, {"name": "web", "namespace": "shop", "port": 8080}]}]),
                Some(root),
            ),
        ] {
            assert_eq!(
                url_of_rules(rules.clone()).await.as_deref(),
                expected,
                "{rules}"
            );
        }
    }

    #[tokio::test]
    async fn https_is_asked_where_the_ingress_has_tls_for_the_host() {
        for (host, expected) in [
            ("a.example.test", "https://a.example.test/"),
            ("a.b.example.test", "http://a.b.example.test/"),
        ] {
            let rules = [(host, "/", "Prefix", "web")];
            assert_eq!(
                url(vec![ingress("web", &rules, &["*.example.test"])])
                    .await
                    .as_deref(),
                Some(expected)
            );
        }
    }

    #[tokio::test]
    async fn each_reason_for_no_answer_has_its_word() {
        let cluster = cluster(|o| o.ingresses = vec![from(on_registry_test())]);
        for (why, failed) in [
            (Unanswered::Unresolved, json!("unresolved")),
            (Unanswered::Timeout, json!("timeout")),
            (Unanswered::Refused, json!("refused")),
            (Unanswered::Certificate, json!("certificate")),
            (Unanswered::Other, json!("other")),
        ] {
            let (status, body) = get(&cluster, Stub::new(Err(why))).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(
                body,
                json!({"id": "projects/shop/services/deployment/web/response",
                    "url": "https://registry.test/", "failed": failed})
            );
        }
    }

    #[tokio::test]
    async fn a_service_without_a_public_address_is_not_asked() {
        let nowhere = cluster(|_| ());
        let stub = Stub::new(ANSWERED);
        let (status, body) = get(&nowhere, Arc::<Stub>::clone(&stub)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(*stub.asked.lock().unwrap(), []);
    }

    #[tokio::test]
    async fn routes_that_were_not_read_are_not_no_routes() {
        let cluster = cluster(|o| o.ingresses = vec![from(on_registry_test())]);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("ingresses.networking.k8s.io".to_owned());
        });
        let (status, body) = get(&cluster, Stub::new(ANSWERED)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }

    /// The server's client, for a site whose name has `address`; what the proxy was asked.
    ///
    /// The proxy connects each tunnel to `site`, so nothing leaves the machine.
    async fn through_a_proxy(
        address: &'static str,
        site: SocketAddr,
    ) -> (Arc<dyn Sites>, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    head.push(client.read_u8().await.unwrap());
                }
                let line = String::from_utf8(head).unwrap();
                let authority = line.split(' ').nth(1).unwrap().to_owned();
                log.lock().unwrap().push(authority);
                client.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
                let mut site = tokio::net::TcpStream::connect(site).await.unwrap();
                let _closed = tokio::io::copy_bidirectional(&mut client, &mut site).await;
            }
        });
        (Arc::new(behind(&proxy, address)), asked)
    }

    /// The server's client behind `proxy`, for a site whose name has `address`.
    fn behind(proxy: &str, address: &'static str) -> zeabur_http::Sites {
        let ca = zeabur_test_support::tls::ca_a().as_bytes();
        let resolve: Resolver = Arc::new(move |_host, port| {
            Box::pin(async move { Ok(vec![SocketAddr::new(address.parse().unwrap(), port)]) })
        });
        zeabur_http::Sites::resolving(
            Reach::Public(Arc::default()),
            &zeabur_http::tls(Some(ca)).unwrap(),
            Proxies::all(proxy, ""),
            resolve,
        )
    }

    #[tokio::test]
    async fn only_the_status_and_the_time_of_an_answer_are_given_back() {
        let site = zeabur_test_support::tls::serve_answering(|_target| {
            "HTTP/1.1 302 A-reason-of-its-own\r\nlocation: https://elsewhere.test/secret\r\n\
             set-cookie: session=secret\r\ncontent-length: 6\r\nconnection: close\r\n\r\nsecret"
                .to_owned()
        })
        .await;
        let cluster = cluster(|o| o.ingresses = vec![from(on_registry_test())]);
        let (sites, _) = through_a_proxy("203.0.113.7", site).await;
        let (status, mut body) = get(&cluster, sites).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let seconds = body["seconds"].take();
        assert!(seconds.as_f64().is_some_and(|s| s > 0.0), "{seconds}");
        assert_eq!(
            body,
            json!({"id": "projects/shop/services/deployment/web/response",
                "url": "https://registry.test/", "status": 302, "seconds": null})
        );
    }

    fn unmeasured() -> Value {
        json!({"id": "projects/shop/services/deployment/web/response",
            "url": "https://registry.test/"})
    }

    #[tokio::test]
    async fn a_private_address_is_asked_only_when_the_status_of_the_ingress_has_it() {
        let site = zeabur_test_support::tls::serve().await;
        for (status, reached) in [
            (json!([{"ip": "10.0.0.5"}]), true),
            (json!([{"ip": "203.0.113.9", "hostname": "lb.test"}]), true),
            (json!([{"ip": "10.0.0.6"}]), false),
            (json!([]), false),
        ] {
            let mut ours = on_registry_test();
            ours["status"] = json!({"loadBalancer": {"ingress": status}});
            // Another route on the address does not open it for this one.
            let mut theirs = ingress("api", &[("api.test", "/", "Prefix", "api")], &[]);
            theirs["status"] = json!({"loadBalancer": {"ingress": [{"ip": "10.0.0.5"}]}});
            let cluster = cluster(|o| o.ingresses = vec![from(theirs), from(ours)]);
            let (sites, asked) = through_a_proxy("10.0.0.5", site).await;
            let (code, body) = get(&cluster, sites).await;
            assert_eq!(code, StatusCode::OK, "{body}");
            let asked = asked.lock().unwrap().clone();
            if reached {
                assert_eq!(body["status"], 200, "{status}: {body}");
                assert_eq!(asked, ["10.0.0.5:443"]);
            } else {
                assert_eq!(body, unmeasured(), "{status}");
                assert_eq!(asked, Vec::<String>::new());
            }
        }
    }

    /// The proxy is down, refuses the tunnel, or never answers.
    #[tokio::test]
    async fn a_proxy_that_fails_is_not_the_site_failing() {
        let cluster = cluster(|o| o.ingresses = vec![from(on_registry_test())]);
        let listen = || tokio::net::TcpListener::bind("127.0.0.1:0");
        let url = |l: &tokio::net::TcpListener| format!("http://{}", l.local_addr().unwrap());
        let down = url(&listen().await.unwrap());
        let refusing = listen().await.unwrap();
        let refuses = url(&refusing);
        tokio::spawn(async move {
            let (mut client, _) = refusing.accept().await.unwrap();
            let _head = client.read(&mut [0; 1024]).await.unwrap();
            client.write_all(b"HTTP/1.1 403 No\r\n\r\n").await.unwrap();
        });
        let silent = listen().await.unwrap();
        for proxy in [down, refuses, url(&silent)] {
            let sites = Arc::new(behind(&proxy, "203.0.113.7"));
            let (status, body) = get(&cluster, sites).await;
            assert_eq!((status, body), (StatusCode::OK, unmeasured()), "{proxy}");
        }
    }

    /// `HTTPRoute` `web` on Gateway `gateway/public`, which has `accepted` it or not.
    fn http_route(accepted: &str) -> Value {
        let parent = json!({"name": "public", "namespace": "gateway"});
        json!({"apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"parentRefs": [parent], "hostnames": ["registry.test"], "rules": [
                {"matches": [{"path": {"type": "RegularExpression", "value": "/a+"}}],
                 "backendRefs": [{"name": "web", "port": 80}]},
                {"backendRefs": [{"name": "web", "port": 80}]}]},
            "status": {"parents": [{"parentRef": parent, "controllerName": "example.test/c",
                "conditions": [{"type": "Accepted", "status": accepted, "reason": "R",
                    "message": "", "lastTransitionTime": "2026-10-01T00:00:00Z"}]}]}})
    }

    fn gateway(protocol: &str) -> Value {
        json!({"apiVersion": "gateway.networking.k8s.io/v1", "kind": "Gateway",
            "metadata": {"name": "public", "namespace": "gateway"},
            "spec": {"gatewayClassName": "c", "listeners": [
                {"name": "main", "port": 8443, "protocol": protocol}]},
            "status": {"addresses": [{"type": "IPAddress", "value": "10.0.0.5"}]}})
    }

    fn behind_a_gateway(accepted: &str, protocol: &str) -> MemoryCluster {
        let route = zeabur_model::http_route::HttpRoute::from_value(http_route(accepted)).unwrap();
        let cluster = cluster(|o| o.http_routes = vec![route]);
        cluster.update(|s| s.dynamic.push(from(gateway(protocol))));
        cluster
    }

    /// The person may not read the Gateway, as a project's members.
    fn behind_an_unread_gateway() -> MemoryCluster {
        let cluster = behind_a_gateway("True", "HTTPS");
        cluster.update(|s| {
            let gateways = "gateways.gateway.networking.k8s.io".to_owned();
            s.forbidden_resources.insert(gateways.clone());
            s.forbidden_in_namespaces.insert(gateways);
        });
        cluster
    }

    #[tokio::test]
    async fn a_private_address_is_asked_when_the_gateway_that_took_the_route_has_it() {
        let site = zeabur_test_support::tls::serve().await;
        let reached = behind_a_gateway("True", "HTTPS");
        let (sites, asked) = through_a_proxy("10.0.0.5", site).await;
        let (_, body) = get(&reached, sites).await;
        assert_eq!(body["status"], 200, "{body}");
        assert_eq!(*asked.lock().unwrap(), ["10.0.0.5:443"]);

        for cluster in [
            behind_a_gateway("False", "HTTPS"),
            behind_an_unread_gateway(),
        ] {
            let (sites, asked) = through_a_proxy("10.0.0.5", site).await;
            let (_, body) = get(&cluster, sites).await;
            assert_eq!(body, unmeasured());
            assert_eq!(*asked.lock().unwrap(), Vec::<String>::new());
        }
    }

    #[tokio::test]
    async fn the_listener_of_the_gateway_says_whether_it_is_https() {
        for (protocol, expected) in [
            ("HTTPS", "https://registry.test/"),
            ("HTTP", "http://registry.test/"),
        ] {
            let (_, body) = get(&behind_a_gateway("True", protocol), Stub::new(ANSWERED)).await;
            assert_eq!(body["url"], expected);
        }
    }

    /// The site may be served over HTTP only, so a refused port 443 is no fault of it.
    #[tokio::test]
    async fn no_answer_over_https_is_not_a_fault_when_the_gateway_was_not_read() {
        let cluster = behind_an_unread_gateway();
        for (why, body) in [
            (Unanswered::Refused, unmeasured()),
            (Unanswered::Timeout, unmeasured()),
        ] {
            assert_eq!(get(&cluster, Stub::new(Err(why))).await.1, body);
        }
        let (_, body) = get(&cluster, Stub::new(Err(Unanswered::Certificate))).await;
        assert_eq!(body["failed"], "certificate");
    }
}
