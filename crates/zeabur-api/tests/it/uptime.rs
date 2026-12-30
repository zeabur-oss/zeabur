//! Whether a project's domains answer: the probe that checks each, or the one to create, and what
//! the metrics store measured.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_core::problem::Status;
    use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::MemoryCluster;
    use zeabur_kube::{Cluster as _, Identity, NamespaceObjects, ServedResource};

    use crate::common::send;
    use crate::support::{TestApi, planned_and_applied};

    /// The end of a step of every range.
    const NOW: i64 = 1_800_000_000;
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const STORE: &str = "observability/vmsingle-vm-victoria-metrics-k8s-stack:8428";
    const SHOP: &str = "/api/v1/projects/shop/uptime?url=https%3A%2F%2Fshop.example.com%2F";
    const HISTORY: &str =
        "/api/v1/projects/shop/uptime/history?url=https%3A%2F%2Fshop.example.com%2F";

    fn now() -> Timestamp {
        Timestamp::from_second(NOW).unwrap()
    }

    fn params(path: &str) -> BTreeMap<String, String> {
        let (_, query) = path.split_once('?').unwrap();
        form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect()
    }

    fn answered(kind: &str, series: &Value) -> Value {
        json!({"status": "success", "data": {"resultType": kind, "result": [series]}})
    }

    /// `shop.example.com` answers now, and answered 99.5% of the checks.
    #[expect(clippy::unnecessary_wraps, reason = "a `ProxyAnswer`, which may fail")]
    fn store(path: &str) -> Result<Value, Status> {
        let params = params(path);
        let query = &params["query"];
        assert!(query.contains("{namespace=\"shop\"}"), "{query}");
        assert_eq!(params["time"], NOW.to_string(), "{query}");
        let value = if query.contains("probe_duration_seconds") {
            "0.182"
        } else if query.contains("avg_over_time") {
            "0.995"
        } else {
            "1"
        };
        let metric = json!({"instance": "https://shop.example.com"});
        Ok(answered(
            "vector",
            &json!({"metric": metric, "value": [NOW, value]}),
        ))
    }

    /// `shop.example.com` was checked for the last two days. It answered 502 for two minutes 30
    /// hours ago and three hours ago, and has not answered in time for the last two checks.
    fn history(path: &str) -> Value {
        let params = params(path);
        let query = &params["query"];
        assert!(
            query.contains("{namespace=\"shop\",instance=~\"https://shop[.]example[.]com/?\"}"),
            "{query}"
        );
        let number = |key: &str| params[key].parse::<i64>().unwrap();
        let (start, end, step) = (number("start"), number("end"), number("step"));
        let bad = |t: i64| {
            [30, 3]
                .iter()
                .any(|h| (0..2 * MINUTE).contains(&(t - NOW + h * HOUR)))
        };
        let slow = |t: i64| t > NOW - 2 * MINUTE;
        let value = |t: i64| match (step, query.as_str()) {
            (MINUTE, q) if q.contains("probe_http_status_code") => {
                (bad(t) || slow(t)).then_some(if bad(t) { "502" } else { "0" })
            }
            (MINUTE, q) if q.contains("probe_duration_seconds") => {
                (bad(t) || slow(t)).then_some(if bad(t) { "0.04" } else { "5.0003" })
            }
            (MINUTE, _) => Some(if bad(t) || slow(t) { "0" } else { "1" }),
            // No check of the last step got an answer.
            _ => (t < NOW).then_some("0.182"),
        };
        let values: Vec<Value> = (start..=end)
            .step_by(usize::try_from(step).unwrap())
            .filter(|&t| t > NOW - 48 * HOUR)
            .filter_map(|t| Some(json!([t, value(t)?])))
            .collect();
        answered(
            "matrix",
            &json!({"metric": {"namespace": "shop"}, "values": values}),
        )
    }

    #[expect(clippy::unnecessary_wraps, reason = "a `ProxyAnswer`, which may fail")]
    fn history_store(path: &str) -> Result<Value, Status> {
        Ok(history(path))
    }

    fn cluster(objects: Vec<Value>) -> MemoryCluster {
        let cluster = MemoryCluster::new(zeabur_kube::memory::State {
            identity: Identity {
                username: "dana".to_owned(),
                ..Identity::default()
            },
            namespaces: vec![
                serde_json::from_value(json!({"metadata": {"name": "shop",
                    "creationTimestamp": "2026-01-01T00:00:00Z",
                    "labels": {"zeabur.com/project": "true"}}}))
                .unwrap(),
            ],
            ..zeabur_kube::memory::State::default()
        });
        cluster.update(|s| {
            s.served.push(ServedResource {
                verbs: ["create", "delete", "get", "list", "watch"]
                    .map(str::to_owned)
                    .to_vec(),
                ..ServedResource::readable(
                    "operator.victoriametrics.com",
                    "v1beta1",
                    "vmprobes",
                    "VMProbe",
                    true,
                )
            });
            s.proxied.insert(STORE.to_owned(), store);
            for object in objects {
                s.dynamic.push(serde_json::from_value(object).unwrap());
            }
        });
        cluster
    }

    fn probe(name: &str, targets: &[&str]) -> Value {
        json!({"apiVersion": "operator.victoriametrics.com/v1beta1", "kind": "VMProbe",
               "metadata": {"name": name, "namespace": "shop", "resourceVersion": "3"},
               "spec": {"vmProberSpec": {"url": "blackbox:9115"},
                        "targets": {"static": {"targets": targets}}}})
    }

    async fn uptime(cluster: &MemoryCluster, path: &str) -> Value {
        let app = TestApi::new(cluster).with_clock(now).router();
        let (status, body) = send(&app, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn a_check_is_turned_on_with_the_object_the_answer_gives() {
        let cluster = cluster(Vec::new());
        let body = uptime(&cluster, SHOP).await;
        let domain = &body["domains"][0];
        assert_eq!(domain["url"], "https://shop.example.com");
        assert!(domain.get("check").is_none(), "{body}");

        let app = TestApi::new(&cluster).with_clock(now).router();
        let create = json!([{"op": "create", "object": domain["create"]}]);
        planned_and_applied(&app, "shop", create).await;

        let body = uptime(&cluster, SHOP).await;
        let domain = &body["domains"][0];
        assert_eq!(domain["check"]["object"]["name"], "shop.example.com");
        assert_eq!(domain["check"]["others"], json!([]));
        assert!(domain.get("create").is_none(), "{body}");
    }

    #[tokio::test]
    async fn a_domain_has_its_last_check_and_the_share_that_answered() {
        let body = uptime(&cluster(Vec::new()), SHOP).await;
        assert_eq!(
            body["domains"][0]["measured"],
            json!({"up": true, "duration": 0.182, "answered": 0.995})
        );
    }

    #[tokio::test]
    async fn the_history_has_the_outages_of_the_range_and_how_fast_each_step_was() {
        let at = |second: i64| Timestamp::from_second(second).unwrap().to_string();
        let outage = |hours: i64| {
            json!({"start": at(NOW - hours * HOUR), "end": at(NOW - hours * HOUR + 2 * MINUTE),
                "reason": {"type": "status", "status": 502}})
        };
        let ongoing = json!({"start": at(NOW - MINUTE), "reason": {"type": "timeout"}});
        let cluster = cluster(Vec::new());
        cluster.update(|s| {
            s.proxied.insert(STORE.to_owned(), history_store);
        });

        let day = uptime(&cluster, HISTORY).await;
        assert_eq!(day["url"], "https://shop.example.com");
        assert_eq!(day["step"], 300);
        assert_eq!(day["outages"], json!([ongoing, outage(3)]));
        assert_eq!(day["unchecked"], json!([]));
        let responses = day["responses"].as_array().unwrap();
        assert_eq!(responses.len(), 288);
        assert_eq!(
            responses[286..],
            [
                json!({"timestamp": at(NOW - 300), "seconds": 0.182}),
                json!({"timestamp": at(NOW)})
            ]
        );

        // The checks began two days ago: each step has its place, the time before no gap.
        let week = uptime(&cluster, &format!("{HISTORY}&range=7d")).await;
        assert_eq!(week["step"], 1800);
        assert_eq!(week["outages"], json!([ongoing, outage(3), outage(30)]));
        assert_eq!(week["unchecked"], json!([]));
        let responses = week["responses"].as_array().unwrap();
        assert_eq!(responses.len(), 336);
        assert_eq!(
            responses[0],
            json!({"timestamp": at(NOW - 7 * 24 * HOUR + 1800)})
        );
    }

    #[tokio::test]
    async fn without_a_store_the_history_says_so() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| s.proxied.clear());
        let body = uptime(&cluster, HISTORY).await;
        assert_eq!(body["metricsError"]["code"], 404, "{body}");
        assert_eq!(body["responses"], json!([]));
        assert_eq!(body["outages"], json!([]));
    }

    #[tokio::test]
    async fn the_history_is_of_one_url_over_a_day_or_a_week() {
        let app = TestApi::new(&cluster(Vec::new())).router();
        for query in [
            "",
            "?url=https%3A%2F%2Fa.example.com&url=https%3A%2F%2Fb.example.com",
            "?url=https%3A%2F%2Fa.example.com&range=1h",
        ] {
            let path = format!("/api/v1/projects/shop/uptime/history{query}");
            let (status, _) = send(&app, "GET", &path, None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        }
    }

    /// The Ingress `name` of the shop, for `hosts`.
    fn ingress(name: &str, hosts: &[&str]) -> Ingress {
        let rules: Vec<Value> = hosts
            .iter()
            .map(|host| {
                json!({"host": host, "http": {"paths": [{"path": "/", "pathType": "Prefix",
                    "backend": {"service": {"name": "web", "port": {"number": 80}}}}]}})
            })
            .collect();
        serde_json::from_value(json!({
            "metadata": {"name": name, "namespace": "shop", "uid": name,
                "resourceVersion": "5", "generation": 1},
            "spec": {"rules": rules}
        }))
        .unwrap()
    }

    /// A shop whose Ingresses have these hosts, with a check for `shop.example.com` and a probe
    /// a person wrote.
    fn checked_shop(ingresses: Vec<Ingress>) -> MemoryCluster {
        let url = "https://shop.example.com";
        let ours = zeabur_modules::blackbox_exporter::probe("shop", "shop.example.com", url);
        let mut ours = serde_json::to_value(ours).unwrap();
        ours["metadata"]["namespace"] = json!("shop");
        ours["metadata"]["resourceVersion"] = json!("3");
        ours["metadata"]["uid"] = json!("u-shop.example.com");
        let cluster = cluster(vec![ours, probe("mine", &[url])]);
        cluster.update(|s| {
            let shop = NamespaceObjects {
                namespace: "shop".to_owned(),
                ingresses,
                ..NamespaceObjects::default()
            };
            s.objects.insert("shop".to_owned(), shop);
        });
        cluster
    }

    async fn probes(cluster: &MemoryCluster) -> Vec<String> {
        cluster
            .list_objects(
                &zeabur_modules::blackbox_exporter::PROBES.resource(),
                Some("shop"),
            )
            .await
            .unwrap()
            .into_iter()
            .flatten()
            .filter_map(|object| object.metadata.name)
            .collect()
    }

    #[tokio::test]
    async fn a_domain_that_goes_takes_its_check_along() {
        let route = json!({"kind": "Ingress", "name": "web"});
        let removed =
            json!([{"op": "removeDomain", "route": route, "hostname": "shop.example.com"}]);
        let deleted = json!([{"op": "delete", "name": "web", "resource":
            {"group": "networking.k8s.io", "version": "v1", "resource": "ingresses"}}]);
        let hosts = ["shop.example.com", "www.example.com"];
        // The request may name the check too.
        let mut both = deleted.as_array().unwrap().clone();
        both.push(
            json!({"op": "delete", "name": "shop.example.com", "resource":
            {"group": "operator.victoriametrics.com", "version": "v1beta1",
             "resource": "vmprobes"}}),
        );
        for change in [&removed, &deleted, &Value::from(both)] {
            let cluster = checked_shop(vec![ingress("web", &hosts)]);
            let app = TestApi::new(&cluster).with_clock(now).router();
            planned_and_applied(&app, "shop", change.clone()).await;
            assert_eq!(probes(&cluster).await, ["mine"], "{change}");
        }

        let cluster = checked_shop(vec![ingress("web", &hosts)]);
        let recorded = zeabur_kube::recording::Recording::new(cluster);
        let app = TestApi::new(&recorded).with_clock(now).router();
        let path = "/api/v1/projects/shop/plan";
        let request = json!({"changes": removed});
        let (status, planned) = send(&app, "POST", path, Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(planned["objects"].as_array().unwrap().len(), 2, "{planned}");
        assert_eq!(recorded.tally()["namespace_objects shop"], 1);

        // Another route still has the host.
        let cluster = checked_shop(vec![ingress("web", &hosts), ingress("api", &hosts)]);
        let app = TestApi::new(&cluster).with_clock(now).router();
        planned_and_applied(&app, "shop", removed).await;
        assert_eq!(probes(&cluster).await.len(), 2);
    }

    /// Given a check that does not read, removing its domain fails and names it: its alert would
    /// fire for ever. A probe a person wrote that does not read is not in the way.
    #[tokio::test]
    async fn a_check_that_does_not_read_is_not_left_behind_unsaid() {
        let request = json!({"changes": [{"op": "removeDomain", "hostname": "shop.example.com",
            "route": {"kind": "Ingress", "name": "web"}}]});
        for (odd, expected) in [
            ("shop.example.com", StatusCode::UNPROCESSABLE_ENTITY),
            ("mine", StatusCode::OK),
        ] {
            let cluster = checked_shop(vec![ingress("web", &["shop.example.com"])]);
            cluster.update(|s| {
                let probe = s
                    .dynamic
                    .iter_mut()
                    .find(|o| o.metadata.name.as_deref() == Some(odd))
                    .unwrap();
                probe.data["spec"]["targets"] = json!("shop.example.com");
            });
            let app = TestApi::new(&cluster).with_clock(now).router();
            let path = "/api/v1/projects/shop/plan";
            let (status, answer) = send(&app, "POST", path, Some(&request)).await;
            assert_eq!(status, expected, "{answer}");
            assert_eq!(
                answer["detail"]
                    .as_str()
                    .is_some_and(|d| d.contains("\"shop.example.com\" is invalid")),
                expected != StatusCode::OK,
                "{answer}"
            );

            // The request may delete the check itself.
            let mut both = request.clone();
            both["changes"].as_array_mut().unwrap().push(
                json!({"op": "delete", "name": odd, "resource":
                {"group": "operator.victoriametrics.com", "version": "v1beta1",
                 "resource": "vmprobes"}}),
            );
            let (status, answer) = send(&app, "POST", path, Some(&both)).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
        }
    }

    #[tokio::test]
    async fn a_renamed_domain_is_checked_at_its_new_name() {
        let cluster = checked_shop(vec![ingress("web", &["shop.example.com"])]);
        let app = TestApi::new(&cluster).with_clock(now).router();
        let rename = json!([{"op": "renameDomain", "from": "shop.example.com",
            "to": "store.example.com", "route": {"kind": "Ingress", "name": "web"}}]);
        planned_and_applied(&app, "shop", rename).await;
        let mut names = probes(&cluster).await;
        names.sort();
        assert_eq!(names, ["mine", "store.example.com"]);
        let path = "/api/v1/projects/shop/uptime?url=https%3A%2F%2Fstore.example.com";
        let body = uptime(&cluster, path).await;
        assert_eq!(
            body["domains"][0]["check"]["object"]["name"],
            "store.example.com"
        );
    }

    /// Given a renamed domain whose check is not moved yet, when what is left is planned, then the
    /// new check is created before the old one, which says what to check, is deleted.
    #[tokio::test]
    async fn a_rename_that_stopped_before_its_check_still_moves_it() {
        let cluster = checked_shop(vec![ingress("web", &["shop.example.com"])]);
        let app = TestApi::new(&cluster).with_clock(now).router();
        let changes = json!([{"op": "renameDomain", "from": "shop.example.com",
            "to": "store.example.com", "route": {"kind": "Ingress", "name": "web"}}]);
        let path = "/api/v1/projects/shop/plan";
        let (_, planned) = send(&app, "POST", path, Some(&json!({"changes": changes}))).await;
        let resume: Vec<Value> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                json!({"target": o["target"], "uid": o["uid"],
                    "deletes": o["write"]["type"] == "delete",
                    "done": o["target"]["kind"] == "Ingress"})
            })
            .collect();
        cluster.update(|s| {
            let ingresses = &mut s.objects.get_mut("shop").unwrap().ingresses;
            *ingresses = vec![ingress("web", &["store.example.com"])];
        });
        let request = json!({"changes": changes, "resume": resume});
        let (status, left) = send(&app, "POST", path, Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{left}");
        let writes: Vec<(&Value, &Value)> = left["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (&o["target"]["name"], &o["write"]["type"]))
            .collect();
        assert_eq!(
            writes,
            [
                (&json!("store.example.com"), &json!("create")),
                (&json!("shop.example.com"), &json!("delete"))
            ]
        );
    }

    /// Someone else's probe has the name the check would get.
    #[tokio::test]
    async fn a_domain_is_renamed_to_a_host_with_a_probe_of_its_own() {
        let cluster = checked_shop(vec![ingress("web", &["shop.example.com"])]);
        let taken = probe("store.example.com", &["https://store.example.com/health"]);
        cluster.update(|s| {
            s.dynamic
                .push(serde_json::from_value(taken.clone()).unwrap());
        });
        let app = TestApi::new(&cluster).with_clock(now).router();
        let rename = json!([{"op": "renameDomain", "from": "shop.example.com",
            "to": "store.example.com", "route": {"kind": "Ingress", "name": "web"}}]);
        planned_and_applied(&app, "shop", rename).await;
        let mut names = probes(&cluster).await;
        names.sort();
        assert_eq!(names, ["mine", "store.example.com"]);
    }

    /// A person wrote this one, for two sites and with a `/` at the end.
    #[tokio::test]
    async fn a_probe_that_checks_more_names_the_other_urls() {
        let cluster = cluster(vec![probe(
            "sites",
            &["https://shop.example.com/", "https://blog.example.com"],
        )]);
        let body = uptime(&cluster, SHOP).await;
        let check = &body["domains"][0]["check"];
        assert_eq!(check["object"]["name"], "sites", "{body}");
        assert_eq!(check["others"], json!(["https://blog.example.com"]));
    }

    #[tokio::test]
    async fn without_the_kind_there_is_nothing_to_create() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| s.served.clear());
        let body = uptime(&cluster, SHOP).await;
        assert_eq!(body["error"]["code"], 404, "{body}");
        assert!(body["domains"][0].get("create").is_none(), "{body}");
    }

    #[tokio::test]
    async fn only_an_http_url_can_be_asked_about() {
        let app = TestApi::new(&cluster(Vec::new())).router();
        let path = "/api/v1/projects/shop/uptime?url=file%3A%2F%2F%2Fetc%2Fpasswd";
        let (status, _) = send(&app, "GET", path, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
