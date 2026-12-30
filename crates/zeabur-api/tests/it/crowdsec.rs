//! Whom CrowdSec blocks, whether it works, and letting an address through.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
    use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};

    use crate::common::send;
    use crate::support::{fixed_app as app, now as clock};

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
                        "last_pull": clock().to_string()},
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
        let now = clock();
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
        assert_eq!(
            until,
            now + SignedDuration::from_secs(3 * 3600 + 59 * 60 + 12)
        );
        assert_eq!(
            answer["decisions"]["attacks"][0]["at"],
            "2026-12-20T08:00:00Z"
        );
    }

    #[tokio::test]
    async fn one_parsed_line_is_enough() {
        let cluster = cluster(true, true, 145, &clock().to_string());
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
        let cluster = cluster(true, true, 1, &clock().to_string());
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
        let cluster = cluster(true, true, 1, &clock().to_string());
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
        let now = clock();
        let old = (now - SignedDuration::from_mins(30)).to_string();
        let now = now.to_string();
        let quiet = state(&cluster(true, true, 0, &old)).await.1;
        assert_eq!(quiet["reading"]["state"], "waiting");
        assert_eq!(quiet["blocking"]["state"], "stopped");
        let first = cluster(true, true, 1, &now);
        first.update(|s| {
            let bouncers = json!([{"name": "traefik", "type": "Crowdsec-Bouncer-Traefik-Plugin",
                "revoked": false, "last_pull": null}]);
            s.stream_output
                .insert(BOUNCERS.to_owned(), bouncers.to_string().into_bytes());
        });
        assert_eq!(state(&first).await.1["blocking"]["state"], "waiting");
        let recording = state(&cluster(true, false, 1, &now)).await.1;
        assert_eq!(recording["blocking"]["state"], "off");
        let (status, down) = state(&cluster(false, true, 1, &now)).await;
        assert_eq!(status, StatusCode::OK, "{down}");
        assert_eq!(down["decisions"], Value::Null);
        assert_eq!(down["blocking"]["state"], "unknown");
    }

    #[tokio::test]
    async fn a_traefik_without_an_agent_on_its_node_is_not_read() {
        let cluster = cluster(true, true, 42, &clock().to_string());
        cluster.update(|s| add_traefik(s, "c"));
        assert_eq!(state(&cluster).await.1["reading"]["state"], "stopped");
    }

    #[tokio::test]
    async fn without_exec_the_answer_names_the_right_not_an_empty_list() {
        let cluster = cluster(true, true, 1, &clock().to_string());
        cluster.update(|s| {
            s.exec_refused.insert("crowdsec/crowdsec-lapi-1".to_owned());
        });
        let (status, answer) = state(&cluster).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(answer["denied"]["resource"], "pods/exec", "{answer}");
    }

    #[tokio::test]
    async fn a_command_that_fails_with_a_long_error_is_answered_with_it() {
        let cluster = cluster(true, true, 1, &clock().to_string());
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

    /// `cscli allowlists` on `lists` (its name, then its address and when that ends). As in
    /// CrowdSec v1.8.3, `add` skips an address the list holds, also one whose time is over.
    fn follow(lists: &mut BTreeMap<String, BTreeMap<String, Timestamp>>, command: &[String]) {
        let words: Vec<&str> = command.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["cscli", "allowlists", "create", name, ..] => {
                assert!(lists.insert((*name).to_owned(), BTreeMap::new()).is_none());
            }
            ["cscli", "allowlists", "remove", name, address] => {
                lists.get_mut(*name).unwrap().remove(*address);
            }
            ["cscli", "allowlists", "add", name, address, rest @ ..] => {
                let ends = rest
                    .iter()
                    .skip_while(|word| **word != "-e")
                    .nth(1)
                    .map_or(Timestamp::MAX, |time| {
                        clock() + time.parse::<SignedDuration>().unwrap()
                    });
                let list = lists.get_mut(*name).unwrap();
                list.entry((*address).to_owned()).or_insert(ends);
            }
            _ => {}
        }
    }

    #[tokio::test]
    async fn a_renewed_exception_holds_after_every_step() {
        const ADDRESS: &str = "203.0.113.7";
        let (over, soon, later) = (
            clock() - SignedDuration::from_hours(1),
            clock() + SignedDuration::from_hours(1),
            clock() + SignedDuration::from_hours(48),
        );
        let never = Timestamp::MAX;
        for before in [
            vec![("zeabur", soon)],
            vec![("zeabur", never)],
            vec![("zeabur", over), ("zeabur-2", soon)],
            // An earlier renewal stopped halfway.
            vec![("zeabur", soon), ("zeabur-2", later)],
            vec![("zeabur", never), ("zeabur-2", later)],
        ] {
            let mut lists: BTreeMap<String, BTreeMap<String, Timestamp>> = before
                .iter()
                .map(|(name, ends)| ((*name).to_owned(), [(ADDRESS.to_owned(), *ends)].into()))
                .collect();
            // CrowdSec leaves out what is over, and writes Go's zero time for never.
            let answer: Vec<Value> = before
                .iter()
                .map(|(name, ends)| {
                    let expiration = if *ends == never {
                        "0001-01-01T00:00:00.000Z".to_owned()
                    } else {
                        ends.to_string()
                    };
                    let item =
                        json!({"value": ADDRESS, "description": "", "expiration": expiration});
                    let items = if *ends == over { vec![] } else { vec![item] };
                    json!({"name": name, "items": items})
                })
                .collect();
            let cluster = cluster(true, true, 1, &clock().to_string());
            cluster.update(|s| {
                s.stream_output.insert(
                    "crowdsec/crowdsec-lapi-1 cscli allowlists list -o json".to_owned(),
                    json!(answer).to_string().into_bytes(),
                );
            });
            let body = json!({"address": ADDRESS, "days": 30});
            assert_eq!(allow(&cluster, &body).await, StatusCode::NO_CONTENT);
            let mut ran = Vec::new();
            cluster.update(|s| ran = s.streams.iter().map(|(_, c)| c.clone()).collect());
            for command in ran {
                follow(&mut lists, &command);
                assert!(
                    lists
                        .values()
                        .filter_map(|list| list.get(ADDRESS))
                        .any(|ends| *ends > clock()),
                    "{before:?}: blocked again after {command:?}"
                );
            }
            let left: Vec<Timestamp> = lists
                .into_values()
                .flat_map(BTreeMap::into_values)
                .collect();
            assert_eq!(
                left,
                [clock() + SignedDuration::from_hours(720)],
                "{before:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_address_let_through_is_allowlisted_before_its_decisions_go() {
        let cluster = cluster(true, true, 1, &clock().to_string());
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
