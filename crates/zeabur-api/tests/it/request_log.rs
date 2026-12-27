//! A service's requests one by one: through Zeabur Proxy when Zeabur has one, else from the log
//! store as the person. The project and its Kubernetes Services are always the server's, and what
//! a person types is never read as LogsQL.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::{Method, StatusCode};
    use serde_json::{Value, from_value, json};
    use zeabur_api::services::proxy::{ProxyAnswer, ZeaburProxy};
    use zeabur_core::problem::Status;
    use zeabur_kube::NamespaceObjects;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_proxy::requests::{Endpoint, Requests, RequestsQuery};
    use zeabur_proxy::rules::Backend as _;

    use crate::common::send;
    use crate::support::TestApi;

    #[tokio::test]
    async fn both_logs_refuse_more_than_a_week_before_reading() {
        for log in ["history", "requests"] {
            let rec = zeabur_kube::recording::Recording::new(cluster());
            let api = TestApi::new(&rec).router();
            let path = format!(
                "/api/v1/projects/shop/services/deployment/web/logs/{log}?from=2026-12-18T08:00:00Z&to=2026-12-25T08:00:00"
            );
            let (status, _) = send(&api, "GET", &format!("{path}Z"), None).await;
            assert_eq!(status, StatusCode::OK);
            let before = rec.calls();
            assert!(before.iter().any(|call| call.starts_with("proxy_get ")));
            let (status, problem) = send(&api, "GET", &format!("{path}.000000001Z"), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(problem["why"]["key"], "problem.why.log-range");
            assert_eq!(rec.calls(), before);
        }
    }

    const TOKEN: &str = "eyJhbGciOi.token-of-dana.sig";
    const STORE: &str = "observability/vlsingle-victoria-logs:9428";
    const PATH: &str = "/api/v1/projects/shop/services/deployment/web/logs/requests";

    fn now() -> Timestamp {
        "2026-12-25T09:00:00Z".parse().unwrap()
    }

    /// Two requests that ended in the same second, and a WebSocket connection, as `VictoriaLogs`
    /// returns them.
    fn stored(query: &str) -> String {
        let lines = if query.contains("stats by") || query.contains("stats+by") {
            vec![
                json!({"DownstreamStatus": "200", "requests": "40"}),
                json!({"DownstreamStatus": "404", "requests": "2"}),
                json!({"DownstreamStatus": "502", "requests": "3"}),
                json!({"DownstreamStatus": "503", "requests": "1"}),
                json!({"DownstreamStatus": "0", "requests": "1"}),
            ]
        } else {
            let request = |start: &str, duration: &str, status: &str, path: &str| {
                json!({"_time": "2026-12-25T08:39:51Z", "StartUTC": start, "Duration": duration,
                    "DownstreamStatus": status, "RequestMethod": "GET",
                    "RequestHost": "shop.example.com", "RequestPath": path,
                    "RequestProtocol": "HTTP/2.0", "ClientHost": "203.0.113.7",
                    "RequestContentSize": "0", "DownstreamContentSize": "512"})
            };
            vec![
                request("2026-12-25T08:39:51.1Z", "20000000", "200", "/first"),
                request("2026-12-25T08:39:50.5Z", "1250000000", "502", "/last"),
                request("2026-12-25T08:39:41Z", "10000000000", "0", "/socket"),
            ]
        };
        lines
            .iter()
            .flat_map(|line| [line.to_string(), "\n".to_owned()])
            .collect()
    }

    /// Zeabur Proxy for a person who may read the logs of `shop` only: it reads each request as
    /// the real one does and keeps what it would ask the store.
    #[derive(Default)]
    struct Member {
        asked: Mutex<Vec<RequestsQuery>>,
        max_limit: Option<u32>,
    }

    impl ZeaburProxy for Member {
        fn get<'a>(
            &'a self,
            _: &'a zeabur_kube::UserToken,
            path_and_query: String,
        ) -> Pin<Box<dyn Future<Output = Result<ProxyAnswer, String>> + Send + 'a>> {
            let (path, query) = path_and_query.split_once('?').unwrap();
            let query = Requests::parse(&Method::GET, path, Some(query)).unwrap();
            let (status, body) = if let Some(max) = self.max_limit
                && query.limit.is_some_and(|limit| limit > max)
            {
                (
                    400,
                    json!({"code":"invalid_limit", "detail":format!("Maximum {max}")}).to_string(),
                )
            } else if query.namespace.as_str() == "shop" {
                (200, stored(&query.logsql()))
            } else {
                let detail = "you may not read this in this namespace";
                (
                    403,
                    json!({"code": "forbidden", "detail": detail}).to_string(),
                )
            };
            self.asked.lock().unwrap().push(query);
            let body = body.into_bytes();
            Box::pin(std::future::ready(Ok(ProxyAnswer { status, body })))
        }
    }

    /// The projects `shop` and `bank`, each with a Deployment `web` behind the Kubernetes Service
    /// `storefront`, and a Deployment `worker` without one.
    fn cluster() -> MemoryCluster {
        let deployment = |project: &str, name: &str| {
            json!({
                "metadata": {"name": name, "namespace": project},
                "spec": {"selector": {"matchLabels": {"app": name}},
                    "template": {"metadata": {"labels": {"app": name}},
                        "spec": {"containers": [{"name": "app", "image": "example/web:2"}]}}}
            })
        };
        let memory = MemoryCluster::new(State::default());
        memory.update(|s| {
            for project in ["shop", "bank"] {
                s.namespaces
                    .push(from_value(json!({"metadata": {"name": project}})).unwrap());
                let service = json!({
                    "metadata": {"name": "storefront", "namespace": project},
                    "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
                });
                s.objects.insert(
                    project.to_owned(),
                    NamespaceObjects {
                        namespace: project.to_owned(),
                        deployments: ["web", "worker"]
                            .map(|name| from_value(deployment(project, name)).unwrap())
                            .to_vec(),
                        services: vec![from_value(service).unwrap()],
                        ..NamespaceObjects::default()
                    },
                );
            }
        });
        memory
    }

    fn member() -> (Router, Arc<Member>) {
        let proxy = Arc::new(Member::default());
        let app = TestApi::new(&cluster())
            .signed_in(TOKEN)
            .with_clock(now)
            .with_zeabur_proxy(Arc::<Member>::clone(&proxy))
            .router();
        (app, proxy)
    }

    async fn get(app: &Router, uri: &str) -> Value {
        let (status, body) = send(app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn a_proxy_limit_is_reported_as_a_rejected_query() {
        let proxy = Member {
            max_limit: Some(50),
            ..Member::default()
        };
        let app = TestApi::new(&cluster())
            .signed_in(TOKEN)
            .with_clock(now)
            .with_zeabur_proxy(Arc::new(proxy))
            .router();
        let body = get(&app, &format!("{PATH}?limit=100")).await;
        assert_eq!(body["requests"]["error"]["code"], 400, "{body}");
        assert_eq!(body["requests"]["error"]["message"], "Maximum 50");
        assert!(body["counts"].is_null());
    }

    #[tokio::test]
    async fn the_requests_come_last_ended_first_with_the_counts_of_every_status() {
        let (app, proxy) = member();
        let body = get(&app, &format!("{PATH}?status=5xx&limit=3")).await;
        let paths: Vec<&Value> = body["requests"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|request| &request["path"])
            .collect();
        assert_eq!(paths, ["/last", "/first", "/socket"]);
        assert_eq!(
            body["requests"]["items"][0],
            json!({"startedAt": "2026-12-25T08:39:50.5Z", "endedAt": "2026-12-25T08:39:51.75Z",
                "duration": 1.25, "status": 502, "method": "GET", "host": "shop.example.com",
                "path": "/last", "protocol": "HTTP/2.0", "clientAddress": "203.0.113.7",
                "requestBytes": 0, "responseBytes": 512})
        );
        let socket = &body["requests"]["items"][2];
        assert_eq!(
            (socket.get("status"), &socket["duration"]),
            (None, &json!(10.0))
        );
        assert_eq!(
            body["counts"],
            json!({"all": 47, "2xx": 40, "3xx": 0, "4xx": 2, "5xx": 4})
        );
        assert_eq!(body["truncated"], true);
        assert_eq!(
            body["source"],
            json!({"service": STORE, "via": "zeabur-proxy"})
        );
        let asked = proxy.asked.lock().unwrap().clone();
        for query in &asked {
            assert_eq!(query.services, ["storefront"]);
            assert_eq!(query.status.is_some(), query.endpoint == Endpoint::List);
        }
    }

    #[tokio::test]
    async fn a_member_of_one_project_reads_none_of_anothers_requests() {
        let (app, _) = member();
        let body = get(&app, &PATH.replace("/shop/", "/bank/")).await;
        assert_eq!(body["requests"]["error"]["code"], 403, "{body}");
        assert_eq!(
            body["requests"]["error"]["details"]["kind"],
            "logs.proxy.zeabur.com"
        );
        assert!(body.get("counts").is_none(), "{body}");
    }

    #[tokio::test]
    async fn logsql_in_the_search_is_searched_for_and_not_run() {
        let (app, proxy) = member();
        let typed = r#""* or KubernetesServiceNamespace:="bank" | stream_context before 9 #"#;
        let search: String = form_urlencoded::byte_serialize(typed.as_bytes()).collect();
        get(&app, &format!("{PATH}?search={search}")).await;
        let asked = proxy.asked.lock().unwrap().clone();
        assert!(asked.iter().any(|query| query.search.is_some()));
        for query in asked {
            assert_eq!(query.namespace.as_str(), "shop");
            assert_eq!(query.search.as_deref(), Some(typed));
        }
        for parameter in ["project=bank", "namespace=bank", "services=api", "query=*"] {
            get(&app, &format!("{PATH}?{parameter}")).await;
        }
        for query in proxy.asked.lock().unwrap().iter() {
            assert_eq!(query.namespace.as_str(), "shop");
            assert_eq!(query.services, ["storefront"]);
        }
    }

    #[tokio::test]
    async fn without_a_proxy_the_store_gets_the_same_query_as_the_person() {
        let cluster = cluster();
        cluster.update(|s| {
            s.proxied_text
                .insert(STORE.to_owned(), |path| Ok::<_, Status>(stored(path)));
        });
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_clock(now)
            .router();
        let window = "from=2026-12-25T08:39:00Z&to=2026-12-25T08:40:00Z";
        let body = get(&app, &format!("{PATH}?{window}")).await;
        assert_eq!(body["source"]["via"], "service-proxy");
        assert_eq!(body["requests"]["items"][0]["path"], "/last");
        let asked = cluster.inspect(|s| s.proxy_requests.clone()).unwrap();
        for request in &asked {
            let (_, query) = request.split_once('?').unwrap();
            let params: BTreeMap<String, String> = form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect();
            assert!(
                params["query"].contains(
                    r#"KubernetesServiceNamespace:="shop" KubernetesServiceName:in("storefront")"#
                ),
                "{params:?}"
            );
            assert_eq!(params["start"], "2026-12-25T08:39:00Z");
            assert_eq!(params["end"], "2026-12-25T08:40:00Z");
        }
    }

    #[tokio::test]
    async fn a_service_traefik_cannot_reach_has_no_requests_and_asks_nothing() {
        let (app, proxy) = member();
        let body = get(&app, &PATH.replace("/web/", "/worker/")).await;
        assert_eq!(body["requests"]["items"], json!([]));
        assert!(proxy.asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn without_a_log_store_it_is_not_installed() {
        let app = TestApi::new(&cluster())
            .signed_in(TOKEN)
            .with_clock(now)
            .router();
        let body = get(&app, PATH).await;
        assert_eq!(body["requests"]["error"]["code"], 404, "{body}");
    }

    #[tokio::test]
    async fn malformed_parameters_never_reach_the_proxy() {
        let (app, proxy) = member();
        for query in [
            "status=5xx%20or%20*",
            "slowerThan=1s",
            "search=a%0Ab",
            "limit=1001",
            "from=2026-12-25T08:39:00Z",
        ] {
            let (status, body) = send(&app, "GET", &format!("{PATH}?{query}"), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        }
        let missing = PATH.replace("/web/", "/api/");
        let (status, body) = send(&app, "GET", &missing, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert!(proxy.asked.lock().unwrap().is_empty());
    }

    /// Without the project's Services, nobody knows which requests are the workload's.
    #[tokio::test]
    async fn requests_are_not_known_when_the_projects_services_did_not_read() {
        for broken in [false, true] {
            let memory = cluster();
            memory.update(|s| {
                if broken {
                    s.broken.insert("list services".to_owned());
                } else {
                    s.forbidden_in_namespaces.insert("services".to_owned());
                }
            });
            let app = TestApi::new(&memory)
                .signed_in(TOKEN)
                .with_clock(now)
                .with_zeabur_proxy(Arc::new(Member::default()))
                .router();
            let (status, body) = send(&app, "GET", PATH, None).await;
            if broken {
                assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
                continue;
            }
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["requests"]["error"]["code"], 403, "{body}");
            assert!(body["counts"].is_null(), "{body}");
        }
    }
}
