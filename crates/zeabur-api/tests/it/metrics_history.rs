//! A service's usage and request history through Zeabur Proxy: the person's token and the
//! project's namespace reach it, the store itself is not asked, and a refusal names the right.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use secrecy::ExposeSecret as _;
    use serde_json::{Value, from_value, json};
    use zeabur_api::services::proxy::{ProxyAnswer, ZeaburProxy};
    use zeabur_core::problem::Status;
    use zeabur_kube::NamespaceObjects;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};

    use crate::common::send;
    use crate::support::TestApi;

    const TOKEN: &str = "eyJhbGciOi.token-of-dana.sig";
    const NOW: i64 = 1_800_000_000;
    const STORE: &str = "observability/vmsingle-vm-victoria-metrics-k8s-stack:8428";

    fn now() -> Timestamp {
        Timestamp::from_second(NOW).unwrap()
    }

    /// The proxy: what it was asked, and its answer to a path.
    struct Fake {
        answer: fn(&str) -> ProxyAnswer,
        asked: Mutex<Vec<(String, String)>>,
    }

    impl ZeaburProxy for Fake {
        fn get<'a>(
            &'a self,
            token: &'a zeabur_kube::UserToken,
            path_and_query: String,
        ) -> Pin<Box<dyn Future<Output = Result<ProxyAnswer, String>> + Send + 'a>> {
            let answer = (self.answer)(&path_and_query);
            self.asked
                .lock()
                .unwrap()
                .push((token.secret().expose_secret().to_owned(), path_and_query));
            Box::pin(std::future::ready(Ok(answer)))
        }
    }

    fn params(path: &str) -> BTreeMap<String, String> {
        let (_, query) = path.split_once('?').unwrap();
        form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect()
    }

    /// One series for one pod at a quarter core (or 100 MiB) at every point asked for.
    fn matrix(path: &str) -> Value {
        let p = params(path);
        let number = |key: &str| p[key].parse::<i64>().unwrap();
        let points: Vec<Value> = (number("start")..=number("end"))
            .step_by(usize::try_from(number("step")).unwrap())
            .map(|t| json!([t, "0.25"]))
            .collect();
        let result = if p["query"].contains("kube_pod") {
            json!([])
        } else {
            json!([{"metric": {"pod": "web-7c9d8-abcde"}, "values": points}])
        };
        json!({"status": "success", "data": {"resultType": "matrix", "result": result}})
    }

    fn json_answer(status: u16, body: &Value) -> ProxyAnswer {
        ProxyAnswer {
            status,
            body: body.to_string().into_bytes(),
        }
    }

    /// Dana is a developer of `shop` only, as the proxy's access review would say.
    fn developer_of_shop(path: &str) -> ProxyAnswer {
        if params(path)["namespace"] == "shop" {
            json_answer(200, &matrix(path))
        } else {
            json_answer(
                403,
                &json!({"code": "forbidden", "detail": "you may not read this in this namespace"}),
            )
        }
    }

    fn no_metrics_backend(_: &str) -> ProxyAnswer {
        json_answer(404, &json!({"code": "unknown_backend"}))
    }

    fn store_down(_: &str) -> ProxyAnswer {
        json_answer(
            502,
            &json!({"code": "backend", "detail": "the backend did not answer"}),
        )
    }

    fn proxy_finds_no_store(_: &str) -> ProxyAnswer {
        json_answer(
            404,
            &json!({"code": "no_backend", "detail": "the backend is not installed"}),
        )
    }

    fn store_missing(_: &str) -> Result<Value, Status> {
        Err(Status::new(
            404,
            "NotFound",
            "services \"vmsingle-vm-victoria-metrics-k8s-stack\" not found",
        ))
    }

    /// The store itself refuses Dana, who may not use `services/proxy`.
    fn store_refuses(_: &str) -> Result<Value, Status> {
        Err(Status::new(
            403,
            "Forbidden",
            "User \"dana\" cannot get resource \"services/proxy\"",
        ))
    }

    fn app(answer: fn(&str) -> ProxyAnswer) -> (Router, Arc<Fake>, MemoryCluster) {
        app_at(now, answer)
    }

    fn app_at(
        clock: fn() -> Timestamp,
        answer: fn(&str) -> ProxyAnswer,
    ) -> (Router, Arc<Fake>, MemoryCluster) {
        let fake = Arc::new(Fake {
            answer,
            asked: Mutex::new(Vec::new()),
        });
        let memory = MemoryCluster::new(State::default());
        memory.update(|s| {
            s.proxied.insert(STORE.to_owned(), store_refuses);
        });
        let app = TestApi::new(&memory)
            .signed_in(TOKEN)
            .with_clock(clock)
            .with_zeabur_proxy(Arc::<Fake>::clone(&fake))
            .router();
        (app, fake, memory)
    }

    fn history(project: &str) -> String {
        format!("/api/v1/projects/{project}/services/deployment/web/metrics")
    }

    #[tokio::test]
    async fn a_developer_reads_their_projects_history_through_the_proxy() {
        let (app, fake, store) = app(developer_of_shop);
        let (status, body) = send(&app, "GET", &history("shop"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["samples"]["items"].is_array(), "{body}");
        assert_eq!(body["source"]["via"], "zeabur-proxy");
        assert_eq!(
            body["samples"]["items"][0]["metadata"]["name"],
            "web-7c9d8-abcde"
        );
        assert_eq!(body["samples"]["items"][0]["usage"]["cpu"], "250000000n");
        assert!(body.get("restarts").is_none(), "{body}");
        let asked = fake.asked.lock().unwrap().clone();
        for (token, path) in &asked {
            assert_eq!(token, TOKEN);
            let (route, _) = path.split_once('?').unwrap();
            assert_eq!(route, "/metrics/api/v1/query_range");
            assert_eq!(params(path)["namespace"], "shop");
        }
        assert!(
            asked.iter().any(
                |(_, path)| params(path)["query"].contains("container_cpu_usage_seconds_total")
            ),
            "{asked:?}"
        );
        assert_eq!(store.inspect(|s| s.proxy_requests.len()), Some(0));
    }

    #[tokio::test]
    async fn another_projects_history_is_refused_with_the_right_named() {
        let (app, _, store) = app(developer_of_shop);
        let (status, body) = send(&app, "GET", &history("bank"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["samples"]["error"]["code"], 403, "{body}");
        assert_eq!(body["source"]["via"], "zeabur-proxy");
        assert_eq!(
            body["samples"]["error"]["details"]["kind"],
            "metrics.proxy.zeabur.com"
        );
        assert_eq!(store.inspect(|s| s.proxy_requests.len()), Some(0));
    }

    #[tokio::test]
    async fn without_metrics_in_the_proxy_the_store_is_read_as_the_person() {
        let (app, _, store) = app(no_metrics_backend);
        let (status, body) = send(&app, "GET", &history("shop"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["samples"]["error"]["code"], 403, "{body}");
        assert_eq!(body["source"]["via"], "service-proxy");
        assert_eq!(
            body["samples"]["error"]["details"]["kind"],
            "services/proxy"
        );
        assert!(store.inspect(|s| s.proxy_requests.len()) > Some(0));
    }

    #[tokio::test]
    async fn when_the_proxy_cannot_reach_the_store_who_may_read_it_learns_why() {
        let (app, _, store) = app(store_down);
        let (_, body) = send(&app, "GET", &history("shop"), None).await;
        assert_eq!(body["samples"]["error"]["code"], 503, "{body}");
        assert_eq!(body["source"]["via"], "zeabur-proxy");
        assert_eq!(
            body["samples"]["error"]["message"],
            "the backend did not answer"
        );
        assert_eq!(body["errors"], json!([]));

        store.update(|s| {
            s.proxied.insert(STORE.to_owned(), store_missing);
        });
        let (_, body) = send(&app, "GET", &history("shop"), None).await;
        assert_eq!(body["samples"]["error"]["code"], 404, "{body}");
        assert_eq!(body["source"]["via"], "service-proxy");
    }

    /// Dana may not look for the store, and learns from the proxy that there is none.
    #[tokio::test]
    async fn a_developer_learns_that_there_is_no_store() {
        let (app, ..) = app(proxy_finds_no_store);
        let (_, body) = send(&app, "GET", &history("shop"), None).await;
        assert_eq!(body["samples"]["error"]["code"], 404, "{body}");
    }

    /// A project `shop` whose Deployment `web` is selected by the Service `storefront`.
    fn with_web(memory: &MemoryCluster) {
        let web = json!({
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"selector": {"matchLabels": {"app": "web"}},
                "template": {"metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{"name": "app", "image": "example/web:2"}]}}}
        });
        let service = json!({
            "metadata": {"name": "storefront", "namespace": "shop"},
            "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
        });
        memory.update(|s| {
            s.namespaces = vec![from_value(json!({"metadata": {"name": "shop"}})).unwrap()];
            s.objects = BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![from_value(web).unwrap()],
                    services: vec![from_value(service).unwrap()],
                    ..NamespaceObjects::default()
                },
            )]);
        });
    }

    fn vector(result: &Value) -> ProxyAnswer {
        json_answer(
            200,
            &json!({"status": "success", "data": {"resultType": "vector", "result": result}}),
        )
    }

    fn range(result: &Value) -> ProxyAnswer {
        json_answer(
            200,
            &json!({"status": "success", "data": {"resultType": "matrix", "result": result}}),
        )
    }

    /// Two minutes were counted: ten requests in the first, three of them failed; none in the
    /// second.
    fn two_minutes(path: &str) -> ProxyAnswer {
        let query = &params(path)["query"];
        let (first, second) = (NOW - 180, NOW - 120);
        if query.contains("timestamp(") {
            vector(&json!([{"metric": {}, "value": [NOW, second.to_string()]}]))
        } else if query.contains("service_requests_counted") {
            range(&json!([{"metric": {"namespace": "shop"},
                "values": [[first, "1"], [second, "1"]]}]))
        } else if query.contains("service_requests{") {
            range(&json!([
                {"metric": {"code": "2xx"}, "values": [[first, "7"]]},
                {"metric": {"code": "5xx"}, "values": [[first, "3"]]},
            ]))
        } else if path.contains("query_range") {
            range(&json!([
                {"metric": {"quantile": "0.5"}, "values": [[first, "0.02"]]},
                {"metric": {"quantile": "0.95"}, "values": [[first, "0.4"]]},
            ]))
        } else {
            vector(&json!([
                {"metric": {"quantile": "0.5"}, "value": [NOW, "0.03"]},
                {"metric": {"quantile": "0.95"}, "value": [NOW, "0.5"]},
            ]))
        }
    }

    const REQUESTS: &str = "/api/v1/projects/shop/services/deployment/web/requests";

    #[tokio::test]
    async fn requests_are_those_to_the_services_kubernetes_services() {
        let (app, fake, memory) = app(two_minutes);
        with_web(&memory);
        let (status, body) = send(&app, "GET", REQUESTS, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["points"]["items"],
            json!([
                {"timestamp": "2027-01-15T07:57:00Z", "requests": 10, "serverErrors": 3,
                    "latency": {"p50": 0.02, "p95": 0.4}},
                {"timestamp": "2027-01-15T07:58:00Z", "requests": 0, "serverErrors": 0,
                    "latency": {}},
            ]),
            "{body}"
        );
        assert_eq!(body["latency"], json!({"p50": 0.03, "p95": 0.5}));
        assert_eq!(body["lastCounted"], "2027-01-15T07:58:00Z");
        let asked = fake.asked.lock().unwrap().clone();
        for (token, path) in &asked {
            assert_eq!(token, TOKEN);
            assert_eq!(params(path)["namespace"], "shop");
        }
        assert!(
            asked
                .iter()
                .any(|(_, path)| params(path)["query"].contains("service=~\"storefront\"")),
            "{asked:?}"
        );
    }

    #[tokio::test]
    async fn requests_never_counted_have_no_last_time_and_ask_nothing_more() {
        let (app, fake, memory) = app(|_| vector(&json!([])));
        with_web(&memory);
        let (status, body) = send(&app, "GET", REQUESTS, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.get("lastCounted").is_none(), "{body}");
        assert_eq!(body["points"]["items"], json!([]));
        assert!(
            fake.asked
                .lock()
                .unwrap()
                .iter()
                .all(|(_, path)| !path.contains("query_range"))
        );
    }

    /// The first minute was counted after `NOW`: a question about `NOW` finds none.
    fn counted_since_now(path: &str) -> ProxyAnswer {
        let asked = params(path);
        if path.contains("query_range") {
            range(&json!([]))
        } else if asked["query"].contains("timestamp(")
            && asked["time"].parse::<i64>().is_ok_and(|t| t > NOW)
        {
            vector(&json!([{"metric": {}, "value": [NOW, (NOW + 300).to_string()]}]))
        } else {
            vector(&json!([]))
        }
    }

    #[tokio::test]
    async fn a_range_that_ended_before_the_first_minute_still_says_that_requests_are_counted() {
        let ten_past = || Timestamp::from_second(NOW + 600).unwrap();
        let (app, _, memory) = app_at(ten_past, counted_since_now);
        with_web(&memory);
        let (status, body) = send(&app, "GET", &format!("{REQUESTS}?range=7d"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["end"], "2027-01-15T08:00:00Z");
        assert_eq!(body["lastCounted"], "2027-01-15T08:05:00Z");
        assert_eq!(body["points"]["items"], json!([]));
    }

    #[tokio::test]
    async fn requests_of_a_service_that_is_not_there_are_not_found() {
        let (app, _, memory) = app(two_minutes);
        with_web(&memory);
        let uri = REQUESTS.replace("/web/", "/api/");
        let (status, body) = send(&app, "GET", &uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    #[tokio::test]
    async fn requests_are_not_known_when_the_projects_services_did_not_read() {
        for broken in [false, true] {
            let (app, _, memory) = app(|_| vector(&json!([])));
            with_web(&memory);
            memory.update(|s| {
                if broken {
                    s.broken.insert("list services".to_owned());
                } else {
                    s.forbidden_in_namespaces.insert("services".to_owned());
                }
            });
            let (status, body) = send(&app, "GET", REQUESTS, None).await;
            if broken {
                assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
                continue;
            }
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["points"]["error"]["code"], 403, "{body}");
        }
    }
}
