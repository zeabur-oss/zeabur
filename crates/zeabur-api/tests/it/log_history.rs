//! A service's log history: through Zeabur Proxy when Zeabur has one (the person's token and one
//! namespace's query reach it), else as the person: at the store's address after an access review
//! in the cluster, through kube-apiserver's service proxy on a person's computer. Each
//! answer becomes a state the interface can explain.

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use secrecy::ExposeSecret as _;
    use serde_json::json;
    use zeabur_api::services::direct::{Read, ServiceHttp};
    use zeabur_api::services::proxy::{ProxyAnswer, ZeaburProxy};
    use zeabur_core::problem::Status;
    use zeabur_kube::ServicePort;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};

    use crate::common::send;
    use crate::support::TestApi;

    const TOKEN: &str = "eyJhbGciOi.token-of-alice.sig";
    const NOW: i64 = 1_800_000_000;

    fn now() -> Timestamp {
        Timestamp::from_second(NOW).unwrap()
    }

    /// The proxy: what it was asked, and a fixed answer.
    struct Fake {
        answer: Result<ProxyAnswer, String>,
        asked: Mutex<Vec<(String, String)>>,
    }

    impl ZeaburProxy for Fake {
        fn get<'a>(
            &'a self,
            token: &'a zeabur_kube::UserToken,
            path_and_query: String,
        ) -> Pin<Box<dyn Future<Output = Result<ProxyAnswer, String>> + Send + 'a>> {
            self.asked
                .lock()
                .unwrap()
                .push((token.secret().expose_secret().to_owned(), path_and_query));
            Box::pin(std::future::ready(self.answer.clone()))
        }
    }

    fn app(answer: Result<ProxyAnswer, String>) -> (Router, Arc<Fake>) {
        let fake = Arc::new(Fake {
            answer,
            asked: Mutex::new(Vec::new()),
        });
        let app = TestApi::new(&MemoryCluster::new(State::default()))
            .signed_in(TOKEN)
            .with_clock(now)
            .with_zeabur_proxy(Arc::<Fake>::clone(&fake))
            .router();
        (app, fake)
    }

    fn answer(status: u16, body: &str) -> ProxyAnswer {
        ProxyAnswer {
            status,
            body: body.as_bytes().to_vec(),
        }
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

    /// Zeabur without Zeabur Proxy, as `zeaburctl ui` runs it, over a cluster whose log store
    /// answers `answer`.
    fn without_proxy(answer: fn(&str) -> Result<String, Status>) -> (Router, MemoryCluster) {
        let cluster = MemoryCluster::new(State::default());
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
    async fn the_persons_token_asks_for_the_services_pods_in_the_project() {
        let later = json!({"_time":"2026-10-22T14:44:11Z","_msg":"later","kubernetes.pod_name":"web-6d9-abcde","kubernetes.container_name":"app"});
        let earlier = json!({"_time":"2026-10-22T14:44:10.5Z","_msg":"earlier","kubernetes.pod_name":"web-5c8-fghij","kubernetes.container_name":"app"});
        let lines = format!("{later}\n{earlier}\n");
        let (app, fake) = app(Ok(answer(200, &lines)));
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
                "state": "available",
                "source": {"service": STORE, "via": "zeabur-proxy"},
                "errors": [],
                "limit": 2,
                "range": "6h",
                "truncated": true,
                "lines": [
                    {"writtenAt": "2026-10-22T14:44:10.5Z", "pod": "web-5c8-fghij", "container": "app", "message": "earlier"},
                    {"writtenAt": "2026-10-22T14:44:11Z", "pod": "web-6d9-abcde", "container": "app", "message": "later"},
                ],
            })
        );
        let asked = fake.asked.lock().unwrap().clone();
        let [(token, path)] = asked.as_slice() else {
            panic!("{asked:?}")
        };
        assert_eq!(token, TOKEN);
        let (route, query) = path.split_once('?').unwrap();
        assert_eq!(route, "/logs/select/logsql/query");
        let params: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        assert_eq!(
            params,
            [
                ("namespace".to_owned(), "shop".to_owned()),
                (
                    "query".to_owned(),
                    r#"{kubernetes.pod_namespace="shop"} kubernetes.pod_name:~"^web-[a-z0-9]{1,10}-[a-z0-9]{5}$" kubernetes.container_name:="app""#
                        .to_owned()
                ),
                ("start".to_owned(), (NOW - 21_600).to_string()),
                ("limit".to_owned(), "2".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn each_refusal_is_a_state_with_the_proxys_words() {
        for (answer, state, message) in [
            (
                Ok(answer(
                    403,
                    &json!({"code":"forbidden","detail":"You may not read logs in shop."})
                        .to_string(),
                )),
                "unreadable",
                Some("You may not read logs in shop."),
            ),
            (
                Ok(answer(
                    503,
                    &json!({"code":"unavailable","detail":"kube-apiserver did not answer."})
                        .to_string(),
                )),
                "unavailable",
                Some("kube-apiserver did not answer."),
            ),
            (
                Err("connection refused".to_owned()),
                "unavailable",
                Some("Zeabur Proxy did not answer: connection refused"),
            ),
        ] {
            let (app, _) = app(answer);
            let (status, mut body) = send(&app, "GET", PATH, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let errors = body["errors"].take();
            assert_eq!(
                body,
                json!({
                    "id": "projects/shop/services/deployment/web/logs/history",
                    "state": state,
                    "source": {"service": STORE, "via": "zeabur-proxy"},
                    "errors": null,
                    "range": "1h",
                    "lines": [],
                    "limit": 1000,
                    "truncated": false,
                    "message": message,
                })
            );
            if state == "unreadable" {
                assert_eq!(errors[0]["reason"], "Forbidden");
            } else {
                assert_eq!(errors, json!([]));
            }
        }
    }

    #[tokio::test]
    async fn without_a_proxy_the_log_store_is_read_as_the_person() {
        let (app, cluster) = without_proxy(store);
        let (status, body) = send(&app, "GET", &format!("{PATH}?limit=5"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "available", "{body}");
        assert_eq!(
            body["source"],
            json!({"service": STORE, "via": "service-proxy"})
        );
        assert_eq!(body["lines"][0]["message"], "earlier");
        assert_eq!(body["lines"][1]["message"], "later");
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

    /// The log store at its Service's address, as Zeabur in the cluster reads it.
    #[derive(Default)]
    struct AtAddress {
        asked: Mutex<Vec<String>>,
    }

    impl ServiceHttp for AtAddress {
        fn get<'a>(
            &'a self,
            service: &'a ServicePort,
            port: u16,
            path_and_query: &'a str,
        ) -> Pin<Box<dyn Future<Output = Read> + Send + 'a>> {
            assert_eq!(format!("{service}"), STORE);
            assert_eq!(port, 9428);
            self.asked.lock().unwrap().push(path_and_query.to_owned());
            Box::pin(std::future::ready(Read::Answer(
                200,
                LINES.as_bytes().to_vec(),
            )))
        }
    }

    #[tokio::test]
    async fn in_the_cluster_the_log_store_is_read_at_its_address_after_an_access_review() {
        let cluster = MemoryCluster::new(State::default());
        let store = Arc::new(AtAddress::default());
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_clock(now)
            .with_store_http(Arc::<AtAddress>::clone(&store))
            .router();
        let (status, body) = send(&app, "GET", PATH, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "available", "{body}");
        assert_eq!(body["lines"][0]["message"], "earlier");
        assert!(
            store.asked.lock().unwrap()[0].starts_with("/select/logsql/query?"),
            "{:?}",
            store.asked
        );
        assert_eq!(cluster.inspect(|s| s.proxy_requests.len()), Some(0));

        // Without `get` on the Service's `services/proxy`, nothing reaches the store.
        store.asked.lock().unwrap().clear();
        cluster.update(|s| {
            s.refused_rights.insert("get services/proxy".to_owned());
        });
        let (_, body) = send(&app, "GET", PATH, None).await;
        assert_eq!(body["state"], "unreadable", "{body}");
        assert_eq!(body["errors"][0]["details"]["kind"], "services/proxy");
        assert_eq!(store.asked.lock().unwrap().len(), 0);
        assert_eq!(cluster.inspect(|s| s.proxy_requests.len()), Some(0));
    }

    #[tokio::test]
    async fn without_the_right_to_use_the_log_stores_service_proxy_it_is_named() {
        let (app, _) = without_proxy(store_refuses);
        let (status, body) = send(&app, "GET", PATH, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "unreadable", "{body}");
        assert_eq!(body["source"]["via"], "service-proxy");
        assert_eq!(body["errors"][0]["details"]["kind"], "services/proxy");
        assert_eq!(body["lines"], json!([]));
    }

    #[tokio::test]
    async fn without_a_log_store_it_is_not_installed() {
        let cluster = MemoryCluster::new(State::default());
        for app in [
            TestApi::new(&cluster).signed_in(TOKEN).router(),
            TestApi::new(&cluster)
                .with_clock(now)
                .with_zeabur_proxy(Arc::new(Fake {
                    answer: Ok(answer(404, "")),
                    asked: Mutex::new(Vec::new()),
                }))
                .signed_in(TOKEN)
                .router(),
        ] {
            let (status, body) = send(&app, "GET", PATH, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["state"], "not-installed", "{body}");
            assert_eq!(body["source"]["via"], "service-proxy");
            assert_eq!(body["lines"], json!([]));
        }
    }

    #[tokio::test]
    async fn a_proxy_without_logs_leaves_the_store_to_the_person() {
        let cluster = MemoryCluster::new(State::default());
        cluster.update(|s| {
            s.proxied_text.insert(STORE.to_owned(), store);
        });
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_clock(now)
            .with_zeabur_proxy(Arc::new(Fake {
                answer: Ok(answer(404, "")),
                asked: Mutex::new(Vec::new()),
            }))
            .router();
        let (_, body) = send(&app, "GET", PATH, None).await;
        assert_eq!(body["state"], "available", "{body}");
        assert_eq!(body["source"]["via"], "service-proxy");
    }

    #[tokio::test]
    async fn malformed_parameters_never_reach_the_proxy() {
        let (app, fake) = app(Ok(answer(200, "")));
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
