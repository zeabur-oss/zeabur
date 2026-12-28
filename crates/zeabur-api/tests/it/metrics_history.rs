//! Service usage and request history at the store address.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, from_value, json};
    use zeabur_api::history::{Read, ServiceHttp};
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::MemoryCluster;
    use zeabur_kube::{NamespaceObjects, ServicePort};

    use crate::common::send;
    use crate::support::{TestApi, alice_with_shop, project_since};

    const TOKEN: &str = "eyJhbGciOi.token-of-dana.sig";
    const NOW: i64 = 1_800_000_000;

    fn now() -> Timestamp {
        Timestamp::from_second(NOW).unwrap()
    }

    struct Fake {
        answer: fn(&str) -> Read,
        asked: Mutex<Vec<String>>,
    }

    impl ServiceHttp for Fake {
        fn get<'a>(
            &'a self,
            service: &'a ServicePort,
            port: u16,
            path: &'a str,
        ) -> Pin<Box<dyn Future<Output = Read> + Send + 'a>> {
            assert_eq!(
                service.to_string(),
                "observability/vmsingle-vm-victoria-metrics-k8s-stack:8428"
            );
            assert_eq!(port, 8428);
            self.asked.lock().unwrap().push(path.to_owned());
            Box::pin(std::future::ready((self.answer)(path)))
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

    fn json_answer(status: u16, body: &Value) -> Read {
        Read::Answer(status, body.to_string().into_bytes())
    }

    fn developer_of_shop(path: &str) -> Read {
        json_answer(200, &matrix(path))
    }

    fn app(answer: fn(&str) -> Read) -> (Router, Arc<Fake>, MemoryCluster) {
        app_at(now, answer)
    }

    fn app_at(
        clock: fn() -> Timestamp,
        answer: fn(&str) -> Read,
    ) -> (Router, Arc<Fake>, MemoryCluster) {
        let fake = Arc::new(Fake {
            answer,
            asked: Mutex::new(Vec::new()),
        });
        let memory = MemoryCluster::new(alice_with_shop());
        memory.update(|s| {
            s.review = Some(|right| {
                Box::pin(std::future::ready(Ok(right.group == "proxy.zeabur.com"
                    && right.resource == "metrics"
                    && right.namespace.as_deref() == Some("shop"))))
            });
        });
        let app = TestApi::new(&memory)
            .signed_in(TOKEN)
            .with_clock(clock)
            .with_store_http(Arc::<Fake>::clone(&fake))
            .router();
        (app, fake, memory)
    }

    fn history(project: &str) -> String {
        format!("/api/v1/projects/{project}/services/deployment/web/metrics")
    }

    #[tokio::test]
    async fn a_developer_reads_their_projects_history_as_a_member() {
        let (app, fake, store) = app(developer_of_shop);
        let (status, body) = send(&app, "GET", &history("shop"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["samples"]["items"].is_array(), "{body}");
        assert_eq!(body["source"]["via"], "project-member");
        assert_eq!(
            body["samples"]["items"][0]["metadata"]["name"],
            "web-7c9d8-abcde"
        );
        assert_eq!(body["samples"]["items"][0]["usage"]["cpu"], "250000000n");
        assert!(body.get("restarts").is_none(), "{body}");
        let asked = fake.asked.lock().unwrap().clone();
        for path in &asked {
            let (route, _) = path.split_once('?').unwrap();
            assert_eq!(route, "/api/v1/query_range");
            assert!(params(path)["query"].contains(r#"namespace="shop""#));
        }
        assert!(
            asked
                .iter()
                .any(|path| params(path)["query"].contains("container_cpu_usage_seconds_total")),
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
        assert_eq!(body["source"]["via"], "project-member");
        assert_eq!(
            body["samples"]["error"]["details"]["kind"],
            "metrics.proxy.zeabur.com"
        );
        assert_eq!(store.inspect(|s| s.proxy_requests.len()), Some(0));
    }

    #[tokio::test]
    async fn a_member_can_tell_a_missing_store_from_a_failed_read() {
        for code in [404, 503] {
            let (router, ..) = if code == 404 {
                app(|_| Read::NoService("missing".to_owned()))
            } else {
                app(|_| Read::Failed("offline".to_owned()))
            };
            let (_, body) = send(&router, "GET", &history("shop"), None).await;
            assert_eq!(body["samples"]["error"]["code"], code, "{body}");
            assert_eq!(
                body["samples"]["error"]["message"],
                if code == 404 { "missing" } else { "offline" }
            );
            assert_eq!(body["source"]["via"], "project-member");
            assert_eq!(body["errors"], json!([]));
        }
    }

    /// A project shop whose Deployment `web` is selected by the Service `storefront`.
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
            s.namespaces = vec![project_since("shop", "2026-01-01T00:00:00Z")];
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

    fn vector(result: &Value) -> Read {
        json_answer(
            200,
            &json!({"status": "success", "data": {"resultType": "vector", "result": result}}),
        )
    }

    fn range(result: &Value) -> Read {
        json_answer(
            200,
            &json!({"status": "success", "data": {"resultType": "matrix", "result": result}}),
        )
    }

    /// Two minutes were counted: ten requests in the first, three of them failed; none in the
    /// second.
    fn two_minutes(path: &str) -> Read {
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
        for path in &asked {
            assert!(params(path)["query"].contains(r#"namespace="shop""#));
        }
        assert!(
            asked
                .iter()
                .any(|path| params(path)["query"].contains("service=~\"storefront\"")),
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
                .all(|path| !path.contains("query_range"))
        );
    }

    /// The first minute was counted after `NOW`: a question about `NOW` finds none.
    fn counted_since_now(path: &str) -> Read {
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
