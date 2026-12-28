//! Service log history at the Service address and through kube-apiserver.

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::json;
    use zeabur_api::history::{Read, ServiceHttp};
    use zeabur_core::problem::Status;
    use zeabur_kube::ServicePort;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::MemoryCluster;

    use crate::common::send;
    use crate::support::{TestApi, alice_with_shop};

    const TOKEN: &str = "eyJhbGciOi.token-of-alice.sig";
    const NOW: i64 = 1_800_000_000;

    fn now() -> Timestamp {
        Timestamp::from_second(NOW).unwrap()
    }

    struct Fake {
        answer: Read,
        asked: Mutex<Vec<String>>,
    }

    impl ServiceHttp for Fake {
        fn get<'a>(
            &'a self,
            service: &'a ServicePort,
            port: u16,
            path: &'a str,
        ) -> Pin<Box<dyn Future<Output = Read> + Send + 'a>> {
            assert_eq!(service.to_string(), STORE);
            assert_eq!(port, 9428);
            self.asked.lock().unwrap().push(path.to_owned());
            Box::pin(std::future::ready(self.answer.clone()))
        }
    }

    fn app(answer: Read) -> (Router, Arc<Fake>) {
        let fake = Arc::new(Fake {
            answer,
            asked: Mutex::new(Vec::new()),
        });
        let app = TestApi::new(&MemoryCluster::new(alice_with_shop()))
            .signed_in(TOKEN)
            .with_clock(now)
            .with_store_http(Arc::<Fake>::clone(&fake))
            .router();
        (app, fake)
    }

    const STORE: &str = "observability/vlsingle-victoria-logs:9428";

    const LINES: &str = concat!(
        r#"{"_time":"2026-10-22T14:44:11Z","_msg":"later","kubernetes.pod_name":"web-6d9-abcde","kubernetes.container_name":"app"}"#,
        "\n",
        r#"{"_time":"2026-10-22T14:44:10.5Z","_msg":"earlier","kubernetes.pod_name":"web-5c8-fghij","kubernetes.container_name":"app"}"#,
        "\n",
    );

    #[expect(
        clippy::unnecessary_wraps,
        reason = "a `ProxyTextAnswer`, which may fail"
    )]
    fn store(_: &str) -> Result<String, Status> {
        Ok(LINES.to_owned())
    }

    fn store_refuses(_: &str) -> Result<String, Status> {
        Err(Status::new(
            403,
            "Forbidden",
            "services \"vlsingle-victoria-logs:9428\" is forbidden: User \"alice\" cannot get resource \"services/proxy\"",
        ))
    }

    fn without_proxy(answer: fn(&str) -> Result<String, Status>) -> (Router, MemoryCluster) {
        let cluster = MemoryCluster::new(alice_with_shop());
        cluster.update(|s| {
            s.proxied_text.insert(STORE.to_owned(), answer);
        });
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_clock(now)
            .router();
        (app, cluster)
    }

    const PATH: &str = "/api/v1/projects/shop/services/deployment/web/logs/history";

    #[tokio::test]
    async fn an_empty_log_is_distinct_from_a_store_that_did_not_answer() {
        for (read, reason) in [
            (Read::Answer(200, Vec::new()), "empty"),
            (Read::Failed("offline".into()), "unavailable"),
        ] {
            let (app, _) = app(read);
            let (_, body) = send(&app, "GET", PATH, None).await;
            assert_eq!(body["historyUnavailable"], reason, "{body}");
        }
    }

    #[tokio::test]
    async fn a_project_member_asks_for_the_services_pods_in_the_project() {
        let later = json!({"_time":"2026-10-22T14:44:11Z","_msg":"later","kubernetes.pod_name":"web-6d9-abcde","kubernetes.container_name":"app"});
        let earlier = json!({"_time":"2026-10-22T14:44:10.5Z","_msg":"earlier","kubernetes.pod_name":"web-5c8-fghij","kubernetes.container_name":"app"});
        let lines = format!("{later}\n{earlier}\n");
        let (app, fake) = app(Read::Answer(200, lines.into_bytes()));
        let (status, body) = send(
            &app,
            "GET",
            &format!("{PATH}?range=6h&container=app&limit=2"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body,
            json!({
                "id": "projects/shop/services/deployment/web/logs/history",
                "source": {"service": STORE, "via": "project-member"},
                "limit": 2,
                "range": "6h",
                "truncated": true,
                "lines": {"items": [
                    {"writtenAt": "2026-10-22T14:44:10.5Z", "pod": "web-5c8-fghij", "container": "app", "message": "earlier"},
                    {"writtenAt": "2026-10-22T14:44:11Z", "pod": "web-6d9-abcde", "container": "app", "message": "later"},
                ]},
            })
        );
        let asked = fake.asked.lock().unwrap().clone();
        let [path] = asked.as_slice() else {
            panic!("{asked:?}")
        };
        let (route, query) = path.split_once('?').unwrap();
        assert_eq!(route, "/select/logsql/query");
        let params: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        assert_eq!(
            params,
            [
                (
                    "query".to_owned(),
                    r#"{kubernetes.pod_namespace="shop"} kubernetes.pod_name:~"^web-[a-z0-9]{1,10}-[a-z0-9]{5}$" kubernetes.container_name:="app""#
                        .to_owned()
                ),
                ("start".to_owned(), "2027-01-15T02:00:00Z".to_owned()),
                ("end".to_owned(), "2027-01-15T08:00:00Z".to_owned()),
                (
                    "extra_stream_filters".to_owned(),
                    r#"{kubernetes.pod_namespace="shop"}"#.to_owned()
                ),
                ("limit".to_owned(), "2".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn lines_that_were_not_read_say_why() {
        for (answer, code) in [
            (Read::Failed("connection refused".to_owned()), 503),
            (Read::Answer(400, b"bad query".to_vec()), 400),
            (Read::Answer(502, vec![]), 502),
        ] {
            let (app, _) = app(answer);
            let (_, body) = send(&app, "GET", PATH, None).await;
            assert_eq!(body["lines"]["error"]["code"], code, "{body}");
        }
    }

    #[tokio::test]
    async fn without_a_proxy_the_log_store_is_read_as_the_person() {
        let (app, cluster) = without_proxy(store);
        let (status, body) = send(&app, "GET", &format!("{PATH}?limit=5"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["lines"]["items"].is_array(), "{body}");
        assert_eq!(
            body["source"],
            json!({"service": STORE, "via": "service-proxy"})
        );
        assert_eq!(body["lines"]["items"][0]["message"], "earlier");
        assert_eq!(body["lines"]["items"][1]["message"], "later");
        let asked = cluster.inspect(|s| s.proxy_requests.clone()).unwrap();
        let [request] = asked.as_slice() else {
            panic!("{asked:?}")
        };
        let (route, query) = request.split_once('?').unwrap();
        assert_eq!(route, format!("{STORE}/select/logsql/query"));
        let params: std::collections::BTreeMap<String, String> =
            form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect();
        assert!(
            params["query"].starts_with(r#"{kubernetes.pod_namespace="shop"} "#),
            "{params:?}"
        );
        assert_eq!(params["limit"], "5");
    }

    #[tokio::test]
    async fn in_the_cluster_only_the_right_in_the_project_opens_the_log_store() {
        let cluster = MemoryCluster::new(alice_with_shop());
        let store = Arc::new(Fake {
            answer: Read::Answer(200, LINES.as_bytes().to_vec()),
            asked: Mutex::default(),
        });
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_clock(now)
            .with_store_http(Arc::<Fake>::clone(&store))
            .router();
        let (_, body) = send(&app, "GET", PATH, None).await;
        assert_eq!(body["lines"]["items"][0]["message"], "earlier", "{body}");
        assert_eq!(std::mem::take(&mut *store.asked.lock().unwrap()).len(), 1);

        // The person still has `get services/proxy`.
        cluster.update(|s| {
            s.refused_rights.insert("get logs".to_owned());
        });
        let (_, body) = send(&app, "GET", PATH, None).await;
        assert_eq!(body["lines"]["error"]["code"], 403, "{body}");
        assert_eq!(
            body["lines"]["error"]["details"]["kind"],
            "logs.proxy.zeabur.com"
        );
        assert_eq!(store.asked.lock().unwrap().len(), 0);
        assert_eq!(cluster.inspect(|s| s.proxy_requests.len()), Some(0));
    }

    #[tokio::test]
    async fn without_the_right_to_use_the_log_stores_service_proxy_it_is_named() {
        let (app, _) = without_proxy(store_refuses);
        let (status, body) = send(&app, "GET", PATH, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["lines"]["error"]["code"], 403, "{body}");
        assert_eq!(body["source"]["via"], "service-proxy");
        assert_eq!(body["lines"]["error"]["details"]["kind"], "services/proxy");
    }

    #[tokio::test]
    async fn without_a_log_store_it_is_not_installed() {
        let cluster = MemoryCluster::new(alice_with_shop());
        for (app, via) in [
            (
                TestApi::new(&cluster).signed_in(TOKEN).router(),
                "service-proxy",
            ),
            (
                app(Read::NoService("missing".to_owned())).0,
                "project-member",
            ),
        ] {
            let (status, body) = send(&app, "GET", PATH, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["lines"]["error"]["code"], 404, "{body}");
            assert_eq!(body["source"]["via"], via);
        }
    }

    #[tokio::test]
    async fn malformed_parameters_never_reach_the_store() {
        let (app, fake) = app(Read::Answer(200, Vec::new()));
        for path in [
            format!("{PATH}?range=1y"),
            format!("{PATH}?container=a%22%20or%20*"),
            format!("{PATH}?limit=5000"),
            "/api/v1/projects/Shop/services/deployment/web/logs/history".to_owned(),
            "/api/v1/projects/shop/services/service/web/logs/history".to_owned(),
            "/api/v1/projects/shop/services/deployment/we%22b/logs/history".to_owned(),
        ] {
            let (status, body) = send(&app, "GET", &path, None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body}");
        }
        assert!(fake.asked.lock().unwrap().is_empty());
    }
}
