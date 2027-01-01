//! The problem lists of a project and of the cluster against an in-memory cluster: each cause
//! once, with the services and domains it reaches, and what could not be read.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::resolve::{Resolve, Resolved};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Node, Pod, Service};
    use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
    use zeabur_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};

    use crate::common::send;
    use crate::support::{TestApi, of_replica_set, replica_set};

    const SERVED_ON: &str = "203.0.113.10";

    fn from<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn shop() -> NamespaceObjects {
        NamespaceObjects {
            namespace: "shop".to_owned(),
            deployments: vec![from(json!({
                "metadata": {"name": "web", "namespace": "shop", "uid": "web-uid"},
                "spec": {"selector": {"matchLabels": {"app": "web"}},
                    "template": {"metadata": {"labels": {"app": "web"}},
                        "spec": {"containers": [{"name": "web", "image": "nginx:1.29",
                            "ports": [{"containerPort": 80}]}]}}}
            }))],
            pods: vec![from::<Pod>(json!({
                "metadata": {"name": "web-1", "namespace": "shop", "labels": {"app": "web"},
                    "ownerReferences": of_replica_set("web-5d8f")},
                "spec": {"nodeName": "node-b", "containers": [{"name": "web", "image": "nginx:1.29"}]},
                "status": {"phase": "Running"}
            }))],
            services: vec![from::<Service>(json!({
                "metadata": {"name": "web", "namespace": "shop"},
                "spec": {"selector": {"app": "web"}, "ports": [{"port": 80, "targetPort": 80}]}
            }))],
            ingresses: vec![from::<Ingress>(json!({
                "metadata": {"name": "web", "namespace": "shop",
                    "annotations": {"cert-manager.io/cluster-issuer": "letsencrypt"}},
                "spec": {"ingressClassName": "traefik",
                    "tls": [{"hosts": ["shop.example.test"], "secretName": "web-tls"}],
                    "rules": [{"host": "shop.example.test", "http": {"paths": [{"path": "/",
                        "pathType": "Prefix",
                        "backend": {"service": {"name": "web", "port": {"number": 80}}}}]}}]},
                "status": {"loadBalancer": {"ingress": [{"ip": SERVED_ON}]}}
            }))],
            ..NamespaceObjects::default()
        }
    }

    fn system() -> NamespaceObjects {
        let deployment = |name: &str, labels: Value, ready: i32| -> Deployment {
            from(json!({
                "metadata": {"name": name, "namespace": "kube-system", "labels": labels},
                "spec": {"replicas": 1, "selector": {}, "template": {}},
                "status": {"replicas": 1, "readyReplicas": ready,
                    "conditions": [{"type": "Available", "status": if ready == 0 { "False" } else { "True" },
                        "lastTransitionTime": "2026-10-20T08:00:00Z"}]}
            }))
        };
        NamespaceObjects {
            namespace: "kube-system".to_owned(),
            deployments: vec![
                deployment("traefik", json!({"app.kubernetes.io/name": "traefik"}), 0),
                deployment("coredns", json!({"k8s-app": "kube-dns"}), 1),
            ],
            ..NamespaceObjects::default()
        }
    }

    fn node(name: &str, ready: &str) -> Node {
        from(json!({
            "metadata": {"name": name},
            "status": {"conditions": [{"type": "Ready", "status": ready,
                "reason": if ready == "True" { "KubeletReady" } else { "NodeStatusUnknown" },
                "lastTransitionTime": "2026-10-20T09:00:00Z"}]}
        }))
    }

    fn cluster() -> MemoryCluster {
        let class: DynamicObject = from(json!({
            "apiVersion": "networking.k8s.io/v1", "kind": "IngressClass",
            "metadata": {"name": "traefik"},
            "spec": {"controller": "traefik.io/ingress-controller"}
        }));
        MemoryCluster::new(State {
            namespaces: vec![
                from::<Namespace>(json!({"metadata": {"name": "shop",
                    "labels": {"zeabur.com/project": "true"}}})),
                from::<Namespace>(json!({"metadata": {"name": "kube-system"}})),
            ],
            objects: BTreeMap::from([
                ("shop".to_owned(), shop()),
                ("kube-system".to_owned(), system()),
            ]),
            replica_sets: BTreeMap::from([(
                "shop".to_owned(),
                vec![replica_set("web", "web-5d8f")],
            )]),
            nodes: vec![node("node-a", "True"), node("node-b", "Unknown")],
            dynamic: vec![class],
            ..State::default()
        })
    }

    /// With the domain pointing at the address the Ingress is served on.
    async fn list(cluster: &MemoryCluster, of: &str) -> Value {
        let dns = [("shop.example.test".to_owned(), vec![SERVED_ON.to_owned()])];
        list_of(&TestApi::new(cluster).with_dns(dns.into()).router(), of).await
    }

    async fn list_of(app: &Router, of: &str) -> Value {
        get(app, &format!("/api/v1/{of}/problems")).await
    }

    async fn get(app: &Router, path: &str) -> Value {
        let (status, answer) = send(app, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        answer
    }

    fn ids(list: &Value) -> Vec<&str> {
        let items = list["items"].as_array().unwrap();
        items.iter().map(|i| i["id"].as_str().unwrap()).collect()
    }

    #[tokio::test]
    async fn a_project_and_the_cluster_tell_a_down_controller_and_a_lost_node_the_same_way() {
        let cluster = cluster();
        let project = list(&cluster, "projects/shop").await;
        assert_eq!(
            ids(&project),
            ["problems/component/ingress", "problems/nodeSilent"]
        );

        let controller = &project["items"][0];
        assert_eq!(controller["diagnosis"]["kind"], "componentDown");
        assert_eq!(controller["diagnosis"]["severity"], "fail");
        assert_eq!(controller["diagnosis"]["remedy"], "seeComponents");
        assert_eq!(
            controller["diagnosis"]["fault"],
            json!({"layer": "component", "component": "ingress", "fixer": "componentOwner"})
        );
        assert_eq!(
            controller["diagnosis"]["cause"]["key"],
            "diagnosis.componentDown.cause.ingressController"
        );
        assert_eq!(
            controller["diagnosis"]["evidence"][0]["namespace"],
            "kube-system"
        );
        assert_eq!(controller["domains"], json!(["shop.example.test"]));
        assert_eq!(
            controller["services"][0]["id"],
            "projects/shop/services/deployment/web"
        );
        assert_eq!(controller["since"], "2026-10-20T08:00:00Z");

        let node = &project["items"][1];
        assert_eq!(node["diagnosis"]["remedy"], "seeNodes");
        assert_eq!(node["nodes"][0]["name"], "node-b");
        assert_eq!(node["services"][0]["name"], "web");

        let whole = list(&cluster, "cluster").await;
        assert_eq!(whole["items"], project["items"]);
        assert!(whole.get("unchecked").is_none(), "{whole}");
    }

    /// A project like `shop`, with its own domain.
    fn add_blog(cluster: &MemoryCluster) {
        cluster.update(|s| {
            let of_blog = |value: Value| -> Value {
                let text = value.to_string().replace("shop", "blog");
                serde_json::from_str(&text).unwrap()
            };
            let shop = &s.objects["shop"];
            let blog = NamespaceObjects {
                namespace: "blog".to_owned(),
                deployments: from(of_blog(json!(shop.deployments))),
                pods: from(of_blog(json!(shop.pods))),
                services: from(of_blog(json!(shop.services))),
                ingresses: from(of_blog(json!(shop.ingresses))),
                ..NamespaceObjects::default()
            };
            s.objects.insert("blog".to_owned(), blog);
            let sets = s.replica_sets["shop"].clone();
            s.replica_sets.insert("blog".to_owned(), sets);
            s.namespaces.push(from(json!({"metadata": {"name": "blog",
                "labels": {"zeabur.com/project": "true"}}})));
        });
    }

    #[tokio::test]
    async fn the_cluster_adds_up_what_a_cause_reaches_in_each_project() {
        let cluster = cluster();
        add_blog(&cluster);
        let whole = list(&cluster, "cluster").await;
        assert_eq!(
            ids(&whole)[..2],
            ["problems/component/ingress", "problems/nodeSilent"]
        );
        let controller = &whole["items"][0];
        assert_eq!(
            controller["domains"],
            json!(["blog.example.test", "shop.example.test"])
        );
        assert_eq!(controller["diagnosis"]["why"]["params"]["services"], "2");
        for cause in 0..2 {
            let services = whole["items"][cause]["services"].as_array().unwrap();
            let projects: Vec<_> = services.iter().map(|s| &s["project"]).collect();
            assert_eq!(projects, ["blog", "shop"]);
        }
    }

    #[tokio::test]
    async fn a_failing_service_is_told_by_its_project_and_by_the_cluster() {
        let cluster = healthy();
        cluster.update(|s| {
            if let Some(shop) = s.objects.get_mut("shop") {
                shop.pods = vec![from::<Pod>(json!({
                    "metadata": {"name": "web-1", "namespace": "shop", "labels": {"app": "web"},
                        "ownerReferences": of_replica_set("web-5d8f")},
                    "spec": {"nodeName": "node-a",
                        "containers": [{"name": "web", "image": "nginx:1.29"}]},
                    "status": {"phase": "Running", "containerStatuses": [{
                        "name": "web", "image": "nginx:1.29", "imageID": "", "ready": false,
                        "restartCount": 7,
                        "state": {"waiting": {"reason": "CrashLoopBackOff"}},
                        "lastState": {"terminated": {"exitCode": 1, "reason": "Error"}}}]}
                }))];
            }
        });
        let project = list(&cluster, "projects/shop").await;
        assert_eq!(project["items"].as_array().unwrap().len(), 1, "{project}");
        assert_eq!(project["items"][0]["project"], "shop");
        assert_eq!(project["items"][0]["diagnosis"]["kind"], "crashLoop");
        assert_eq!(project["items"][0]["services"][0]["restarts"], 7);
        assert_eq!(list(&cluster, "cluster").await["items"], project["items"]);
    }

    #[tokio::test]
    async fn a_node_under_pressure_is_a_problem_and_a_cordoned_one_is_not() {
        let cluster = healthy();
        cluster.update(|s| {
            s.nodes = vec![
                from(json!({
                    "metadata": {"name": "node-a"},
                    "status": {"conditions": [{"type": "Ready", "status": "True"},
                        {"type": "DiskPressure", "status": "True"}]}
                })),
                from(json!({
                    "metadata": {"name": "node-b"},
                    "spec": {"unschedulable": true},
                    "status": {"conditions": [{"type": "Ready", "status": "True"}]}
                })),
            ];
        });
        let whole = list(&cluster, "cluster").await;
        assert_eq!(ids(&whole), ["problems/nodeDiskPressure/node-a"]);
        assert_eq!(whole["items"][0]["nodes"][0]["name"], "node-a");
        assert_eq!(list(&cluster, "projects/shop").await["items"], json!([]));
    }

    #[tokio::test]
    async fn a_refused_list_is_named_and_hides_only_what_it_would_have_shown() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_resources.insert("nodes".to_owned());
        });
        for of in ["projects/shop", "cluster"] {
            let list = list(&cluster, of).await;
            let causes: Vec<&str> = list["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["diagnosis"]["kind"].as_str().unwrap())
                .collect();
            // Without the nodes, the pod on the lost one is a failure of its service.
            assert_eq!(causes, ["componentDown", "unexplained"], "{of}");
            let errors = list["errors"].as_array().unwrap();
            assert_eq!(errors.len(), 1, "{of}: {list}");
            assert_eq!(errors[0]["details"]["kind"], "nodes");
        }
    }

    #[tokio::test]
    async fn a_controller_run_by_a_daemon_set_is_told_without_the_deployments() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_resources.insert("deployments.apps".to_owned());
            if let Some(system) = s.objects.get_mut("kube-system") {
                system.deployments.clear();
                system.daemon_sets = vec![from(json!({
                    "metadata": {"name": "traefik", "namespace": "kube-system",
                        "labels": {"app.kubernetes.io/name": "traefik"}},
                    "spec": {"selector": {}, "template": {}},
                    "status": {"desiredNumberScheduled": 2, "numberReady": 0,
                        "currentNumberScheduled": 2, "numberMisscheduled": 0}
                }))];
            }
        });
        let whole = list(&cluster, "cluster").await;
        assert!(
            ids(&whole).contains(&"problems/component/ingress"),
            "{whole}"
        );
        assert_eq!(whole["errors"][0]["details"]["kind"], "deployments");
    }

    #[tokio::test]
    async fn node_health_that_could_not_be_read_is_no_all_clear() {
        let cluster = healthy();
        cluster.update(|s| {
            s.broken.insert("list pods".to_owned());
        });
        let whole = list(&cluster, "cluster").await;
        assert_eq!(whole["items"], json!([]));
        assert_eq!(whole["errors"].as_array().unwrap().len(), 1, "{whole}");
    }

    #[tokio::test]
    async fn node_usage_that_could_not_be_read_is_no_all_clear() {
        let cluster = healthy();
        cluster.update(|s| {
            s.forbidden_resources
                .insert("nodes.metrics.k8s.io".to_owned());
            s.served.push(ServedResource::readable(
                "metrics.k8s.io",
                "v1beta1",
                "nodes",
                "NodeMetrics",
                false,
            ));
        });
        let whole = list(&cluster, "cluster").await;
        assert_eq!(whole["items"], json!([]));
        assert_eq!(whole["errors"].as_array().unwrap().len(), 1, "{whole}");
    }

    #[tokio::test]
    async fn a_project_read_in_part_is_named_unless_the_rest_says_nothing_of_problems() {
        let cluster = healthy();
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let whole = list(&cluster, "cluster").await;
        assert!(whole.get("unchecked").is_none(), "{whole}");

        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("pods".to_owned());
        });
        let whole = list(&cluster, "cluster").await;
        assert_eq!(whole["unchecked"], json!(["shop"]), "{whole}");
    }

    #[tokio::test]
    async fn a_domain_that_does_not_work_is_listed_as_its_service_tells_it() {
        for (answers, severity) in [
            (BTreeMap::new(), "fail"),
            (
                [(
                    "shop.example.test".to_owned(),
                    vec!["198.51.100.7".to_owned()],
                )]
                .into(),
                "warn",
            ),
        ] {
            let app = TestApi::new(&healthy()).with_dns(answers).router();
            let project = list_of(&app, "projects/shop").await;
            assert_eq!(project["items"].as_array().unwrap().len(), 1, "{project}");
            let problem = &project["items"][0];
            assert_eq!(problem["diagnosis"]["severity"], severity);
            assert_eq!(
                problem["diagnosis"]["cause"]["params"]["address"],
                "shop.example.test"
            );
            assert_eq!(problem["services"][0]["name"], "web");

            let service = "/api/v1/projects/shop/services/deployment/web/trace";
            let service = get(&app, service).await;
            assert_eq!(service["routes"][0]["problem"], problem["diagnosis"]);
            assert_eq!(list_of(&app, "cluster").await["items"], project["items"]);
        }
    }

    #[tokio::test]
    async fn a_port_no_container_has_is_told_by_the_cluster_as_by_its_project() {
        let cluster = healthy();
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            let spec = shop.services[0].spec.as_mut().unwrap();
            spec.ports.as_mut().unwrap()[0].target_port =
                Some(IntOrString::String("http".to_owned()));
        });
        // The port is told, not the domain that also points elsewhere.
        let dns = [(
            "shop.example.test".to_owned(),
            vec!["198.51.100.7".to_owned()],
        )];
        let app = TestApi::new(&cluster).with_dns(dns.into()).router();
        let project = list_of(&app, "projects/shop").await;
        let reasons: Vec<&Value> = (project["items"].as_array().unwrap().iter())
            .map(|item| &item["diagnosis"]["reason"])
            .collect();
        assert_eq!(reasons, ["targetPort"], "{project}");
        assert_eq!(list_of(&app, "cluster").await["items"], project["items"]);
    }

    #[tokio::test]
    async fn a_domain_whose_lookup_did_not_answer_is_unchecked_and_no_problem() {
        struct Silent;

        impl Resolve for Silent {
            fn resolve<'a>(
                &'a self,
                _name: &'a str,
            ) -> Pin<Box<dyn Future<Output = Resolved> + Send + 'a>> {
                Box::pin(async { Resolved::Unknown })
            }
        }

        let app = TestApi::new(&healthy()).with_resolver(Silent).router();
        for of in ["projects/shop", "cluster"] {
            assert_eq!(
                list_of(&app, of).await,
                json!({"items": [], "errors": [], "unchecked": ["shop"]}),
                "{of}"
            );
        }
    }

    #[tokio::test]
    async fn a_name_that_projects_share_is_looked_up_once() {
        #[derive(Clone, Default)]
        struct Asked(Arc<Mutex<Vec<String>>>);

        impl Resolve for Asked {
            fn resolve<'a>(
                &'a self,
                name: &'a str,
            ) -> Pin<Box<dyn Future<Output = Resolved> + Send + 'a>> {
                self.0.lock().unwrap().push(name.to_owned());
                Box::pin(async { Resolved::Unknown })
            }
        }

        let cluster = healthy();
        cluster.update(|s| {
            let ingress = &mut s.objects.get_mut("shop").unwrap().ingresses[0];
            ingress.status = from(json!({"loadBalancer":
                {"ingress": [{"hostname": "lb.example.net"}]}}));
        });
        add_blog(&cluster);
        let asked = Asked::default();
        let app = TestApi::new(&cluster).with_resolver(asked.clone()).router();
        list_of(&app, "cluster").await;
        let mut asked = asked.0.lock().unwrap().clone();
        asked.sort();
        assert_eq!(
            asked,
            ["blog.example.test", "lb.example.net", "shop.example.test"]
        );
    }

    #[tokio::test]
    async fn certificates_the_person_may_not_read_are_no_all_clear() {
        let cluster = healthy();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "cert-manager.io",
                "v1",
                "certificates",
                "Certificate",
                true,
            ));
            s.forbidden_in_namespaces
                .insert("certificates.cert-manager.io".to_owned());
        });
        let project = list(&cluster, "projects/shop").await;
        assert_eq!(project["items"], json!([]));
        assert_eq!(project["errors"][0]["details"]["kind"], "certificates");
        let whole = list(&cluster, "cluster").await;
        assert_eq!(whole["unchecked"], json!(["shop"]), "{whole}");
    }

    #[tokio::test]
    async fn a_healthy_cluster_has_no_problem() {
        let cluster = healthy();
        for of in ["projects/shop", "cluster"] {
            assert_eq!(
                list(&cluster, of).await,
                json!({"items": [], "errors": []}),
                "{of}"
            );
        }
    }

    /// [`cluster`] with everything serving.
    fn healthy() -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| {
            s.nodes = vec![node("node-a", "True"), node("node-b", "True")];
            if let Some(shop) = s.objects.get_mut("shop") {
                for deployment in &mut shop.deployments {
                    deployment.status = Some(from(json!({"replicas": 1, "updatedReplicas": 1,
                        "readyReplicas": 1, "availableReplicas": 1,
                        "conditions": [{"type": "Available", "status": "True"}]})));
                }
                for pod in &mut shop.pods {
                    pod.status = Some(from(json!({"phase": "Running",
                        "conditions": [{"type": "Ready", "status": "True"}],
                        "containerStatuses": [{"name": "web", "image": "nginx:1.29",
                            "imageID": "", "ready": true, "restartCount": 0,
                            "state": {"running": {}}}]})));
                }
            }
            if let Some(system) = s.objects.get_mut("kube-system") {
                for deployment in &mut system.deployments {
                    if let Some(status) = &mut deployment.status {
                        status.ready_replicas = Some(1);
                    }
                }
            }
        });
        cluster
    }
}
