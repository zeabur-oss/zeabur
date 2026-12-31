//! Projection behaviours the language-neutral fixtures do not cover.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json};
    use zeabur_graph::{
        OtherObject, Snapshot, attribution, env_from, project, relations, with_http_routes,
        workloads,
    };
    use zeabur_model::{
        DataStore, LocalObjectRef, Ownership, PageServer, RelationKind, WorkloadKind, WorkloadRef,
    };

    fn deployment(managed_fields: &serde_json::Value) -> serde_json::Value {
        json!({
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "demo", "managedFields": managed_fields},
            "spec": {
                "selector": {"matchLabels": {"app": "web"}},
                "template": {
                    "metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{
                        "name": "app",
                        "envFrom": [{"configMapRef": {"name": "settings"}}]
                    }]}
                }
            }
        })
    }

    fn owner_of_env_from(manager: &str) -> serde_json::Value {
        json!([{
            "manager": manager,
            "operation": "Apply",
            "fieldsType": "FieldsV1",
            "fieldsV1": {"f:spec": {"f:template": {"f:spec": {"f:containers": {
                "k:{\"name\":\"app\"}": {".": {}, "f:envFrom": {}}
            }}}}}
        }])
    }

    fn snapshot(deployment: serde_json::Value, config_map_labels: &serde_json::Value) -> Snapshot {
        Snapshot {
            namespace: "demo".to_owned(),
            deployments: vec![from_value(deployment).unwrap()],
            config_maps: vec![
                from_value(json!({
                    "apiVersion": "v1",
                    "kind": "ConfigMap",
                    "metadata": {"name": "settings", "namespace": "demo", "labels": config_map_labels},
                    "data": {"A": "1"}
                }))
                .unwrap(),
            ],
            ..Snapshot::default()
        }
    }

    #[test]
    fn a_pod_template_shows_its_checks_and_pull_secrets_as_written() {
        let mut web = deployment(&json!([]));
        web["spec"]["template"]["spec"] = json!({
            "imagePullSecrets": [{"name": "team"}, {"name": "mirror"}],
            "containers": [{
                "name": "app",
                "readinessProbe": {"httpGet": {"path": "/ready", "port": "http"}},
                "livenessProbe": {
                    "exec": {"command": ["sh", "-c", "pg_isready -q"]},
                    "periodSeconds": 30, "failureThreshold": 5
                },
                "startupProbe": {"grpc": {"port": 9090}, "periodSeconds": 2}
            }]
        });
        let nightly = from_value(json!({
            "apiVersion": "batch/v1", "kind": "CronJob",
            "metadata": {"name": "nightly", "namespace": "demo"},
            "spec": {"schedule": "0 3 * * *", "jobTemplate": {"spec": {"template": {"spec": {
                "imagePullSecrets": [{"name": "team"}],
                "containers": [{"name": "report", "image": "ghcr.io/acme/report:1"}]
            }}}}}
        }))
        .unwrap();
        let mut snapshot = snapshot(web, &json!({}));
        snapshot.cron_jobs = vec![nightly];
        let project = project(&snapshot);
        let service = |name: &str| {
            let found = project.services.iter().find(|s| s.workload.name == name);
            found.unwrap()
        };
        assert_eq!(service("web").image_pull_secrets, ["team", "mirror"]);
        assert_eq!(service("nightly").image_pull_secrets, ["team"]);
        let probes = service("web").containers[0].probes.as_ref();
        assert_eq!(
            serde_json::to_value(probes).unwrap(),
            json!({
                "readiness": {"handler": "httpGet", "port": "http", "path": "/ready"},
                "liveness": {
                    "handler": "exec", "command": ["sh", "-c", "pg_isready -q"],
                    "periodSeconds": 30, "failureThreshold": 5
                },
                "startup": {"handler": "grpc", "port": "9090", "periodSeconds": 2}
            })
        );
    }

    #[test]
    fn explicitly_local_route_backends_reach_their_service() {
        let route = from_value(json!({
            "apiVersion":"gateway.networking.k8s.io/v1","kind":"HTTPRoute",
            "metadata":{"name":"entry","namespace":"demo"},
            "spec":{"hostnames":["site.example"],"rules":[{"backendRefs":[
               {"name":"web","namespace":"demo","port":80},
               {"name":"other","namespace":"away","port":80}
            ]}]}
        }))
        .unwrap();
        let mut project = project(&snapshot(deployment(&json!([])), &json!({})));
        with_http_routes(&mut project, &[route], &[]);
        assert_eq!(project.route("entry").unwrap().backends, ["web"]);
    }

    #[test]
    fn an_http_route_in_maintenance_or_redirecting_still_names_its_service() {
        let mut snapshot = snapshot(deployment(&json!([])), &json!({}));
        snapshot.services = vec![
            from_value(json!({
                "apiVersion": "v1",
                "kind": "Service",
                "metadata": {"name": "web", "namespace": "demo"},
                "spec": {"selector": {"app": "web"}, "ports": [{"port": 8080}]}
            }))
            .unwrap(),
        ];
        let routes: Vec<zeabur_model::http_route::HttpRoute> = [
            json!({
                "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                "metadata": {"name": "down", "namespace": "demo"},
                "spec": {"hostnames": ["down.example.test"], "rules": [{"backendRefs": [
                    {"name": "web", "port": 8080, "weight": 0},
                    {"name": "error-pages", "port": 8081, "weight": 1}
                ]}]}
            }),
            json!({
                "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                "metadata": {"name": "pages", "namespace": "demo"},
                "spec": {"hostnames": ["pages.example.test"], "rules": [{"backendRefs": [
                    {"name": "error-pages", "port": 8080}
                ]}]}
            }),
            json!({
                "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                "metadata": {"name": "moved", "namespace": "demo"},
                "spec": {"hostnames": ["moved.example.test"], "rules": [
                    {
                        "matches": [{"path": {"type": "PathPrefix", "value": "/"}}],
                        "filters": [{
                            "type": "RequestRedirect",
                            "requestRedirect": {"hostname": "example.test", "statusCode": 301}
                        }]
                    },
                    {"backendRefs": [{"name": "web", "port": 8080}]}
                ]}
            }),
        ]
        .into_iter()
        .map(|route| from_value(route).unwrap())
        .collect();
        let mut without_server = project(&snapshot);
        with_http_routes(&mut without_server, &routes, &snapshot.services);
        let ordinary = without_server.route("down").unwrap();
        assert_eq!(ordinary.maintenance, Vec::<String>::new());
        assert!(ordinary.backends.iter().any(|b| b == "error-pages"));

        snapshot.services.push(from_value(json!({
            "metadata": {"name": "error-pages", "namespace": "demo",
                         "labels": {"zeabur.com/page-server": "true"}},
            "spec": {"ports": [{"name": "pages", "port": 8080}, {"name": "maintenance", "port": 8081}]}
        })).unwrap());
        let mut project = project(&snapshot);
        with_http_routes(&mut project, &routes, &snapshot.services);
        let pages = project.route("pages").unwrap();
        assert_eq!(pages.maintenance, Vec::<String>::new());
        assert_eq!(pages.backends, ["error-pages"]);
        assert_eq!(project.services[0].route_names, ["down", "moved"]);
        let down = project.route("down").unwrap();
        assert_eq!(down.origin.kind, "HTTPRoute");
        assert_eq!(down.maintenance, ["down.example.test"]);
        assert_eq!(down.backends, ["web"]);
        assert_eq!(down.rules[0].service, "web");
        let moved = project.route("moved").unwrap();
        assert_eq!(moved.rules[0].service, "web");
        assert_eq!(moved.redirects[0].to.as_deref(), Some("example.test"));
        assert_eq!(moved.redirects[0].permanent, Some(true));
    }

    #[test]
    fn a_route_whose_spec_does_not_read_is_still_a_row_with_the_gap() {
        let route: zeabur_model::http_route::HttpRoute = from_value(json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
            "metadata": {"name": "odd", "namespace": "demo"},
            "spec": {"hostnames": "odd.example.test"}
        }))
        .unwrap();
        let mut project = project(&snapshot(deployment(&json!([])), &json!({})));
        with_http_routes(&mut project, &[route], &[]);
        let odd = project.route("odd").unwrap();
        let fields: Vec<_> = odd
            .errors
            .iter()
            .flat_map(zeabur_model::Status::causes)
            .map(|c| c.field.as_str())
            .collect();
        assert_eq!(fields, ["spec"]);
    }

    #[test]
    fn a_service_links_the_documentation_its_workload_names() {
        let documented = |url: &str| {
            let mut workload = deployment(&json!([]));
            workload["metadata"]["annotations"] =
                json!({"org.opencontainers.image.documentation": url});
            project(&snapshot(workload, &json!({}))).services[0]
                .workload
                .documentation
                .clone()
        };
        let ghost = "https://oss.zeabur.com/catalog/templates/ghost/";
        assert_eq!(documented(ghost).as_deref(), Some(ghost));
        assert_eq!(documented("javascript:alert(1)"), None);

        let own = snapshot(deployment(&json!([])), &json!({}));
        assert_eq!(project(&own).services[0].workload.documentation, None);
    }

    #[test]
    fn the_page_server_is_the_one_service_with_the_label() {
        let mut snapshot = snapshot(deployment(&json!([])), &json!({}));
        assert_eq!(project(&snapshot).page_server, None);
        let labelled = |kind: &str, name: &str| {
            json!({
                "apiVersion": "v1",
                "kind": kind,
                "metadata": {
                    "name": name,
                    "namespace": "demo",
                    "labels": {"zeabur.com/page-server": "true"}
                }
            })
        };
        snapshot.services = vec![from_value(labelled("Service", "error-pages")).unwrap()];
        snapshot
            .config_maps
            .push(from_value(labelled("ConfigMap", "error-pages")).unwrap());
        assert_eq!(
            project(&snapshot).page_server,
            Some(PageServer {
                service: "error-pages".to_owned(),
                pages: Some("error-pages".to_owned()),
            })
        );
        snapshot
            .services
            .push(from_value(labelled("Service", "other-pages")).unwrap());
        assert_eq!(project(&snapshot).page_server, None);
    }

    #[test]
    fn a_service_lists_its_own_containers_before_its_init_containers() {
        let mut web = deployment(&json!([]));
        web["spec"]["template"]["spec"]["initContainers"] = json!([{"name": "wait-1"}]);
        let snapshot = snapshot(web, &json!({}));
        let service = &project(&snapshot).services[0];
        let names: Vec<(&str, bool)> = service
            .containers
            .iter()
            .map(|c| (c.name.as_str(), c.init))
            .collect();
        assert_eq!(names, [("app", false), ("wait-1", true)]);
    }

    #[test]
    fn an_import_list_another_manager_owns_is_read_only() {
        let snapshot = snapshot(deployment(&owner_of_env_from("helm")), &json!({}));
        let imports = env_from(&snapshot, workloads(&snapshot)[0], "app").unwrap();
        assert!(imports[0].read_only);
    }

    #[test]
    fn an_import_list_zeabur_owns_is_editable() {
        let snapshot = snapshot(deployment(&owner_of_env_from("zeabur")), &json!({}));
        let imports = env_from(&snapshot, workloads(&snapshot)[0], "app").unwrap();
        assert!(!imports[0].read_only);
        assert_eq!(imports[0].key_count, Some(1));
    }

    /// `web` imports the Secret `tokens`, which holds `count` keys and whose managers own
    /// `data.API_KEY` and `stringData.TOKEN`.
    fn secret_import(count: usize) -> Snapshot {
        let mut deployment = deployment(&json!([]));
        deployment["spec"]["template"]["spec"]["containers"][0]["envFrom"] =
            json!([{"secretRef": {"name": "tokens"}}]);
        let mut snapshot = snapshot(deployment, &json!({}));
        snapshot.secrets = vec![
            from_value(json!({
                "apiVersion": "v1",
                "kind": "Secret",
                "metadata": {"name": "tokens", "namespace": "demo", "managedFields": [
                    {"manager": "kubectl", "operation": "Update", "fieldsType": "FieldsV1",
                     "fieldsV1": {"f:data": {".": {}, "f:API_KEY": {}}, "f:type": {}}},
                    {"manager": "zeabur", "operation": "Apply", "fieldsType": "FieldsV1",
                     "fieldsV1": {"f:stringData": {"f:TOKEN": {}}}}
                ]}
            }))
            .unwrap(),
        ];
        snapshot
            .secret_key_counts
            .insert("tokens".to_owned(), count);
        snapshot
    }

    #[test]
    fn a_secret_import_names_its_keys_from_managed_fields() {
        let snapshot = secret_import(2);
        let imports = env_from(&snapshot, workloads(&snapshot)[0], "app").unwrap();
        assert_eq!(
            imports[0].keys,
            Some(vec!["API_KEY".to_owned(), "TOKEN".to_owned()])
        );
    }

    #[test]
    fn a_secret_whose_managed_fields_miss_a_key_gives_only_its_count() {
        let snapshot = secret_import(3);
        let imports = env_from(&snapshot, workloads(&snapshot)[0], "app").unwrap();
        assert_eq!(imports[0].key_count, Some(3));
        assert_eq!(imports[0].keys, None);
    }

    #[test]
    fn a_config_map_import_names_its_keys() {
        let snapshot = snapshot(deployment(&json!([])), &json!({}));
        let imports = env_from(&snapshot, workloads(&snapshot)[0], "app").unwrap();
        assert_eq!(imports[0].keys, Some(vec!["A".to_owned()]));
    }

    #[test]
    fn an_import_of_a_gitops_managed_object_is_read_only() {
        let snapshot = snapshot(
            deployment(&json!([])),
            &json!({"kustomize.toolkit.fluxcd.io/name": "apps"}),
        );
        let imports = env_from(&snapshot, workloads(&snapshot)[0], "app").unwrap();
        assert!(imports[0].read_only);
    }

    #[test]
    fn an_ingress_belongs_to_the_workloads_its_services_select() {
        let mut snapshot = snapshot(deployment(&json!([])), &json!({}));
        snapshot.services.push(
            from_value(json!({
                "apiVersion": "v1",
                "kind": "Service",
                "metadata": {"name": "web", "namespace": "demo"},
                "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
            }))
            .unwrap(),
        );
        snapshot.ingresses.push(
            from_value(json!({
                "apiVersion": "networking.k8s.io/v1",
                "kind": "Ingress",
                "metadata": {"name": "public", "namespace": "demo"},
                "spec": {"rules": [{"host": "example.com", "http": {"paths": [{
                    "path": "/",
                    "pathType": "Prefix",
                    "backend": {"service": {"name": "web", "port": {"number": 80}}}
                }]}}]}
            }))
            .unwrap(),
        );
        let attribution = attribution(&snapshot);
        assert_eq!(
            attribution.objects[&LocalObjectRef::new("networking.k8s.io", "Ingress", "public")]
                .ownership,
            Ownership::Owned
        );
        let route = relations(&snapshot)
            .into_iter()
            .find(|relation| relation.kind == RelationKind::Route)
            .unwrap();
        assert_eq!(
            route.origin.field_path.as_deref(),
            Some("spec.rules[0].http.paths[0].backend.service")
        );
    }

    #[test]
    fn an_autoscaler_and_a_custom_resource_belong_to_the_deployment_they_name_or_it_owns() {
        let mut snapshot = snapshot(deployment(&json!([])), &json!({}));
        snapshot.deployments[0].metadata.uid = Some("web-uid".to_owned());
        let owned_by = |api_version: &str, kind: &str, name: &str, uid: &str| {
            json!([{
                "apiVersion": api_version, "kind": kind, "name": name, "uid": uid, "controller": true
            }])
        };
        snapshot.horizontal_pod_autoscalers.push(
            from_value(json!({
                "apiVersion": "autoscaling/v2",
                "kind": "HorizontalPodAutoscaler",
                "metadata": {"name": "web", "namespace": "demo"},
                "spec": {
                    "scaleTargetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"},
                    "maxReplicas": 3
                }
            }))
            .unwrap(),
        );
        snapshot.others.push(OtherObject {
            api_version: "monitoring.coreos.com/v1".to_owned(),
            kind: "ServiceMonitor".to_owned(),
            metadata: from_value(json!({
                "name": "web",
                "namespace": "demo",
                "uid": "monitor-uid",
                "ownerReferences": owned_by("apps/v1", "Deployment", "web", "web-uid")
            }))
            .unwrap(),
        });
        snapshot.secrets.push(
            from_value(json!({
                "apiVersion": "v1",
                "kind": "Secret",
                "metadata": {
                    "name": "web-monitor-auth",
                    "namespace": "demo",
                    "ownerReferences": owned_by(
                        "monitoring.coreos.com/v1", "ServiceMonitor", "web", "monitor-uid"
                    )
                }
            }))
            .unwrap(),
        );

        let attribution = attribution(&snapshot);
        let web = vec![WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        }];
        for object in [
            LocalObjectRef::new("autoscaling", "HorizontalPodAutoscaler", "web"),
            LocalObjectRef::new("monitoring.coreos.com", "ServiceMonitor", "web"),
            LocalObjectRef::new("", "Secret", "web-monitor-auth"),
        ] {
            assert_eq!(attribution.objects[&object].owners, web, "{object:?}");
        }
        let kinds: Vec<RelationKind> = relations(&snapshot)
            .into_iter()
            .filter(|relation| relation.object.kind != "ConfigMap")
            .map(|relation| relation.kind)
            .collect();
        assert_eq!(
            kinds,
            [
                RelationKind::Owner,
                RelationKind::ScaleTarget,
                RelationKind::Owner
            ]
        );
    }

    #[test]
    fn a_service_says_what_kind_of_data_store_it_is() {
        let workload = |kind: &str, name: &str, images: &[&str]| {
            let containers: Vec<_> = images
                .iter()
                .enumerate()
                .map(|(index, image)| json!({"name": format!("c{index}"), "image": image}))
                .collect();
            json!({
                "apiVersion": "apps/v1",
                "kind": kind,
                "metadata": {"name": name, "namespace": "demo"},
                "spec": {
                    "selector": {"matchLabels": {"app": name}},
                    "template": {
                        "metadata": {"labels": {"app": name}},
                        "spec": {"containers": containers}
                    }
                }
            })
        };
        let snapshot = Snapshot {
            namespace: "demo".to_owned(),
            deployments: vec![
                from_value(workload("Deployment", "web", &["nginx:1.27"])).unwrap(),
                // A sidecar's image counts, not only the first container's.
                from_value(workload(
                    "Deployment",
                    "cache",
                    &["ghcr.io/acme/exporter:1", "valkey/valkey:8"],
                ))
                .unwrap(),
                from_value(workload(
                    "Deployment",
                    "ch",
                    &["clickhouse/clickhouse-server:25.8"],
                ))
                .unwrap(),
            ],
            stateful_sets: vec![
                from_value(workload("StatefulSet", "db", &["postgres:16"])).unwrap(),
            ],
            ..Snapshot::default()
        };
        let kinds: Vec<_> = project(&snapshot)
            .services
            .into_iter()
            .map(|service| (service.workload.name, service.data_store))
            .collect();
        assert_eq!(
            kinds,
            [
                ("cache".to_owned(), Some(DataStore::Redis)),
                ("ch".to_owned(), Some(DataStore::Search)),
                ("web".to_owned(), None),
                ("db".to_owned(), Some(DataStore::Postgres)),
            ]
        );
    }
}
