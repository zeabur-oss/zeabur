//! The attacks that CrowdSec saw on a project's hosts.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
    use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};

    use crate::common::send;
    use crate::support::TestApi;

    /// `timeout` ends the command in the Pod when Zeabur no longer waits.
    const ATTACKS: &str = "crowdsec/crowdsec-lapi-1 timeout -s KILL 20 \
         cscli alerts list --since 7d --limit 100 -o json";

    const BOUNCERS: &str = "crowdsec/crowdsec-lapi-1 cscli bouncers list -o json";

    fn now() -> Timestamp {
        "2026-12-26T08:00:00Z".parse().unwrap()
    }

    fn alert(address: &str, at: &str, hosts: &[&str], decisions: &Value) -> Value {
        let events: Vec<Value> = hosts
            .iter()
            .map(|host| {
                json!({"timestamp": at, "meta": [
                    {"key": "source_ip", "value": address}, {"key": "target_fqdn", "value": host}]})
            })
            .collect();
        json!({"id": 1, "scenario": format!("crowdsecurity/{address}"), "created_at": at,
            "source": {"scope": "Ip", "value": address, "cn": "NL"}, "events": events,
            "decisions": decisions})
    }

    fn ban(simulated: bool) -> Value {
        json!([{"id": 1, "origin": "crowdsec", "type": "ban", "scope": "Ip", "value": "",
            "scenario": "", "duration": "-20h0m0s", "simulated": simulated}])
    }

    fn pulled(at: &Value) -> Vec<u8> {
        json!([
            {"name": "traefik", "type": "Crowdsec-Bouncer-Traefik-Plugin", "revoked": false,
                "last_pull": at},
            {"name": "firewall", "type": "crowdsec-firewall-bouncer", "revoked": false,
                "last_pull": now().to_string()}
        ])
        .to_string()
        .into_bytes()
    }

    fn cluster(blocks: bool, alerts: &Value) -> MemoryCluster {
        let pod: Pod = serde_json::from_value(json!({
            "metadata": {"name": "crowdsec-lapi-1", "namespace": "crowdsec",
                "labels": {"k8s-app": "crowdsec", "type": "lapi"}},
            "spec": {"containers": [{"name": "lapi"}]},
            "status": {"containerStatuses": [{"name": "lapi", "ready": true, "restartCount": 0,
                "image": "", "imageID": ""}]}
        }))
        .unwrap();
        let rule = |host: &str| json!({"host": host});
        let ingress: Ingress = serde_json::from_value(json!({
            "metadata": {"name": "shop", "namespace": "shop"},
            "spec": {"rules": [rule("shop.example.com"), rule("*.example.com")]}
        }))
        .unwrap();
        let route = json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
            "metadata": {"name": "api", "namespace": "shop"},
            "spec": {"hostnames": ["api.example.net"]}
        });
        let middleware = json!({
            "apiVersion": "traefik.io/v1alpha1", "kind": "Middleware",
            "metadata": {"name": "bouncer", "namespace": "crowdsec"},
            "spec": {"plugin": {"crowdsec-bouncer": {"enabled": blocks}}}
        });
        let crowdsec = NamespaceObjects {
            namespace: "crowdsec".to_owned(),
            pods: vec![pod],
            ..NamespaceObjects::default()
        };
        let shop = NamespaceObjects {
            namespace: "shop".to_owned(),
            ingresses: vec![ingress],
            ..NamespaceObjects::default()
        };
        let served = |group: &str, version: &str, resource: &str, kind: &str| {
            ServedResource::readable(group, version, resource, kind, true)
        };
        MemoryCluster::new(State {
            objects: [("crowdsec".to_owned(), crowdsec), ("shop".to_owned(), shop)].into(),
            dynamic: vec![
                serde_json::from_value(route).unwrap(),
                serde_json::from_value(middleware).unwrap(),
            ],
            served: vec![
                served("gateway.networking.k8s.io", "v1", "httproutes", "HTTPRoute"),
                served("traefik.io", "v1alpha1", "middlewares", "Middleware"),
            ],
            stream_output: [
                (ATTACKS.to_owned(), alerts.to_string().into_bytes()),
                (BOUNCERS.to_owned(), pulled(&json!(now().to_string()))),
            ]
            .into(),
            ..State::default()
        })
    }

    async fn attacks(cluster: &MemoryCluster) -> (StatusCode, Value) {
        let app = TestApi::new(cluster).with_clock(now).router();
        send(&app, "GET", "/api/v1/projects/shop/attacks", None).await
    }

    #[tokio::test]
    async fn each_host_has_the_addresses_that_were_blocked_and_those_only_recorded() {
        let shop = ["shop.example.com"];
        let alerts = json!([
            alert("192.0.2.1", "2026-12-26T07:00:00Z", &shop, &Value::Null),
            alert("192.0.2.2", "2026-12-26T06:00:00Z", &shop, &ban(true)),
            alert(
                "192.0.2.3",
                "2026-12-26T05:00:00Z",
                &["shop.example.com", "api.example.net", "shop.example.com"],
                &ban(false)
            ),
            // The same address again, and one that was recorded first and blocked later.
            alert("192.0.2.3", "2026-12-26T04:00:00Z", &shop, &ban(false)),
            alert("192.0.2.3", "2026-12-26T03:00:00Z", &shop, &Value::Null),
            alert(
                "192.0.2.4",
                "2026-12-26T02:00:00Z",
                &["another.example.org"],
                &ban(false)
            ),
            // Traefik's plain access log has no host.
            alert("192.0.2.5", "2026-12-26T01:00:00Z", &[], &ban(false)),
        ]);
        let api = json!({"host": "api.example.net", "blocked": 1, "recorded": 0,
            "latest": {"scenario": "crowdsecurity/192.0.2.3", "at": "2026-12-26T05:00:00Z"}});
        let shop = |blocked: u32, recorded: u32| {
            json!({"host": "shop.example.com", "blocked": blocked, "recorded": recorded,
                "latest": {"scenario": "crowdsecurity/192.0.2.1", "at": "2026-12-26T07:00:00Z"}})
        };
        assert_eq!(
            attacks(&cluster(true, &alerts)).await,
            (
                StatusCode::OK,
                json!({"id": "projects/shop/attacks", "hosts": [api, shop(1, 2)]})
            )
        );
        // CrowdSec still decides while Traefik does not follow.
        let (_, off) = attacks(&cluster(false, &alerts)).await;
        assert_eq!(off["hosts"][1], shop(0, 3));
    }

    /// Traefik turns an address away only once it has asked CrowdSec whom to block.
    #[tokio::test]
    async fn an_address_is_blocked_only_once_traefik_asked_after_the_attack() {
        let shop = ["shop.example.com"];
        let alerts = json!([
            alert("192.0.2.1", "2026-12-26T07:00:00Z", &shop, &ban(false)),
            alert("192.0.2.2", "2026-12-26T05:00:00Z", &shop, &ban(false)),
        ]);
        let cluster = cluster(true, &alerts);
        for (last_pull, blocked) in [
            (json!(null), 0),
            (json!("2026-12-26T04:00:00Z"), 0),
            (json!("2026-12-26T06:00:00Z"), 1),
            (json!("2026-12-26T07:01:00Z"), 2),
        ] {
            cluster.update(|s| {
                s.stream_output
                    .insert(BOUNCERS.to_owned(), pulled(&last_pull));
            });
            let (status, answer) = attacks(&cluster).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            let host = &answer["hosts"][0];
            assert_eq!(
                (&host["blocked"], &host["recorded"]),
                (&json!(blocked), &json!(2 - blocked)),
                "{last_pull}"
            );
        }
    }

    #[tokio::test]
    async fn the_answer_names_the_host_of_the_route_and_never_what_the_client_wrote() {
        let at = "2026-12-26T07:00:00Z";
        let long = format!("{}example.com", "a.".repeat(200));
        let alerts = json!([
            alert("192.0.2.1", at, &["SHOP.example.com."], &ban(false)),
            alert("192.0.2.2", at, &["<script>.example.com"], &ban(false)),
            alert(
                "192.0.2.3",
                at,
                &["a.b.example.com", ".example.com", &long, ""],
                &ban(false)
            ),
        ]);
        let (status, body) = attacks(&cluster(true, &alerts)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let hosts: Vec<_> = body["hosts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| (h["host"].as_str().unwrap(), h["blocked"].as_u64().unwrap()))
            .collect();
        assert_eq!(hosts, [("*.example.com", 1), ("shop.example.com", 1)]);
    }

    #[tokio::test]
    async fn since_is_given_only_when_attacks_of_the_seven_days_were_left_out() {
        let full = |oldest: &str, count: usize| {
            let mut alerts =
                vec![alert("192.0.2.1", "2026-12-26T07:00:00Z", &[], &Value::Null); count - 1];
            alerts.push(alert("192.0.2.1", oldest, &[], &Value::Null));
            cluster(true, &json!(alerts))
        };
        for (cluster, since) in [
            (
                full("2026-12-24T07:00:00Z", 100),
                json!("2026-12-24T07:00:00Z"),
            ),
            (full("2026-12-24T07:00:00Z", 99), Value::Null),
            (full("2026-12-19T07:59:59Z", 100), Value::Null),
        ] {
            let (status, body) = attacks(&cluster).await;
            assert_eq!((status, &body["since"]), (StatusCode::OK, &since));
        }
    }

    #[tokio::test]
    async fn an_answer_that_is_not_whole_is_an_error_and_not_an_empty_list() {
        let whole = cluster(true, &json!([]));
        assert_eq!(
            attacks(&whole).await,
            (
                StatusCode::OK,
                json!({"id": "projects/shop/attacks", "hosts": []})
            )
        );
        let answers = |output: Vec<u8>| {
            whole.update(|s| {
                s.stream_output.insert(ATTACKS.to_owned(), output);
            });
        };
        // Whole JSON, but longer than is read.
        let mut padded = b"[]".to_vec();
        padded.resize(16 * 1024 * 1024 + 1, b' ');
        for output in [b"[{\"scenario\": \"crowd".to_vec(), Vec::new(), padded] {
            answers(output);
            let (status, body) = attacks(&whole).await;
            assert_eq!(status, StatusCode::CONFLICT, "{body}");
        }
        answers(b"[]".to_vec());
        whole.update(|s| {
            s.stream_error
                .insert(ATTACKS.to_owned(), b"unable to list alerts".to_vec());
        });
        let (status, body) = attacks(&whole).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(body.to_string().contains("unable to list alerts"), "{body}");
    }

    #[tokio::test]
    async fn crowdsec_that_is_down_is_an_error_and_one_that_is_absent_is_not_found() {
        let cluster = cluster(true, &json!([]));
        cluster.update(|s| {
            let pod = &mut s.objects.get_mut("crowdsec").unwrap().pods[0];
            let statuses = pod.status.as_mut().unwrap().container_statuses.as_mut();
            statuses.unwrap()[0].ready = false;
        });
        assert_eq!(attacks(&cluster).await.0, StatusCode::CONFLICT);
        cluster.update(|s| {
            s.objects.remove("crowdsec");
        });
        assert_eq!(attacks(&cluster).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn what_the_person_may_not_read_is_a_refusal() {
        let alerts = json!([alert(
            "192.0.2.1",
            "2026-12-26T07:00:00Z",
            &["shop.example.com"],
            &ban(false)
        )]);
        let no_exec = cluster(true, &alerts);
        no_exec.update(|s| {
            s.exec_refused.insert("crowdsec/crowdsec-lapi-1".to_owned());
        });
        let (status, body) = attacks(&no_exec).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["denied"]["resource"], "pods/exec", "{body}");

        let no_routes = cluster(true, &alerts);
        no_routes.update(|s| {
            let ingresses = "ingresses.networking.k8s.io".to_owned();
            s.forbidden_in_namespaces.insert(ingresses.clone());
            s.forbidden_resources.insert(ingresses);
        });
        let (status, body) = attacks(&no_routes).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }
}
