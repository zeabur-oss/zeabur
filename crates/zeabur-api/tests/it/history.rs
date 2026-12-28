//! Project history through the HTTP API. Each read has its own access decision.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::http::StatusCode;
    use futures_util::future::BoxFuture;
    use serde_json::{Value, json};
    use tokio::time::Instant;
    use zeabur_api::Settings;
    use zeabur_api::history::{Read, ServiceHttp};
    use zeabur_api::settings::parse_service_port;
    use zeabur_core::problem::Denied;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Answer, ClusterError, ServicePort};

    use crate::common::send;
    use crate::support::{TestApi, history_cluster, project_since};

    struct Case {
        path: &'static str,
        error: &'static str,
        right: &'static str,
    }

    const METRICS: &str = "metrics.proxy.zeabur.com";
    const LOGS: &str = "logs.proxy.zeabur.com";
    const QUESTIONS: &[Case] = &[
        Case {
            path: "services/deployment/web/metrics",
            error: "/samples/error",
            right: METRICS,
        },
        Case {
            path: "services/deployment/web/requests",
            error: "/points/error",
            right: METRICS,
        },
        Case {
            path: "uptime?url=https://shop.example.com",
            error: "/metricsError",
            right: METRICS,
        },
        Case {
            path: "uptime/history?url=https://shop.example.com",
            error: "/metricsError",
            right: METRICS,
        },
        Case {
            path: "services/deployment/web/logs/history",
            error: "/lines/error",
            right: LOGS,
        },
        Case {
            path: "services/deployment/web/logs/requests?search=%22%20%7C%20stream_context%20before%209%20%23",
            error: "/requests/error",
            right: LOGS,
        },
    ];

    #[derive(Default)]
    struct Store {
        requests: Mutex<Vec<BTreeMap<String, String>>>,
        delay: Duration,
    }

    impl Store {
        fn take(&self) -> Vec<BTreeMap<String, String>> {
            std::mem::take(&mut *self.requests.lock().unwrap())
        }
    }

    impl ServiceHttp for Store {
        fn get<'a>(&'a self, _: &'a ServicePort, port: u16, path: &'a str) -> BoxFuture<'a, Read> {
            let params: BTreeMap<_, _> =
                form_urlencoded::parse(path.split_once('?').unwrap().1.as_bytes())
                    .into_owned()
                    .collect();
            let query = &params["query"];
            self.requests.lock().unwrap().push(params.clone());
            let body = if port == 9428 {
                Vec::new()
            } else {
                // A restart and a counted minute trigger both follow-up queries.
                let (kind, result) = if path.contains("query_range") {
                    let result = if query.contains("restarts_total") {
                        let at = params["end"].parse::<i64>().unwrap();
                        json!([{"metric":{"pod":"web-1"},"values":[[at,"1"]]}])
                    } else {
                        json!([])
                    };
                    ("matrix", result)
                } else {
                    let at = params["time"].parse::<i64>().unwrap();
                    (
                        "vector",
                        json!([{"metric":{},"value":[at, at.to_string()]}]),
                    )
                };
                serde_json::to_vec(
                    &json!({"status":"success","data":{"resultType":kind,"result":result}}),
                )
                .unwrap()
            };
            Box::pin(async move {
                if !self.delay.is_zero() {
                    tokio::time::sleep(self.delay).await;
                }
                Read::Answer(200, body)
            })
        }
    }

    /// The names, strings and signs of `promql`.
    fn tokens(promql: &str) -> Vec<String> {
        let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ':');
        let mut chars = promql.chars().filter(|c| *c != '\n').peekable();
        let mut tokens = Vec::new();
        while let Some(first) = chars.next() {
            let mut token = String::from(first);
            if first == '"' {
                while let Some(c) = chars.next() {
                    token.push(c);
                    match c {
                        '\\' => token.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            } else if is_name(first) {
                token.extend(std::iter::from_fn(|| chars.next_if(|&c| is_name(c))));
            } else if first == ' ' {
                continue;
            }
            tokens.push(token);
        }
        tokens
    }

    /// The series selectors of `promql` without `label` as one of their matchers.
    /// <https://prometheus.io/docs/prometheus/latest/querying/basics/#instant-vector-selectors>
    fn unscoped(promql: &str, label: &str) -> Vec<String> {
        const OPERATORS: &[&str] = &["and", "or", "unless", "bool", "offset"];
        const LABEL_LISTS: &[&str] = &["by", "without", "on", "ignoring"];
        let tokens = tokens(promql);
        let mut found = Vec::new();
        let mut rest = tokens.iter().map(String::as_str).peekable();
        while let Some(token) = rest.next() {
            let next = rest.peek().copied().unwrap_or_default();
            if token == "{" || next == "{" {
                let matchers: Vec<&str> = rest.by_ref().take_while(|t| *t != "}").collect();
                let mut matchers = matchers.split(|t| *t == ",").map(<[&str]>::concat);
                if !matchers.any(|m| m.trim_start_matches('{') == label) {
                    found.push(token.to_owned());
                }
            } else if token == "[" {
                rest.by_ref().find(|t| *t == "]");
            } else if LABEL_LISTS.contains(&token) {
                rest.by_ref().find(|t| *t == ")");
            } else if token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && next != "("
                && !LABEL_LISTS.contains(&next)
                && !OPERATORS.contains(&token)
            {
                found.push(token.to_owned());
            }
        }
        found
    }

    #[test]
    fn a_selector_without_the_project_is_found() {
        let label = r#"namespace="a""#;
        for (promql, expected) in [
            (
                r#"sum by (pod) (rate(cpu{pod=~"x\"}",namespace="a"}[5m]))"#,
                vec![],
            ),
            (r#"up{namespace="a"} or down{namespace="ab"}"#, vec!["down"]),
            (r#"up{namespace="a"} or down"#, vec!["down"]),
            (
                r#"up{namespace="a"} and on (pod) max_over_time(down[5m])"#,
                vec!["down"],
            ),
            (r#"up{pod="namespace=\"a\""}"#, vec!["up"]),
            (r#"{pod="x"}"#, vec!["{"]),
        ] {
            assert_eq!(unscoped(promql, label), expected, "{promql}");
        }
    }

    fn member(right: &Denied) -> Answer<'_, bool> {
        Box::pin(std::future::ready(Ok(right.verb == "get"
            && right.group == "proxy.zeabur.com"
            && matches!(right.resource.as_str(), "metrics" | "logs")
            && right.namespace.as_deref() == Some("a"))))
    }

    fn api(cluster: &MemoryCluster, store: &Arc<Store>, project_history: bool) -> axum::Router {
        let server = MemoryCluster::new(State {
            review: Some(if project_history {
                |r| {
                    Box::pin(std::future::ready(Ok(r.verb == "get"
                        && r.group == "history.zeabur.com"
                        && matches!(r.resource.as_str(), "metrics" | "logs")
                        && r.namespace.as_deref() == Some("zeabur"))))
                }
            } else {
                |_| Box::pin(std::future::ready(Ok(false)))
            }),
            ..State::default()
        });
        TestApi::new(cluster)
            .with_service_account(&server)
            .with_store_http(Arc::<Store>::clone(store))
            .router()
    }

    async fn read(app: &axum::Router, project: &str, case: &Case) -> Value {
        let path = format!("/api/v1/projects/{project}/{}", case.path);
        let (status, body) = send(app, "GET", &path, None).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        body
    }

    #[tokio::test]
    async fn every_question_is_limited_to_the_members_project() {
        let cluster = history_cluster(&["a", "b"]);
        cluster.update(|s| s.review = Some(member));
        let store = Arc::new(Store::default());
        let enabled = api(&cluster, &store, true);
        let disabled = api(&cluster, &store, false);
        for case in QUESTIONS {
            let own = read(&enabled, "a", case).await;
            assert!(own.pointer(case.error).is_none(), "{own}");
            let requests = store.take();
            assert!(!requests.is_empty(), "{}", case.path);
            for request in requests {
                let query = &request["query"];
                if case.right == METRICS {
                    assert_eq!(
                        unscoped(query, r#"namespace="a""#),
                        Vec::<String>::new(),
                        "{query}"
                    );
                    assert_eq!(request["extra_label"], "namespace=a");
                } else if case.path.contains("logs/requests") {
                    assert!(
                        query.contains(r#"KubernetesServiceNamespace:="a""#),
                        "{query}"
                    );
                } else {
                    let streams = r#"{kubernetes.pod_namespace="a"}"#;
                    assert!(query.starts_with(streams), "{query}");
                    assert_eq!(request["extra_stream_filters"], streams);
                }
            }

            let other = read(&enabled, "b", case).await;
            let error = other.pointer(case.error).unwrap();
            assert_eq!(other["historyUnavailable"], "denied", "{other}");
            assert_eq!(error["code"], 403, "{other}");
            assert_eq!(error["details"]["kind"], case.right);
            assert_eq!(error["details"]["name"], "b");
            assert!(other.get("counts").is_none(), "{other}");
            assert!(store.take().is_empty(), "{}", case.path);

            let off = read(&disabled, "a", case).await;
            assert_eq!(off["historyUnavailable"], "disabled-by-admin", "{off}");
            assert!(off.pointer(case.error).is_none(), "{off}");
            assert!(off.get("counts").is_none(), "{off}");
            assert!(store.take().is_empty(), "{}", case.path);
        }
        assert_eq!(cluster.inspect(|s| s.proxy_requests.len()), Some(0));
    }

    #[tokio::test]
    async fn the_store_right_opens_the_default_store_only_without_project_history() {
        for enabled in [true, false] {
            let cluster = history_cluster(&["a"]);
            cluster.update(|s| {
                s.review = Some(|r| {
                    Box::pin(std::future::ready(Ok(r.verb == "get"
                        && r.group.is_empty()
                        && r.resource == "services/proxy"
                        && r.namespace.as_deref() == Some("observability")
                        && r.name.as_deref()
                            == Some("vmsingle-vm-victoria-metrics-k8s-stack:8428"))))
                });
            });
            let store = Arc::new(Store::default());
            let app = api(&cluster, &store, enabled);
            let body = read(&app, "a", &QUESTIONS[0]).await;
            if enabled {
                assert_eq!(body["source"]["via"], "project-member");
                assert_eq!(
                    body["samples"]["error"]["details"]["kind"], METRICS,
                    "{body}"
                );
                assert_eq!(store.take(), Vec::new());
            } else {
                assert_eq!(body["source"]["via"], "service-proxy");
                assert!(body["samples"]["items"].is_array(), "{body}");
                assert_ne!(store.take(), Vec::new());
            }
        }
    }

    #[tokio::test]
    async fn a_read_without_a_name_for_the_audit_line_is_refused() {
        let nameless: [fn(&mut State); 2] = [
            |s| s.identity.username.clear(),
            |s| {
                s.broken.insert("create selfsubjectreviews".to_owned());
            },
        ];
        for project_history in [true, false] {
            for change in nameless {
                let cluster = history_cluster(&["a"]);
                cluster.update(change);
                let store = Arc::new(Store::default());
                let app = api(&cluster, &store, project_history);
                for case in QUESTIONS {
                    let body = read(&app, "a", case).await;
                    let error = body.pointer(case.error).unwrap();
                    assert_eq!(error["code"], 503, "{body}");
                    assert!(store.take().is_empty(), "{}", case.path);
                }
            }
        }
    }

    #[tokio::test]
    async fn a_store_with_a_named_port_is_read_as_the_person() {
        let cluster = history_cluster(&["a"]);
        cluster.update(|s| s.identity.username.clear());
        let store = Arc::new(Store::default());
        let app = TestApi::new(&cluster)
            .with_settings(Settings {
                metrics_store: parse_service_port("observability/prometheus:web").unwrap(),
                ..Settings::default()
            })
            .with_store_http(Arc::<Store>::clone(&store))
            .router();
        let body = read(&app, "a", &QUESTIONS[0]).await;
        assert_eq!(body["source"]["via"], "service-proxy");
        let proxied = || cluster.inspect(|s| s.proxy_requests.len()).unwrap();
        let before = proxied();
        assert!(before > 0);

        cluster.update(|s| s.review = Some(member));
        let body = read(&app, "a", &QUESTIONS[0]).await;
        assert_eq!(
            body["samples"]["error"]["details"]["kind"],
            "services/proxy"
        );
        assert_eq!(proxied(), before);
        assert_eq!(store.take(), Vec::new());
    }

    #[tokio::test(start_paused = true)]
    async fn a_follow_up_query_has_only_the_time_left_on_the_page() {
        let cluster = history_cluster(&["a"]);
        let store = Arc::new(Store {
            delay: Duration::from_secs(20),
            ..Store::default()
        });
        let app = api(&cluster, &store, true);
        let start = Instant::now();
        let body = read(&app, "a", &QUESTIONS[1]).await;
        assert_ne!(store.take(), Vec::new());
        assert_eq!(body["points"]["error"]["code"], 503, "{body}");
        assert_eq!(start.elapsed().as_secs(), 30);
    }

    /// The first second that `params` can read: a range query's start, or an instant query's
    /// time, less the longest window in it.
    fn reaches_back_to(params: &BTreeMap<String, String>) -> i64 {
        let number = |key: &str| params[key].parse::<i64>().unwrap();
        let first = if params.contains_key("start") {
            number("start")
        } else {
            number("time")
        };
        // `[60s]`, or `[1800s:60s]` over windows of a minute, which start up to a minute earlier.
        let windows = params["query"].split('[').skip(1).filter_map(|text| {
            let window = text.split(']').next()?;
            let (window, inner) = match window.split_once(':') {
                Some((window, _)) => (window, 120),
                None => (window, 0),
            };
            Some(window.strip_suffix('s')?.parse::<i64>().ok()? + inner)
        });
        first - windows.max().unwrap()
    }

    #[tokio::test]
    async fn history_starts_when_the_project_was_created() {
        fn created() -> Timestamp {
            "2026-12-20T10:00:07Z".parse().unwrap()
        }
        fn after(minutes: i64) -> Timestamp {
            Timestamp::from_second(created().as_second() + minutes * 60).unwrap()
        }
        let clocks: [fn() -> Timestamp; 4] = [
            || after(0),
            || after(20),
            || after(3 * 60),
            || after(3 * 24 * 60),
        ];
        for clock in clocks {
            let cluster = history_cluster(&["a"]);
            cluster.update(|s| s.namespaces = vec![project_since("a", &created().to_string())]);
            let store = Arc::new(Store::default());
            let app = TestApi::new(&cluster)
                .with_clock(clock)
                .with_store_http(Arc::<Store>::clone(&store))
                .router();
            for case in QUESTIONS {
                for range in ["1h", "6h", "24h", "7d"] {
                    if case.path.starts_with("uptime/") && matches!(range, "1h" | "6h") {
                        continue; // Not a range of the uptime history.
                    }
                    let sign = if case.path.contains('?') { '&' } else { '?' };
                    let path = format!("/api/v1/projects/a/{}{sign}range={range}", case.path);
                    let (status, body) = send(&app, "GET", &path, None).await;
                    assert_eq!(status, StatusCode::OK, "{path}: {body}");
                    assert!(body.pointer(case.error).is_none(), "{path}: {body}");
                    for params in store.take() {
                        if case.right == LOGS {
                            let start: Timestamp = params["start"].parse().unwrap();
                            assert!(start >= created(), "{path}: {params:?}");
                        } else if params["query"].contains("timestamp(") {
                            // Reads when a minute was last counted. An older one is left out.
                        } else {
                            let from = reaches_back_to(&params);
                            assert!(from >= created().as_second(), "{path}: {params:?}");
                        }
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn a_minute_counted_before_the_project_was_created_is_not_its_own() {
        fn clock() -> Timestamp {
            "2026-12-20T10:00:00Z".parse().unwrap()
        }
        struct Earlier;
        impl ServiceHttp for Earlier {
            fn get<'a>(&'a self, _: &'a ServicePort, _: u16, _: &'a str) -> BoxFuture<'a, Read> {
                let counted = clock().as_second() - 2 * 3_600;
                let body = json!({"status": "success", "data": {"resultType": "vector",
                    "result": [{"metric": {}, "value": [counted, counted.to_string()]}]}});
                Box::pin(std::future::ready(Read::Answer(
                    200,
                    body.to_string().into_bytes(),
                )))
            }
        }
        let cluster = history_cluster(&["a"]);
        cluster.update(|s| s.namespaces = vec![project_since("a", "2026-12-20T09:00:00Z")]);
        let app = TestApi::new(&cluster)
            .with_clock(clock)
            .with_store_http(Arc::new(Earlier))
            .router();
        let body = read(&app, "a", &QUESTIONS[1]).await;
        assert_eq!(body["historyUnavailable"], "empty", "{body}");
        assert!(body.get("lastCounted").is_none(), "{body}");
    }

    #[tokio::test]
    async fn without_the_projects_creation_time_nothing_is_read() {
        let cluster = history_cluster(&["a"]);
        cluster.update(|s| s.namespaces[0].metadata.creation_timestamp = None);
        let store = Arc::new(Store::default());
        let app = api(&cluster, &store, true);
        for case in QUESTIONS {
            let body = read(&app, "a", case).await;
            assert_eq!(body.pointer(case.error).unwrap()["code"], 503, "{body}");
        }
        assert_eq!(store.take(), Vec::new());
    }

    #[tokio::test(start_paused = true)]
    async fn a_binding_change_affects_the_next_history_read_after_expiry() {
        let person = history_cluster(&["a", "b"]);
        person.update(|s| s.review = Some(member));
        let server = MemoryCluster::new(State::default());
        let store = Arc::new(Store::default());
        let app = TestApi::new(&person)
            .with_store_http(Arc::<Store>::clone(&store))
            .with_service_account(&server)
            .router();
        let case = &QUESTIONS[0];
        read(&app, "a", case).await;
        assert_ne!(store.take(), Vec::new());
        server.update(|s| s.forbid_everything = true);
        tokio::time::advance(Duration::from_secs(10)).await;
        let denied = read(&app, "b", case).await;
        assert_eq!(denied.pointer(case.error).unwrap()["code"], 403);
        let off = read(&app, "a", case).await;
        assert_eq!(off["historyUnavailable"], "disabled-by-admin", "{off}");
        assert_eq!(store.take(), Vec::new());
        server.update(|s| {
            s.review = Some(|_| {
                Box::pin(std::future::ready(Err(ClusterError::Transport(
                    "offline".into(),
                ))))
            });
        });
        tokio::time::advance(Duration::from_secs(10)).await;
        let unknown = read(&app, "a", case).await;
        assert_eq!(unknown.pointer(case.error).unwrap()["code"], 503);
        assert_eq!(store.take(), Vec::new());
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_or_late_review_does_not_try_the_store_right() {
        let cluster = history_cluster(&["a"]);
        let store = Arc::new(Store::default());
        let app = api(&cluster, &store, true);
        read(&app, "a", &QUESTIONS[0]).await;
        assert_ne!(store.take(), Vec::new());
        for late in [false, true] {
            cluster.update(|s| {
                s.review = Some(if late {
                    |r| {
                        Box::pin(async move {
                            if r.resource == "metrics" {
                                tokio::time::sleep(Duration::from_secs(6)).await;
                            }
                            Ok(true)
                        })
                    }
                } else {
                    |r| {
                        Box::pin(async move {
                            if r.resource == "metrics" {
                                return Err(ClusterError::Transport("offline".to_owned()));
                            }
                            Ok(true)
                        })
                    }
                });
            });
            let start = Instant::now();
            let body = read(&app, "a", &QUESTIONS[0]).await;
            assert_eq!(body["samples"]["error"]["code"], 503, "{body}");
            if late {
                assert_eq!(start.elapsed().as_secs(), 5);
            }
            assert_eq!(store.take(), Vec::new());
        }
    }
}
