//! What Trivy Operator found in the images of the services and what Falco saw them do: one
//! service's findings, and the services of the cluster with one.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::ServedResource;
    use zeabur_kube::memory::{MemoryCluster, PrinterColumn, State};

    use crate::common::send;
    use crate::support::TestApi;

    const WEB: &str = "/api/v1/projects/shop/services/deployment/web/vulnerabilities";

    /// The columns of the report CRDs.
    fn columns() -> Vec<PrinterColumn> {
        let image = ["Repository", "Tag"].map(|name| PrinterColumn {
            name: name.to_owned(),
            type_: "string".to_owned(),
            json_path: format!(".report.artifact.{}", name.to_lowercase()),
            priority: 0,
        });
        let counts = ["Critical", "High", "Medium", "Low", "Unknown"].map(|name| PrinterColumn {
            name: name.to_owned(),
            type_: "integer".to_owned(),
            json_path: format!(".report.summary.{}Count", name.to_lowercase()),
            priority: 1,
        });
        image.into_iter().chain(counts).collect()
    }

    fn cluster(objects: Vec<Value>) -> MemoryCluster {
        let served = |group: &str, version: &str, resource: &str, kind: &str| {
            ServedResource::readable(group, version, resource, kind, true)
        };
        let group = "aquasecurity.github.io";
        MemoryCluster::new(State {
            served: vec![
                served(
                    group,
                    "v1alpha1",
                    "vulnerabilityreports",
                    "VulnerabilityReport",
                ),
                served(
                    group,
                    "v1alpha1",
                    "exposedsecretreports",
                    "ExposedSecretReport",
                ),
                served("apps", "v1", "replicasets", "ReplicaSet"),
                served("apps", "v1", "deployments", "Deployment"),
                served("apps", "v1", "statefulsets", "StatefulSet"),
                served("apps", "v1", "daemonsets", "DaemonSet"),
                served("batch", "v1", "cronjobs", "CronJob"),
                served(
                    "wgpolicyk8s.io",
                    "v1alpha2",
                    "policyreports",
                    "PolicyReport",
                ),
            ],
            dynamic: objects
                .into_iter()
                .map(|object| serde_json::from_value(object).unwrap())
                .collect(),
            printer_columns: ["vulnerabilityreports", "exposedsecretreports"]
                .map(|resource| (format!("{resource}.{group}"), columns()))
                .into(),
            ..State::default()
        })
    }

    /// The Deployment `web` with these containers and the init container `migrate`.
    fn web(containers: &[&str]) -> Value {
        let named = |name: &&str| json!({"name": name, "image": "app"});
        let containers: Vec<_> = containers.iter().map(named).collect();
        json!({"apiVersion": "apps/v1", "kind": "Deployment",
               "metadata": {"name": "web", "namespace": "shop"},
               "spec": {"selector": {}, "template": {"spec": {
                   "initContainers": [named(&"migrate")], "containers": containers}}}})
    }

    fn replica_set(name: &str, revision: &str) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "ReplicaSet",
               "metadata": {"name": name, "namespace": "shop",
                            "annotations": {"deployment.kubernetes.io/revision": revision},
                            "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                                "name": "web", "uid": "u-web", "controller": true}]}})
    }

    /// The version `7d9f8c` of `deployment`.
    fn version_of(deployment: &str) -> Value {
        let mut version = replica_set(&format!("{deployment}-7d9f8c"), "1");
        version["metadata"]["ownerReferences"][0]["name"] = json!(deployment);
        version
    }

    /// A report on `container` of the workload `of`, with `findings` as `(severity, package)`.
    fn report(of: (&str, &str), container: &str, findings: &[(&str, &str)]) -> Value {
        let (kind, name) = of;
        let api_version = if matches!(kind, "CronJob" | "Job") {
            "batch/v1"
        } else {
            "apps/v1"
        };
        let count = |severity: &str| findings.iter().filter(|(s, _)| *s == severity).count();
        let found: Vec<_> = findings
            .iter()
            .map(|(severity, package)| {
                json!({"vulnerabilityID": format!("CVE-2026-{}", package.len()),
                       "resource": package, "severity": severity, "title": "A flaw",
                       "installedVersion": "1.0", "fixedVersion": "1.1",
                       "lastModifiedDate": "", "publishedDate": "",
                       "primaryLink": "https://avd.aquasec.com/nvd/cve-2026-1"})
            })
            .collect();
        json!({"apiVersion": "aquasecurity.github.io/v1alpha1", "kind": "VulnerabilityReport",
               "metadata": {"name": format!("{}-{name}-{container}", kind.to_lowercase()),
                            "namespace": "shop",
                            "labels": {"trivy-operator.container.name": container},
                            "ownerReferences": [{"apiVersion": api_version, "kind": kind,
                                "name": name, "uid": "u", "controller": true}]},
               "report": {"updateTimestamp": "2026-12-25T00:00:00Z",
                          "registry": {"server": "index.docker.io"},
                          "artifact": {"repository": "library/app", "tag": "latest"},
                          "summary": {"criticalCount": count("CRITICAL"),
                                      "highCount": count("HIGH"), "mediumCount": 0,
                                      "lowCount": 0, "unknownCount": 0},
                          "vulnerabilities": found}})
    }

    fn secret_report(name: &str) -> Value {
        json!({"apiVersion": "aquasecurity.github.io/v1alpha1", "kind": "ExposedSecretReport",
               "metadata": {"name": format!("replicaset-{name}-web"), "namespace": "shop",
                            "labels": {"trivy-operator.container.name": "web"},
                            "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                                "name": name, "uid": "u", "controller": true}]},
               "report": {"registry": {"server": "index.docker.io"},
                          "artifact": {"repository": "library/app", "tag": "latest"},
                          "summary": {"criticalCount": 1, "highCount": 0, "mediumCount": 0,
                                      "lowCount": 0},
                          "secrets": [{"target": "/app/.env", "title": "AWS Access Key ID",
                                       "severity": "CRITICAL", "category": "AWS",
                                       "ruleID": "aws-access-key-id", "match": "KEY=****"}]}})
    }

    /// `web` runs its second release; the report of the first is still there.
    fn shop() -> MemoryCluster {
        cluster(vec![
            web(&["web", "proxy"]),
            report(("ReplicaSet", "web-2"), "migrate", &[]),
            replica_set("web-1", "9"),
            replica_set("web-2", "10"),
            report(("ReplicaSet", "web-1"), "web", &[("CRITICAL", "old")]),
            report(
                ("ReplicaSet", "web-2"),
                "web",
                &[("HIGH", "zlib"), ("CRITICAL", "openssl")],
            ),
            report(("ReplicaSet", "web-2"), "proxy", &[("HIGH", "curl")]),
            secret_report("web-2"),
            report(
                ("StatefulSet", "db"),
                "db",
                &[("CRITICAL", "a"), ("CRITICAL", "bb")],
            ),
            report(("StatefulSet", "clean"), "clean", &[]),
        ])
    }

    async fn get(cluster: &MemoryCluster, path: &str) -> Value {
        let (status, body) = send(&TestApi::new(cluster).router(), "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn a_service_lists_what_its_running_images_hold_the_most_serious_first() {
        let body = get(&shop(), WEB).await;
        let found: Vec<_> = body["vulnerabilities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                (
                    v["package"].as_str().unwrap(),
                    v["container"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(found[0], ("openssl", "web"), "{body}");
        assert_eq!(found.len(), 3);
        assert!(found.contains(&("curl", "proxy")));
        assert_eq!(body["scannedAt"], "2026-12-25T00:00:00Z");
        assert_eq!(body["vulnerabilities"][0]["fixedVersion"], "1.1");
        assert_eq!(body["secrets"][0]["file"], "/app/.env");
        assert!(!body.to_string().contains("KEY="), "{body}");
        assert_eq!(body["complete"], true, "{body}");
    }

    #[tokio::test]
    async fn a_container_without_a_report_of_the_newest_release_is_named() {
        let cluster = cluster(vec![
            web(&["web", "proxy"]),
            replica_set("web-1", "1"),
            replica_set("web-2", "2"),
            report(("ReplicaSet", "web-1"), "proxy", &[]),
            report(("ReplicaSet", "web-2"), "migrate", &[]),
            report(("ReplicaSet", "web-2"), "web", &[]),
        ]);
        let body = get(&cluster, WEB).await;
        assert_eq!(body["vulnerabilities"], json!([]));
        assert_eq!(body["unscanned"], json!(["proxy"]), "{body}");
        assert_eq!(body["complete"], false, "{body}");
    }

    #[tokio::test]
    async fn a_person_who_may_not_read_the_service_learns_that_its_containers_are_not_known() {
        let cluster = shop();
        cluster.update(|s| s.forbidden_in_namespaces = ["deployments.apps".to_owned()].into());
        let body = get(&cluster, WEB).await;
        assert_eq!(body["errors"][0]["code"], 403, "{body}");
        assert_eq!(body["complete"], false, "{body}");
    }

    fn deployment(name: &str) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "Deployment",
               "metadata": {"name": name, "namespace": "shop"}})
    }

    /// Falco's report of the shop: `alerts` as `(pod, severity, command)`.
    fn falco(alerts: &[(&str, &str, &str)]) -> Value {
        let results: Vec<_> = alerts
            .iter()
            .map(|(pod, severity, command)| {
                json!({"rule": "Terminal shell in container", "source": "Falco",
                       "policy": "syscall", "severity": severity,
                       "properties": {"k8s.pod.name": pod, "proc.cmdline": command}})
            })
            .collect();
        json!({"apiVersion": "wgpolicyk8s.io/v1alpha2", "kind": "PolicyReport",
               "metadata": {"name": "falco-policy-report", "namespace": "shop"},
               "results": results})
    }

    /// Who has a finding, in the order of the answer.
    fn names(body: &Value) -> Vec<&str> {
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                item["workload"]["name"]
                    .as_str()
                    .or_else(|| item["pod"].as_str())
            })
            .map(Option::unwrap)
            .collect()
    }

    const CLUSTER: &str = "/api/v1/cluster/security";

    #[tokio::test]
    async fn the_cluster_lists_the_services_with_the_most_serious_findings_first() {
        let body = get(&shop(), CLUSTER).await;
        assert_eq!(
            body["items"],
            json!([
                {"namespace": "shop", "workload": {"kind": "Deployment", "name": "web"},
                 "vulnerabilities": {"critical": 1, "high": 2, "medium": 0, "low": 0, "unknown": 0},
                 "secrets": {"critical": 1, "high": 0, "medium": 0, "low": 0, "unknown": 0}},
                {"namespace": "shop", "workload": {"kind": "StatefulSet", "name": "db"},
                 "vulnerabilities": {"critical": 2, "high": 0, "medium": 0, "low": 0, "unknown": 0},
                 "secrets": {"critical": 0, "high": 0, "medium": 0, "low": 0, "unknown": 0}},
            ])
        );
        // The one without a finding was scanned too.
        assert_eq!(body["scans"]["services"], 3, "{body}");
    }

    /// These workloads keep their report after a new image, until the next scan ends.
    #[tokio::test]
    async fn a_report_of_the_image_before_does_not_count() {
        let pods = |tag: &str| json!({"spec": {"containers": [{"name": "main", "image": format!("app:{tag}")}]}});
        let workload = |kind: &str, tag: &str| {
            let (version, spec) = if kind == "CronJob" {
                let job = json!({"spec": {"template": pods(tag)}});
                (
                    "batch/v1",
                    json!({"schedule": "@daily", "jobTemplate": job}),
                )
            } else {
                let spec = json!({"selector": {}, "serviceName": "", "template": pods(tag)});
                ("apps/v1", spec)
            };
            json!({"apiVersion": version, "kind": kind,
                   "metadata": {"name": "it", "namespace": "shop"}, "spec": spec})
        };
        let scan = |kind: &str, tag: &str| {
            let mut scan = report((kind, "it"), "main", &[("HIGH", "zlib")]);
            scan["report"]["artifact"]["tag"] = json!(tag);
            scan
        };
        for kind in ["StatefulSet", "DaemonSet", "CronJob"] {
            let page = format!("/api/v1/projects/shop/services/{kind}/it/vulnerabilities");

            let before = cluster(vec![workload(kind, "2"), scan(kind, "1")]);
            let body = get(&before, &page).await;
            assert_eq!(body["unscanned"], json!(["main"]), "{kind}: {body}");
            assert_eq!(body["vulnerabilities"], json!([]), "{kind}: {body}");
            assert_eq!(body["complete"], false, "{kind}: {body}");
            let body = get(&before, CLUSTER).await;
            assert_eq!(body["items"], json!([]), "{kind}: {body}");
            assert_eq!(body["scans"]["services"], 0, "{kind}: {body}");

            let after = cluster(vec![workload(kind, "2"), scan(kind, "2")]);
            let body = get(&after, &page).await;
            assert_eq!(body["complete"], true, "{kind}: {body}");
            assert_eq!(body["vulnerabilities"][0]["package"], "zlib", "{kind}");
            assert_eq!(names(&get(&after, CLUSTER).await), ["it"], "{kind}");
        }
    }

    #[tokio::test]
    async fn a_critical_secret_comes_before_a_less_serious_vulnerability() {
        let cluster = cluster(vec![
            replica_set("web-1", "1"),
            secret_report("web-1"),
            report(("StatefulSet", "db"), "db", &[("HIGH", "zlib")]),
        ]);
        assert_eq!(names(&get(&cluster, CLUSTER).await), ["web", "db"]);
    }

    /// An alert that repeats counts once, a pod that is gone still has its service, and a pod of no
    /// service has a row of its own.
    #[tokio::test]
    async fn what_a_service_did_counts_with_what_its_image_holds() {
        let cluster = cluster(vec![
            deployment("web"),
            deployment("worker"),
            version_of("web"),
            version_of("worker"),
            replica_set("web-1", "1"),
            report(("ReplicaSet", "web-1"), "web", &[("HIGH", "zlib")]),
            falco(&[
                ("worker-7d9f8c-x2x4z", "critical", "sh"),
                ("worker-7d9f8c-x2x4z", "critical", "sh"),
                ("worker-7d9f8c-x2x4z", "low", "id"),
                ("debug", "low", "sh"),
                ("web-7d9f8c-x2x4z", "low", "sh"),
            ]),
        ]);
        let body = get(&cluster, CLUSTER).await;
        assert_eq!(names(&body), ["worker", "web", "debug"], "{body}");
        assert_eq!(
            body["items"][0]["alerts"],
            json!({"count": 2, "recent": true, "severity": "critical"})
        );
        let alerts = get(&cluster, "/api/v1/projects/shop/alerts").await;
        assert_eq!(alerts["items"].as_array().unwrap().len(), 4, "{alerts}");
        assert_eq!(alerts["full"], false);
        let of = |command: &str, pod: &str| {
            let items = alerts["items"].as_array().unwrap();
            let found = items
                .iter()
                .find(|a| a["command"] == command && a["pod"] == pod);
            found.unwrap().clone()
        };
        let repeated = of("sh", "worker-7d9f8c-x2x4z");
        assert_eq!(repeated["count"], 2);
        assert_eq!(repeated["workload"]["name"], "worker");
        assert!(of("sh", "debug").get("workload").is_none());
    }

    /// The names of these pods say nothing, or name another service. Those of `web` are the same
    /// with the pod gone.
    #[tokio::test]
    async fn a_pod_that_is_there_is_of_the_service_that_controls_it() {
        let owned = |api: &str, kind: &str, name: &str, by: (&str, &str, &str)| {
            json!({"apiVersion": api, "kind": kind,
                   "metadata": {"name": name, "namespace": "shop",
                                "labels": {"pod-template-hash": "7d9f8c"},
                                "ownerReferences": [{"apiVersion": by.0, "kind": by.1,
                                    "name": by.2, "uid": "u", "controller": true}]}})
        };
        let pod = |name: &str, by| owned("v1", "Pod", name, by);
        let alone = json!({"apiVersion": "v1", "kind": "Pod",
                           "metadata": {"name": "web-7d9f8c-alone", "namespace": "shop"}});
        // The Job `web-migrate` is gone, and so is the pod `web-7d9f8c-x2x4z`.
        let of = json!({"batch": "CronJob/nightly", "one": "Deployment/web", "volcano": null,
                        "web-7d9f8c-alone": null, "web-7d9f8c-x2x4z": "Deployment/web",
                        "web-7d9f8c-zzzzz": null, "web-migrate-x2x4z": null});
        let alerts: Vec<_> = of.as_object().unwrap().keys().cloned().collect();
        let alerts: Vec<_> = alerts
            .iter()
            .map(|pod| (pod.as_str(), "low", "sh"))
            .collect();
        let cluster = cluster(vec![
            deployment("web"),
            version_of("web"),
            json!({"apiVersion": "batch/v1", "kind": "CronJob",
                   "metadata": {"name": "nightly", "namespace": "shop"}}),
            owned(
                "batch/v1",
                "Job",
                "by-hand",
                ("batch/v1", "CronJob", "nightly"),
            ),
            pod("batch", ("batch/v1", "Job", "by-hand")),
            pod("one", ("apps/v1", "ReplicaSet", "web-7d9f8c")),
            pod("volcano", ("batch.volcano.sh/v1alpha1", "Job", "by-hand")),
            pod(
                "web-7d9f8c-zzzzz",
                ("postgresql.cnpg.io/v1", "Cluster", "web"),
            ),
            alone,
            falco(&alerts),
        ]);
        cluster.update(|s| {
            for (group, version, resource, kind) in [
                ("", "v1", "pods", "Pod"),
                ("batch", "v1", "jobs", "Job"),
                ("batch", "v1", "cronjobs", "CronJob"),
            ] {
                let served = ServedResource::readable(group, version, resource, kind, true);
                s.served.push(served);
            }
        });
        let body = get(&cluster, "/api/v1/projects/shop/alerts").await;
        let found: serde_json::Map<_, _> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|alert| {
                let workload = alert.get("workload").map(|of| {
                    format!(
                        "{}/{}",
                        of["kind"].as_str().unwrap(),
                        of["name"].as_str().unwrap()
                    )
                });
                (alert["pod"].as_str().unwrap().to_owned(), json!(workload))
            })
            .collect();
        assert_eq!(Value::Object(found), of, "{body}");
    }

    /// Without the names of the versions, a pod that is gone is of no service, and the answer says
    /// what is missing.
    #[tokio::test]
    async fn a_pod_that_is_gone_is_not_guessed_when_the_versions_cannot_be_read() {
        let cluster = cluster(vec![
            deployment("web"),
            version_of("web"),
            falco(&[("web-7d9f8c-x2x4z", "low", "sh")]),
        ]);
        cluster.update(|s| s.forbidden_in_namespaces = ["replicasets.apps".to_owned()].into());
        let body = get(&cluster, "/api/v1/projects/shop/alerts").await;
        assert!(body["items"][0].get("workload").is_none(), "{body}");
        assert_eq!(body["errors"][0]["code"], 403, "{body}");
    }

    /// Nobody can mark an alert as seen, so one of last year does not stay the first thing to do.
    #[tokio::test]
    async fn an_old_alert_comes_after_what_is_wrong_now() {
        let mut old = falco(&[("worker-7d9f8c-x2x4z", "critical", "sh")]);
        old["results"][0]["timestamp"] = json!({"seconds": 1_730_000_000});
        let cluster = cluster(vec![
            deployment("worker"),
            version_of("worker"),
            old,
            report(("StatefulSet", "db"), "db", &[("HIGH", "zlib")]),
        ]);
        let body = get(&cluster, CLUSTER).await;
        assert_eq!(names(&body), ["db", "worker"], "{body}");
        assert_eq!(body["items"][1]["alerts"]["recent"], false, "{body}");
        let alerts = get(&cluster, "/api/v1/projects/shop/alerts").await;
        assert_eq!(alerts["items"][0]["recent"], false, "{alerts}");
    }

    #[tokio::test]
    async fn a_service_that_was_not_scanned_yet_has_no_scan_time() {
        let body = get(
            &cluster(vec![web(&["web"]), replica_set("web-1", "1")]),
            WEB,
        )
        .await;
        assert_eq!(body["complete"], false, "{body}");
        assert!(body.get("scannedAt").is_none(), "{body}");
        assert!(body.get("error").is_none(), "{body}");
    }

    #[tokio::test]
    async fn without_the_component_no_replica_set_is_read() {
        let cluster = shop();
        cluster.update(|s| s.served.retain(|r| r.group == "apps"));
        let recorded = zeabur_kube::recording::Recording::new(cluster);
        let app = TestApi::new(&recorded).router();
        let (status, body) = send(&app, "GET", CLUSTER, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["scans"]["error"]["code"], 404);
        let tally = recorded.tally();
        assert!(
            !tally.contains_key("list_metadata replicasets.apps *"),
            "{tally:?}"
        );
    }

    #[tokio::test]
    async fn without_the_component_or_the_right_the_answer_says_why() {
        let cluster = shop();
        cluster.update(|s| s.served.retain(|r| r.group == "apps"));
        assert_eq!(get(&cluster, WEB).await["error"]["code"], 404);

        let cluster = shop();
        let reports = || "vulnerabilityreports.aquasecurity.github.io".to_owned();
        cluster.update(|s| s.forbidden_resources = [reports()].into());
        let body = get(&cluster, CLUSTER).await;
        assert_eq!(body["scans"]["error"]["code"], 403, "{body}");
        assert_eq!(body["alerts"], json!({"errors": []}));
        assert!(get(&cluster, WEB).await.get("error").is_none());

        cluster.update(|s| s.forbidden_in_namespaces = [reports()].into());
        assert_eq!(get(&cluster, WEB).await["error"]["code"], 403);
    }

    #[tokio::test]
    async fn a_report_about_a_workload_of_another_group_is_not_the_services() {
        let mut other = report(("ReplicaSet", "web-2"), "web", &[("HIGH", "zlib")]);
        other["metadata"]["ownerReferences"][0]["apiVersion"] = json!("example.com/v1");
        let cluster = cluster(vec![web(&["web"]), replica_set("web-2", "2"), other]);
        let body = get(&cluster, WEB).await;
        assert_eq!(body["vulnerabilities"], json!([]), "{body}");
    }
}
