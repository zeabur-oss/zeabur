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
    use zeabur_core::problem::Denied;
    use zeabur_kube::memory::MemoryCluster;
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{Answer, ClusterError, ServicePort};

    use crate::common::send;
    use crate::support::{TestApi, history_cluster};

    struct Case {
        path: &'static str,
        error: &'static str,
        right: &'static str,
        queries: usize,
    }

    const METRICS: &str = "metrics.proxy.zeabur.com";
    const LOGS: &str = "logs.proxy.zeabur.com";
    const QUESTIONS: &[Case] = &[
        Case {
            path: "services/deployment/web/metrics",
            error: "/samples/error",
            right: METRICS,
            queries: 4,
        },
        Case {
            path: "services/deployment/web/requests",
            error: "/points/error",
            right: METRICS,
            queries: 5,
        },
        Case {
            path: "uptime?url=https://shop.example.com",
            error: "/metricsError",
            right: METRICS,
            queries: 3,
        },
        Case {
            path: "uptime/history?url=https://shop.example.com",
            error: "/metricsError",
            right: METRICS,
            queries: 4,
        },
        Case {
            path: "services/deployment/web/logs/history",
            error: "/lines/error",
            right: LOGS,
            queries: 1,
        },
        Case {
            path: "services/deployment/web/logs/requests?search=%22%20%7C%20stream_context%20before%209%20%23",
            error: "/requests/error",
            right: LOGS,
            queries: 2,
        },
    ];

    #[derive(Default)]
    struct Store {
        queries: Mutex<Vec<String>>,
        delay: Duration,
    }

    impl Store {
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.queries.lock().unwrap())
        }
    }

    impl ServiceHttp for Store {
        fn get<'a>(&'a self, _: &'a ServicePort, port: u16, path: &'a str) -> BoxFuture<'a, Read> {
            let params: BTreeMap<_, _> =
                form_urlencoded::parse(path.split_once('?').unwrap().1.as_bytes())
                    .into_owned()
                    .collect();
            let query = &params["query"];
            self.queries.lock().unwrap().push(query.clone());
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
                    ("vector", json!([{"metric":{},"value":[1,"1"]}]))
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

    fn member(right: &Denied) -> Answer<'_, bool> {
        Box::pin(std::future::ready(Ok(right.verb == "get"
            && right.group == "proxy.zeabur.com"
            && matches!(right.resource.as_str(), "metrics" | "logs")
            && right.namespace.as_deref() == Some("a"))))
    }

    fn api(cluster: &MemoryCluster, store: &Arc<Store>, project_history: bool) -> axum::Router {
        TestApi::new(cluster)
            .with_settings(Settings {
                project_history,
                ..Settings::default()
            })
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
            let queries = store.take();
            assert_eq!(queries.len(), case.queries, "{}", case.path);
            for query in queries {
                let scope = if case.right == METRICS {
                    r#"namespace="a""#
                } else if case.path.contains("logs/requests") {
                    r#"KubernetesServiceNamespace:="a""#
                } else {
                    r#"{kubernetes.pod_namespace="a"}"#
                };
                assert!(query.contains(scope), "{query}");
            }

            let other = read(&enabled, "b", case).await;
            let error = other.pointer(case.error).unwrap();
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
    async fn the_service_right_works_with_or_without_project_history() {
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
                })
            });
            let rec = Recording::new(cluster);
            let store = Arc::new(Store::default());
            let app = TestApi::new(&rec)
                .with_settings(Settings {
                    project_history: enabled,
                    ..Settings::default()
                })
                .with_store_http(Arc::<Store>::clone(&store))
                .router();
            let body = read(&app, "a", &QUESTIONS[0]).await;
            assert_eq!(body["source"]["via"], "service-proxy");
            assert!(body["samples"]["items"].is_array(), "{body}");
            assert_eq!(store.take().len(), 4);
            assert_eq!(
                rec.calls()
                    .iter()
                    .filter(|s| s.as_str() == "review_access")
                    .count(),
                if enabled { 2 } else { 1 }
            );
        }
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
        assert!(store.take().len() > 1);
        assert_eq!(body["points"]["error"]["code"], 503, "{body}");
        assert_eq!(start.elapsed().as_secs(), 30);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_or_late_review_does_not_try_the_store_right() {
        let cluster = history_cluster(&["a"]);
        let store = Arc::new(Store::default());
        let app = api(&cluster, &store, true);
        read(&app, "a", &QUESTIONS[0]).await;
        assert!(!store.take().is_empty());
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
                })
            });
            let start = Instant::now();
            let body = read(&app, "a", &QUESTIONS[0]).await;
            assert_eq!(body["samples"]["error"]["code"], 403, "{body}");
            if late {
                assert_eq!(start.elapsed().as_secs(), 5);
            }
            assert!(store.take().is_empty());
        }
    }
}
