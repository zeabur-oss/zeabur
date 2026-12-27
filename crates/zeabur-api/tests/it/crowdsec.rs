//! Whom CrowdSec blocks, whether it works, and letting an address through.

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
    use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    const DECISIONS: &str = "crowdsec/crowdsec-lapi-1 cscli decisions list --limit 100 -o json";
    const ALERTS: &str = "crowdsec/crowdsec-lapi-1 cscli alerts list --limit 20 -o json";
    const BOUNCERS: &str = "crowdsec/crowdsec-lapi-1 cscli bouncers list -o json";
    const METRICS: &str = "crowdsec/crowdsec-agent-1 cscli metrics show acquisition -o json";

    fn pod(name: &str, part: &str, node: &str, ready: bool) -> Value {
        json!({
            "metadata": {"name": name, "labels": {"k8s-app": "crowdsec", "type": part}},
            "spec": {"nodeName": node, "containers": [{"name": format!("crowdsec-{part}")}]},
            "status": {"containerStatuses": [{
                "name": format!("crowdsec-{part}"), "ready": ready, "restartCount": 0,
                "image": "", "imageID": ""}]}
        })
    }

    fn pods(namespace: &str, list: Vec<Value>) -> NamespaceObjects {
        NamespaceObjects {
            namespace: namespace.to_owned(),
            pods: list
                .into_iter()
                .map(|p| {
                    let mut pod: Pod = serde_json::from_value(p).unwrap();
                    pod.metadata.namespace = Some(namespace.to_owned());
                    pod
                })
                .collect(),
            ..NamespaceObjects::default()
        }
    }

    fn alert(address: &str, scenario: &str, decisions: &Value) -> Value {
        json!({
            "id": 1, "scenario": scenario, "created_at": "2026-12-20T08:00:00Z",
            "source": {"scope": "Ip", "value": address, "cn": "NL"},
            "events": [{"meta": []}], "decisions": decisions
        })
    }

    fn decision(address: &str, scenario: &str, duration: &str) -> Value {
        json!({"id": 1, "origin": "crowdsec", "type": "ban", "scope": "Ip", "value": address,
            "scenario": scenario, "duration": duration, "simulated": false})
    }

    fn cluster(lapi_ready: bool, enabled: bool, reads: u64, pulled: &str) -> MemoryCluster {
        let middleware = json!({
            "apiVersion": "traefik.io/v1alpha1", "kind": "Middleware",
            "metadata": {"name": "bouncer", "namespace": "crowdsec"},
            "spec": {"plugin": {"crowdsec-bouncer": {"enabled": enabled}}}
        });
        let blocked = json!([
            alert(
                "203.0.113.7",
                "crowdsecurity/http-probing",
                &json!([
                    decision("203.0.113.7", "crowdsecurity/http-probing", "3h59m12s"),
                    decision("203.0.113.9", "crowdsecurity/http-probing", "-5s")
                ])
            ),
            alert(
                "203.0.113.7",
                "crowdsecurity/http-bf-wordpress_bf",
                &json!([decision(
                    "203.0.113.7",
                    "crowdsecurity/http-bf-wordpress_bf",
                    "1h0m0s"
                )])
            ),
        ]);
        MemoryCluster::new(State {
            objects: [
                ("crowdsec".to_owned(), pods("crowdsec", vec![
                    pod("crowdsec-lapi-1", "lapi", "a", lapi_ready),
                    pod("crowdsec-agent-1", "agent", "a", true),
                    // Traefik does not run on this node.
                    pod("crowdsec-agent-2", "agent", "b", false),
                ])),
                ("traefik".to_owned(), pods("traefik", vec![
                    json!({"metadata": {"name": "traefik-1"}, "spec": {"nodeName": "a", "containers": []}}),
                ])),
            ]
            .into(),
            dynamic: vec![serde_json::from_value(middleware).unwrap()],
            served: vec![ServedResource::readable(
                "traefik.io", "v1alpha1", "middlewares", "Middleware", true)],
            stream_output: [
                ("crowdsec/crowdsec-lapi-1".to_owned(), b"[]".to_vec()),
                (DECISIONS.to_owned(), blocked.to_string().into_bytes()),
                (ALERTS.to_owned(), json!([alert("203.0.113.7", "crowdsecurity/http-probing", &Value::Null)])
                    .to_string().into_bytes()),
                (BOUNCERS.to_owned(), json!([
                    {"name": "traefik", "type": "Crowdsec-Bouncer-Traefik-Plugin", "revoked": false,
                        "last_pull": pulled},
                    {"name": "firewall", "type": "crowdsec-firewall-bouncer", "revoked": false,
                        "last_pull": Timestamp::now().to_string()},
                    {"name": "new", "type": "", "revoked": false, "last_pull": null}]).to_string().into_bytes()),
                (METRICS.to_owned(), json!({"acquisition":
                    {"file:/var/log/containers/traefik.log": {"reads": reads, "parsed": reads}}})
                    .to_string().into_bytes()),
            ]
            .into(),
            ..State::default()
        })
    }

    async fn state(cluster: &MemoryCluster) -> (StatusCode, Value) {
        send(
            &app(cluster),
            "GET",
            "/api/v1/cluster/components/crowdsec/state",
            None,
        )
        .await
    }

    async fn allow(cluster: &MemoryCluster, body: &Value) -> StatusCode {
        let path = "/api/v1/cluster/components/crowdsec/allow";
        send(&app(cluster), "POST", path, Some(body)).await.0
    }

    #[tokio::test]
    async fn an_address_is_blocked_once_with_every_reason_and_its_longest_time() {
        let now = Timestamp::now();
        let (status, answer) = state(&cluster(true, true, 42, &now.to_string())).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(
            answer["reading"],
            json!({"state": "works", "lines": 42, "nodes": 1, "answered": 1})
        );
        assert_eq!(answer["blocking"]["state"], "works");
        let blocked = answer["decisions"]["blocked"].as_array().unwrap();
        assert_eq!(blocked.len(), 1, "{answer}");
        assert_eq!(blocked[0]["address"], "203.0.113.7");
        assert_eq!(blocked[0]["country"], "NL");
        assert_eq!(
            blocked[0]["scenarios"],
            json!([
                "crowdsecurity/http-probing",
                "crowdsecurity/http-bf-wordpress_bf"
            ])
        );
        let until: Timestamp = blocked[0]["until"].as_str().unwrap().parse().unwrap();
        assert!(until > now + SignedDuration::from_hours(3), "{until}");
        assert_eq!(
            answer["decisions"]["attacks"][0]["at"],
            "2026-12-20T08:00:00Z"
        );
    }

    #[tokio::test]
    async fn one_parsed_line_is_enough() {
        let cluster = cluster(true, true, 145, &Timestamp::now().to_string());
        for (parsed, expected) in [(0, "notUnderstood"), (1, "works")] {
            let metrics = json!({"acquisition": {"traefik": {"reads": 145, "parsed": parsed}}});
            cluster.update(|s| {
                s.stream_output
                    .insert(METRICS.to_owned(), metrics.to_string().into_bytes());
            });
            assert_eq!(state(&cluster).await.1["reading"]["state"], expected);
        }
    }

    fn add_traefik(s: &mut State, node: &str) {
        let traefik = s.objects.get_mut("traefik").unwrap();
        let mut second = traefik.pods[0].clone();
        second.metadata.name = Some("traefik-2".to_owned());
        second.spec.as_mut().unwrap().node_name = Some(node.to_owned());
        traefik.pods.push(second);
    }

    #[tokio::test]
    async fn only_one_of_two_agents_parses_a_line() {
        let cluster = cluster(true, true, 1, &Timestamp::now().to_string());
        cluster.update(|s| {
            add_traefik(s, "b");
            let second = pod("crowdsec-agent-2", "agent", "b", true);
            s.objects.get_mut("crowdsec").unwrap().pods[2] =
                serde_json::from_value(second).unwrap();
            let metrics = json!({"acquisition": {"traefik": {"reads": 145}}});
            s.stream_output.insert(
                METRICS.replace("agent-1", "agent-2"),
                metrics.to_string().into_bytes(),
            );
        });
        assert_eq!(state(&cluster).await.1["reading"]["state"], "works");
    }

    #[tokio::test]
    async fn every_agent_is_asked_and_the_answer_says_how_many_did() {
        let agents: Vec<_> = (1..=13).map(|n| (n, format!("node-{n}"))).collect();
        let cluster = cluster(true, true, 1, &Timestamp::now().to_string());
        let answer = |pod: i32| {
            let command = format!("crowdsec/agent-{pod} cscli metrics show acquisition -o json");
            let metrics = json!({"acquisition": {"traefik": {"reads": 1, "parsed": 1}}});
            (command, metrics.to_string().into_bytes())
        };
        cluster.update(|s| {
            let mut crowdsec = vec![pod("crowdsec-lapi-1", "lapi", "node-1", true)];
            crowdsec.extend(
                agents
                    .iter()
                    .map(|(n, node)| pod(&format!("agent-{n}"), "agent", node, true)),
            );
            let traefik = agents.iter().map(|(n, node)| {
                json!({"metadata": {"name": format!("traefik-{n}")},
                       "spec": {"nodeName": node, "containers": []}})
            });
            s.objects
                .insert("traefik".to_owned(), pods("traefik", traefik.collect()));
            s.objects
                .insert("crowdsec".to_owned(), pods("crowdsec", crowdsec));
            // Every agent but one answers.
            s.stream_output
                .extend((1..=13).filter(|n| *n != 9).map(answer));
        });
        let some = state(&cluster).await.1;
        assert_eq!(some["reading"]["state"], "unknown", "{some}");
        assert_eq!(some["reading"]["answered"], 12);
        assert_eq!(some["reading"]["nodes"], 13);

        cluster.update(|s| s.stream_output.extend([answer(9)]));
        let all = state(&cluster).await.1;
        assert_eq!(all["reading"]["state"], "works", "{all}");
        assert_eq!(all["reading"]["lines"], 13);
    }

    #[tokio::test]
    async fn the_step_that_stopped_is_named() {
        let now = Timestamp::now();
        let old = (now - SignedDuration::from_mins(30)).to_string();
        let now = now.to_string();
        let quiet = state(&cluster(true, true, 0, &old)).await.1;
        assert_eq!(quiet["reading"]["state"], "waiting");
        assert_eq!(quiet["blocking"]["state"], "stopped");
        let recording = state(&cluster(true, false, 1, &now)).await.1;
        assert_eq!(recording["blocking"]["state"], "off");
        let (status, down) = state(&cluster(false, true, 1, &now)).await;
        assert_eq!(status, StatusCode::OK, "{down}");
        assert_eq!(down["decisions"], Value::Null);
        assert_eq!(down["blocking"]["state"], "unknown");
    }

    #[tokio::test]
    async fn a_traefik_without_an_agent_on_its_node_is_not_read() {
        let cluster = cluster(true, true, 42, &Timestamp::now().to_string());
        cluster.update(|s| add_traefik(s, "c"));
        assert_eq!(state(&cluster).await.1["reading"]["state"], "stopped");
    }

    #[tokio::test]
    async fn without_exec_the_answer_names_the_right_not_an_empty_list() {
        let cluster = cluster(true, true, 1, &Timestamp::now().to_string());
        cluster.update(|s| {
            s.exec_refused.insert("crowdsec/crowdsec-lapi-1".to_owned());
        });
        let (status, answer) = state(&cluster).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(answer["denied"]["resource"], "pods/exec", "{answer}");
    }

    #[tokio::test]
    async fn a_command_that_fails_with_a_long_error_is_answered_with_it() {
        let cluster = cluster(true, true, 1, &Timestamp::now().to_string());
        cluster.update(|s| {
            let error = b"level=fatal msg=\"unable to open database file\"\n".repeat(4000);
            s.stream_error.insert(DECISIONS.to_owned(), error);
        });
        let (_, answer) = tokio::time::timeout(Duration::from_secs(5), state(&cluster))
            .await
            .expect("the exec stream hangs");
        assert!(
            answer.to_string().contains("unable to open database file"),
            "{answer}"
        );
    }

    #[tokio::test]
    async fn a_failed_renewal_restores_the_exception_or_reports_its_loss() {
        let path = "/api/v1/cluster/components/crowdsec/allow";
        let pod = "crowdsec/crowdsec-lapi-1";
        let add = "cscli allowlists add zeabur 203.0.113.7 -d";
        let body = json!({"address": "203.0.113.7", "comment": "new"});
        for (expiration, duration, lost) in [
            ("2026-12-20T09:02:03Z", " -e 3723s", false),
            ("0001-01-01T00:00:00.000Z", "", true),
        ] {
            let cluster = cluster(true, true, 1, "2026-12-20T08:00:00Z");
            let restore = format!("{add} office{duration}");
            cluster.update(|s| {
                let lists = json!([{"name": "zeabur", "items": [{"value": "203.0.113.7",
                    "description": "office", "expiration": expiration}]}]);
                s.stream_output.insert(
                    format!("{pod} cscli allowlists list -o json"),
                    lists.to_string().into_bytes(),
                );
                s.stream_error
                    .insert(format!("{pod} {add} new"), b"write failed".to_vec());
                if lost {
                    s.stream_error
                        .insert(format!("{pod} {restore}"), b"still down".to_vec());
                }
            });
            let app = crate::support::TestApi::new(&cluster)
                .with_clock(|| "2026-12-20T08:00:00Z".parse().unwrap())
                .router();
            let (status, answer) = send(&app, "POST", path, Some(&body)).await;
            assert_eq!(status, StatusCode::CONFLICT, "{answer}");
            cluster.update(|s| {
                assert_eq!(s.streams.last().unwrap().1.join(" "), restore);
            });
            if lost {
                assert_eq!(answer["summary"]["key"], "crowdsec.exceptionLost");
                assert_eq!(answer["summary"]["params"]["address"], "203.0.113.7");
            } else {
                assert_eq!(answer["detail"], "write failed");
            }
        }
    }

    #[tokio::test]
    async fn an_address_let_through_is_allowlisted_before_its_decisions_go() {
        let cluster = cluster(true, true, 1, &Timestamp::now().to_string());
        let body = json!({"address": "203.0.113.7", "comment": "-e the office", "days": 30});
        assert_eq!(allow(&cluster, &body).await, StatusCode::NO_CONTENT);
        let mut ran = Vec::new();
        cluster.update(|s| ran = s.streams.iter().map(|(_, c)| c.join("|")).collect());
        assert_eq!(
            ran,
            [
                "cscli|allowlists|list|-o|json",
                "cscli|allowlists|create|zeabur|-d|Addresses let through in Zeabur",
                "cscli|allowlists|add|zeabur|203.0.113.7|-d|-e the office|-e|720h",
                "cscli|decisions|delete|--ip|203.0.113.7",
            ]
        );
        let all = json!({"address": "--all"});
        assert_eq!(allow(&cluster, &all).await, StatusCode::BAD_REQUEST);
    }
}
