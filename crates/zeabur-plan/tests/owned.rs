//! What deleting a service takes with it, for snapshot objects the fixtures cannot hold.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use serde_json::{from_value, json};
    use zeabur_graph::placement::{Input, place};
    use zeabur_graph::{OtherObject, Snapshot, evidence, workloads};
    use zeabur_model::http_route::HttpRoute;
    use zeabur_model::placement::RootKind;
    use zeabur_model::{WorkloadKind, WorkloadRef};
    use zeabur_plan::{Warning, owned};
    use zeabur_test_support::fixtures::load_from;

    fn deployment(name: &str) -> serde_json::Value {
        json!({
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "metadata": {"name": name, "namespace": "demo", "uid": format!("d-{name}")},
            "spec": {
                "selector": {"matchLabels": {"app": name}},
                "template": {
                    "metadata": {"labels": {"app": name}},
                    "spec": {"containers": [{"name": "app", "image": "example/app:1"}]}
                }
            }
        })
    }

    #[test]
    fn a_custom_kind_named_like_a_service_does_not_share_it() {
        let snapshot = Snapshot {
            namespace: "demo".to_owned(),
            deployments: vec![
                from_value(deployment("web")).unwrap(),
                from_value(deployment("api")).unwrap(),
            ],
            services: vec![
                from_value(json!({
                    "apiVersion": "v1",
                    "kind": "Service",
                    "metadata": {
                        "name": "web",
                        "namespace": "demo",
                        "labels": {"app.kubernetes.io/name": "web"}
                    },
                    "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
                }))
                .unwrap(),
            ],
            others: vec![OtherObject {
                api_version: "example.com/v1".to_owned(),
                kind: "Service".to_owned(),
                metadata: from_value(json!({
                    "name": "web",
                    "namespace": "demo",
                    "ownerReferences": [{
                        "apiVersion": "apps/v1", "kind": "Deployment", "name": "api",
                        "uid": "d-api", "controller": true
                    }]
                }))
                .unwrap(),
            }],
            ..Snapshot::default()
        };
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let plan = owned(&snapshot, &evidence(&snapshot), &[], &web);
        let deleted: Vec<&str> = plan.offered.iter().map(|(_, name)| name.as_str()).collect();
        assert_eq!(deleted, ["web"]);
    }

    /// The delete review and the project's map read the same relations: what deleting a service
    /// offers to delete is placed at that service.
    #[test]
    fn what_a_deleted_service_takes_belongs_to_it_on_the_map() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        for case in load_from(&root, "mutation").unwrap() {
            let mut snapshot = Snapshot::default();
            let mut http_routes = Vec::new();
            for object in &case.input {
                if object["kind"] == "HTTPRoute" {
                    http_routes.push(HttpRoute::from_value(object.clone()).unwrap());
                } else {
                    snapshot.insert(object.clone()).unwrap();
                }
            }
            let placement = place(&Input {
                snapshot: &snapshot,
                http_routes: &http_routes,
                declarations: &[],
                read_kinds: &BTreeSet::new(),
            });
            let evidence = evidence(&snapshot);
            for workload in workloads(&snapshot) {
                let service = workload.reference();
                let is_service = placement.objects.iter().any(|o| {
                    o.object.kind == service.kind.as_str()
                        && o.object.name == service.name
                        && o.roots.iter().any(|r| r.kind == RootKind::Service)
                });
                if !is_service {
                    continue;
                }
                for (resource, name) in owned(&snapshot, &evidence, &http_routes, &service).offered
                {
                    let object = placement
                        .objects
                        .iter()
                        .find(|o| {
                            o.resource.as_ref() == Some(&resource.resource) && o.object.name == name
                        })
                        .unwrap_or_else(|| panic!("{}: {name} is not on the map", case.name));
                    assert!(
                        object
                            .roots
                            .iter()
                            .any(|r| r.kind == RootKind::Service && r.object.name == service.name),
                        "{}: {} {name} does not belong to {}: {object:?}",
                        case.name,
                        resource.resource,
                        service.name,
                    );
                }
            }
        }
    }

    /// cert-manager deletes the Secret of its own Certificate with the Ingress; Knative also has a
    /// Certificate.
    #[test]
    fn only_a_certificate_of_cert_manager_takes_its_secret() {
        let stays = |api_version: &str| {
            let snapshot = Snapshot {
                namespace: "demo".to_owned(),
                deployments: vec![from_value(deployment("web")).unwrap()],
                services: vec![
                    from_value(json!({
                        "metadata": {"name": "web", "namespace": "demo"},
                        "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
                    }))
                    .unwrap(),
                ],
                ingresses: vec![
                    from_value(json!({
                        "metadata": {"name": "web", "namespace": "demo"},
                        "spec": {
                            "tls": [{"hosts": ["web.example.com"], "secretName": "web-tls"}],
                            "rules": [{"host": "web.example.com", "http": {"paths": [{
                                "path": "/", "pathType": "Prefix",
                                "backend": {"service": {"name": "web", "port": {"number": 80}}}
                            }]}}]
                        }
                    }))
                    .unwrap(),
                ],
                secrets: vec![
                    from_value(json!({
                        "type": "kubernetes.io/tls",
                        "metadata": {
                            "name": "web-tls",
                            "namespace": "demo",
                            "ownerReferences": [{
                                "apiVersion": api_version, "kind": "Certificate",
                                "name": "web-tls", "uid": "c", "controller": true
                            }]
                        }
                    }))
                    .unwrap(),
                ],
                ..Snapshot::default()
            };
            let web = WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: "web".to_owned(),
            };
            let plan = owned(&snapshot, &evidence(&snapshot), &[], &web);
            let (_, stays) = plan.choose(None);
            stays
                .iter()
                .any(|w| matches!(w, Warning::Stays { object, .. } if object.name == "web-tls"))
        };
        assert!(!stays("cert-manager.io/v1"));
        assert!(stays("networking.internal.knative.dev/v1alpha1"));
    }
}
