//! Project → change → re-project: a planned object, put back in the snapshot, projects to
//! exactly the change asked for, and nothing else in the project moves.
//!
//! The namespaces are generated: several workloads, each with or without a Service, an
//! imported ConfigMap and an Ingress that already routes to it, so the properties cover the
//! branches the planner takes on what is already there [quickcheck].
//!
//! [quickcheck]: https://www.cs.tufts.edu/comp/150FP/archive/john-hughes/quick.pdf

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use proptest::prelude::*;
    use serde_json::{Value, from_value, json};
    use zeabur_graph::{Snapshot, project};
    use zeabur_model::{Project, Resource, Service, WorkloadKind, WorkloadRef};
    use zeabur_plan::rules::EnvEdit;
    use zeabur_plan::{
        Change, DataEdit, DataKind, Input, Plan, PlanRequest, Reads, ResourceRef, plan,
    };

    /// One generated workload.
    #[derive(Debug, Clone)]
    struct Spec {
        name: String,
        /// Literal variables, in the order the container lists them.
        env: BTreeMap<String, String>,
        /// A Service selects its pods.
        exposed: bool,
        /// It imports a ConfigMap of its own with `envFrom`.
        config: bool,
        /// The hosts of an Ingress that already routes to its Service (exposed workloads only).
        hosts: BTreeSet<String>,
    }

    /// A variable name, from a small alphabet so sets and removals meet existing names.
    fn name() -> impl Strategy<Value = String> {
        prop::sample::select(vec!["A", "B", "C", "D", "LOG_LEVEL", "MODE"]).prop_map(str::to_owned)
    }

    /// A literal value. It starts with a digit, so it never names a generated Service and
    /// cannot add an inferred connection of its own.
    fn value() -> impl Strategy<Value = String> {
        "[0-9][a-z0-9]{0,5}"
    }

    fn host() -> impl Strategy<Value = String> {
        "[a-z]{1,8}".prop_map(|label| format!("{label}.example.test"))
    }

    fn spec() -> impl Strategy<Value = Spec> {
        (
            "[a-z]{3,8}",
            prop::collection::btree_map(name(), value(), 0..4),
            any::<bool>(),
            any::<bool>(),
            prop::collection::btree_set(host(), 0..3),
        )
            .prop_map(|(name, env, exposed, config, hosts)| Spec {
                name,
                env,
                exposed,
                config,
                hosts: if exposed { hosts } else { BTreeSet::new() },
            })
    }

    /// One to four workloads with distinct names and distinct hosts.
    fn namespace() -> impl Strategy<Value = Vec<Spec>> {
        prop::collection::vec(spec(), 1..5).prop_map(|mut specs| {
            let mut names = BTreeSet::new();
            specs.retain(|s| names.insert(s.name.clone()));
            let mut hosts = BTreeSet::new();
            for s in &mut specs {
                s.hosts.retain(|h| hosts.insert(h.clone()));
            }
            specs
        })
    }

    fn build(specs: &[Spec]) -> Snapshot {
        let mut snapshot = Snapshot {
            namespace: "demo".to_owned(),
            ..Snapshot::default()
        };
        for s in specs {
            let env: Vec<Value> = s
                .env
                .iter()
                .map(|(name, value)| json!({"name": name, "value": value}))
                .collect();
            let env_from = if s.config {
                json!([{"configMapRef": {"name": format!("{}-config", s.name)}}])
            } else {
                json!([])
            };
            snapshot.deployments.push(
                from_value(json!({
                    "apiVersion": "apps/v1", "kind": "Deployment",
                    "metadata": {"name": s.name, "namespace": "demo", "resourceVersion": "1"},
                    "spec": {
                        "selector": {"matchLabels": {"app": s.name}},
                        "template": {
                            "metadata": {"labels": {"app": s.name}},
                            "spec": {"containers": [{"name": "app", "image": "example/app:1",
                                                     "env": env, "envFrom": env_from}]}
                        }
                    }
                }))
                .unwrap(),
            );
            if s.config {
                snapshot.config_maps.push(
                    from_value(json!({
                        "metadata": {"name": format!("{}-config", s.name), "namespace": "demo"},
                        "data": {"IMPORTED": "1"}
                    }))
                    .unwrap(),
                );
            }
            if s.exposed {
                snapshot.services.push(
                    from_value(json!({
                        "apiVersion": "v1", "kind": "Service",
                        "metadata": {"name": s.name, "namespace": "demo"},
                        "spec": {"selector": {"app": s.name}, "ports": [{"name": "http", "port": 8080}]}
                    }))
                    .unwrap(),
                );
            }
            if !s.hosts.is_empty() {
                let rules: Vec<Value> = s
                    .hosts
                    .iter()
                    .map(|h| {
                        json!({"host": h, "http": {"paths": [{"path": "/", "pathType": "Prefix",
                            "backend": {"service": {"name": s.name, "port": {"number": 8080}}}}]}})
                    })
                    .collect();
                snapshot.ingresses.push(
                    from_value(json!({
                        "apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                        "metadata": {"name": format!("{}-routes", s.name), "namespace": "demo",
                                     "resourceVersion": "1"},
                        "spec": {"rules": rules}
                    }))
                    .unwrap(),
                );
            }
        }
        snapshot
    }

    /// Two exposed workloads, `web` with `env` and `other` with `KEEP=1`.
    fn snapshot(env: &[(String, String)]) -> Snapshot {
        let spec = |name: &str, env: BTreeMap<String, String>| Spec {
            name: name.to_owned(),
            env,
            exposed: true,
            config: false,
            hosts: BTreeSet::new(),
        };
        build(&[
            spec("web", env.iter().cloned().collect()),
            spec(
                "other",
                BTreeMap::from([("KEEP".to_owned(), "1".to_owned())]),
            ),
        ])
    }

    fn deployment(name: &str) -> WorkloadRef {
        WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: name.to_owned(),
        }
    }

    fn web() -> WorkloadRef {
        deployment("web")
    }

    fn planned(snapshot: &Snapshot, changes: Vec<Change>) -> Plan {
        let secrets = BTreeMap::new();
        let objects: Vec<zeabur_plan::Fetched> = snapshot
            .deployments
            .iter()
            .map(|d| zeabur_plan::Fetched {
                resource: deployments(),
                name: d.metadata.name.clone().unwrap(),
                object: serde_json::to_value(d).unwrap(),
            })
            .collect();
        plan(
            Input {
                reads: &Reads {
                    secret_values: &secrets,
                    objects: &objects,
                    ..Reads::default()
                },
                ..Input::new(snapshot, "2026-10-15T00:00:00Z")
            },
            &PlanRequest { changes },
        )
        .unwrap()
    }

    /// The snapshot with every planned object put in place of the one it was computed from.
    fn after(snapshot: &Snapshot, plan: &Plan) -> Snapshot {
        let mut next = snapshot.clone();
        for object in &plan.objects {
            let raw = match &object.write {
                zeabur_plan::Write::Create { body, .. } => body.clone(),
                zeabur_plan::Write::Patch { operations, .. } => {
                    zeabur_plan::json::apply_patch(object.raw_before.as_ref().unwrap(), operations)
                        .unwrap()
                }
                zeabur_plan::Write::MergePatch { .. }
                | zeabur_plan::Write::Apply { .. }
                | zeabur_plan::Write::Delete { .. }
                | zeabur_plan::Write::EphemeralContainers { .. } => {
                    panic!("expected create or patch")
                }
            };
            match object.target.kind.as_str() {
                "Deployment" => {
                    next.deployments.retain(|d| {
                        d.metadata.name.as_deref() != Some(object.target.name.as_str())
                    });
                    next.deployments.push(from_value(raw).unwrap());
                }
                "Ingress" => {
                    next.ingresses.retain(|i| {
                        i.metadata.name.as_deref() != Some(object.target.name.as_str())
                    });
                    next.ingresses.push(from_value(raw).unwrap());
                }
                "Service" => {
                    next.services.retain(|s| {
                        s.metadata.name.as_deref() != Some(object.target.name.as_str())
                    });
                    next.services.push(from_value(raw).unwrap());
                }
                "ConfigMap" => {
                    next.config_maps.retain(|c| {
                        c.metadata.name.as_deref() != Some(object.target.name.as_str())
                    });
                    next.config_maps.push(from_value(raw).unwrap());
                }
                other => panic!("unexpected {other}"),
            }
        }
        next
    }

    fn service<'a>(project: &'a Project, name: &str) -> &'a Service {
        project
            .services
            .iter()
            .find(|s| s.workload.name == name)
            .unwrap()
    }

    fn literal_env(project: &Project, name: &str) -> Vec<(String, String)> {
        service(project, name).containers[0]
            .env
            .iter()
            .map(|e| (e.name.clone(), e.value.clone().unwrap_or_default()))
            .collect()
    }

    fn hosts(project: &Project, name: &str) -> BTreeSet<String> {
        project
            .routes_of(service(project, name))
            .flat_map(|r| r.rules.iter())
            .filter_map(|r| r.host.clone())
            .collect()
    }

    /// Every service but `target` projects exactly as before, and so do the connections
    /// between services and the resources `target` does not own.
    fn nothing_else_moved(
        before: &Project,
        projected: &Project,
        target: &str,
    ) -> Result<(), TestCaseError> {
        for b in before.services.iter().filter(|s| s.workload.name != target) {
            let p = service(projected, &b.workload.name);
            prop_assert_eq!(b, p);
            prop_assert_eq!(
                before.endpoints_of(b).collect::<Vec<_>>(),
                projected.endpoints_of(p).collect::<Vec<_>>()
            );
            prop_assert_eq!(
                before.routes_of(b).collect::<Vec<_>>(),
                projected.routes_of(p).collect::<Vec<_>>()
            );
        }
        let others = |project: &Project| -> Vec<Resource> {
            project
                .resources
                .iter()
                .filter(|r| !r.attribution.owners.iter().any(|o| o.name == target))
                .cloned()
                .collect()
        };
        prop_assert_eq!(others(projected), others(before));
        prop_assert_eq!(&projected.connections, &before.connections);
        Ok(())
    }

    fn deployments() -> ResourceRef {
        ResourceRef {
            group: "apps".to_owned(),
            version: "v1".to_owned(),
            resource: "deployments".to_owned(),
        }
    }

    fn image(project: &Project, name: &str) -> Option<String> {
        project
            .services
            .iter()
            .find(|s| s.workload.name == name)
            .and_then(|s| s.containers.first())
            .and_then(|c| c.image.clone())
    }

    proptest! {
        #[test]
        fn env_changes_project_back_to_exactly_what_was_asked(
            specs in namespace(),
            sets in prop::collection::btree_map(name(), value(), 0..3),
            removals in prop::collection::btree_set(name(), 0..3),
        ) {
            let target = specs[0].name.clone();
            let initial: Vec<(String, String)> = specs[0].env.clone().into_iter().collect();
            let snapshot = build(&specs);
            let removals: Vec<String> = removals
                .into_iter()
                .filter(|n| initial.iter().any(|(e, _)| e == n) && !sets.contains_key(n))
                .collect();
            let mut edits: Vec<EnvEdit> = sets
                .iter()
                .map(|(name, value)| EnvEdit { op: "set".to_owned(), name: name.clone(), value: Some(value.clone()), value_from: None })
                .collect();
            edits.extend(removals.iter().map(|name| EnvEdit { op: "remove".to_owned(), name: name.clone(), value: None, value_from: None }));
            prop_assume!(!edits.is_empty());
            let before = project(&snapshot);
            let plan = planned(&snapshot, vec![Change::Env { workload: deployment(&target), container: None, changes: edits }]);
            prop_assert_eq!(plan.objects.len(), 1, "one write for one object");
            let projected = project(&after(&snapshot, &plan));

            // What was asked: every set variable has its value, every removed one is gone, the
            // others are unchanged and keep their order.
            let mut expected: Vec<(String, String)> = initial
                .iter()
                .filter(|(n, _)| !removals.contains(n))
                .map(|(n, v)| (n.clone(), sets.get(n).cloned().unwrap_or_else(|| v.clone())))
                .collect();
            for (n, v) in &sets {
                if !initial.iter().any(|(e, _)| e == n) {
                    expected.push((n.clone(), v.clone()));
                }
            }
            prop_assert_eq!(literal_env(&projected, &target), expected);
            // Imports are not variables the person edited.
            prop_assert_eq!(&service(&projected, &target).containers[0].imported_env, &service(&before, &target).containers[0].imported_env);
            prop_assert_eq!(&projected.resources, &before.resources);
            nothing_else_moved(&before, &projected, &target)?;
        }

        #[test]
        fn a_new_domain_projects_onto_its_workload_only(specs in namespace(), new in host()) {
            // The target has a Service; whether an Ingress already routes to it decides
            // between extending that Ingress and creating one.
            let mut specs = specs;
            specs[0].exposed = true;
            let target = specs[0].name.clone();
            prop_assume!(specs.iter().all(|s| !s.hosts.contains(&new)));
            let snapshot = build(&specs);
            let before = project(&snapshot);
            let plan = planned(&snapshot, vec![Change::AddDomain(zeabur_plan::AddDomainChange { workload: deployment(&target), hostname: new.clone(), certificate: None, ingress: false, parent: None })]);
            prop_assert_eq!(plan.objects.len(), 1, "one write for one object");
            let projected = project(&after(&snapshot, &plan));
            let mut expected = specs[0].hosts.clone();
            expected.insert(new);
            prop_assert_eq!(hosts(&projected, &target), expected);
            nothing_else_moved(&before, &projected, &target)?;
        }
    }

    proptest! {
        #[test]
        fn compute_changes_project_back(
            replicas in 0_i32..20,
            cpu in 1_u32..4000,
            memory in 16_u32..4096,
            headroom in 0_u32..4096,
        ) {
            let snapshot = snapshot(&[]);
            let before = project(&snapshot);
            let requests = BTreeMap::from([
                ("cpu".to_owned(), Some(format!("{cpu}m"))),
                ("memory".to_owned(), Some(format!("{memory}Mi"))),
            ]);
            let limits = BTreeMap::from([("memory".to_owned(), Some(format!("{}Mi", memory + headroom)))]);
            let plan = planned(&snapshot, vec![
                Change::Scale { workload: web(), replicas },
                Change::Resources { workload: web(), container: None, requests, limits },
            ]);
            prop_assert_eq!(plan.objects.len(), 1, "one write for one object");
            let projected = project(&after(&snapshot, &plan));
            let service = service(&projected, "web");
            prop_assert_eq!(service.workload.replicas.as_ref().map(|r| r.desired), Some(replicas));
            let resources = service.containers[0].resources.clone().unwrap();
            let written = |list: &zeabur_model::ResourceList, name: &str| list.get(name).map(str::to_owned);
            prop_assert_eq!(written(&resources.requests, "cpu"), Some(format!("{cpu}m")));
            prop_assert_eq!(written(&resources.requests, "memory"), Some(format!("{memory}Mi")));
            prop_assert_eq!(written(&resources.limits, "memory"), Some(format!("{}Mi", memory + headroom)));
            prop_assert_eq!(resources.limits.get("cpu"), None);
            prop_assert_eq!(literal_env(&projected, "other"), literal_env(&before, "other"));
            prop_assert_eq!(projected.connections, before.connections);
        }

        #[test]
        fn a_yaml_edit_projects_back_to_the_edit(tag in "[a-z0-9]{1,8}", label in "[a-z]{1,6}") {
            let snapshot = snapshot(&[("A".to_owned(), "1".to_owned())]);
            let before = project(&snapshot);
            let web_object = snapshot.deployments.iter().find(|d| d.metadata.name.as_deref() == Some("web")).unwrap();
            let mut edited = serde_json::to_value(web_object).unwrap();
            edited["spec"]["template"]["spec"]["containers"][0]["image"] = json!(format!("example/app:{tag}"));
            edited["metadata"]["labels"] = json!({"team": label});
            let yaml = serde_json::to_string(&edited).unwrap();
            let plan = planned(&snapshot, vec![Change::Edit { resource: deployments(), name: "web".to_owned(), yaml, base: None, spec_only: false }]);
            // The YAML the plan dialog shows is the objects as planned.
            let want = format!("image: example/app:{tag}");
            let written = |yaml: &Option<String>| {
                yaml.as_deref().map(|y| y.lines().any(|l| l.trim().trim_start_matches("- ") == want))
            };
            prop_assert_eq!(written(&plan.objects[0].after_yaml), Some(true));
            prop_assert_eq!(written(&plan.objects[0].before_yaml), Some(tag == "1"));
            let next = after(&snapshot, &plan);
            let projected = project(&next);
            prop_assert_eq!(image(&projected, "web"), Some(format!("example/app:{tag}")));
            prop_assert_eq!(literal_env(&projected, "web"), literal_env(&before, "web"));
            prop_assert_eq!(image(&projected, "other"), image(&before, "other"));
            let web = next.deployments.iter().find(|d| d.metadata.name.as_deref() == Some("web")).unwrap();
            prop_assert_eq!(web.metadata.labels.as_ref().and_then(|l| l.get("team")), Some(&label));
            prop_assert_eq!(web.metadata.resource_version.as_deref(), Some("1"), "server fields stay");
        }
    }

    /// How the Service of a port case names the port it sends traffic to.
    #[derive(Debug, Clone, Copy)]
    enum Target {
        Number,
        Name,
        /// No `targetPort`: the Service's own `port` is the container's.
        Absent,
    }

    /// What the readiness probe of a port case checks.
    #[derive(Debug, Clone, Copy)]
    enum Check {
        None,
        HttpNumber,
        HttpName,
        TcpNumber,
    }

    /// `web` listens on `from`, and the pieces of the project that follow its port.
    #[derive(Debug, Clone)]
    #[expect(
        clippy::struct_excessive_bools,
        reason = "a generated case of independent switches"
    )]
    struct PortCase {
        from: i32,
        to: i32,
        /// The entry that declares `from` is named `http` (otherwise it has no name).
        named: bool,
        /// The container declares `from` at all.
        declared: bool,
        /// The container and the Service also have a UDP port with the same number.
        udp: bool,
        /// `PORT` is already a variable of the container, with the old number.
        port_env: bool,
        target: Target,
        check: Check,
        /// Another workload `web2` has the labels the Service selects.
        shared: bool,
    }

    fn port_case() -> impl Strategy<Value = PortCase> {
        (
            prop::sample::select(vec![8080, 3000, 5000]),
            prop::sample::select(vec![4000, 9000]),
            (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()),
            (0_usize..3, 0_usize..4, any::<bool>()),
        )
            .prop_map(
                |(from, to, (named, declared, udp, port_env), (target, check, shared))| {
                    let declared = declared || named;
                    PortCase {
                        from,
                        to,
                        named,
                        declared,
                        udp,
                        port_env,
                        target: match target {
                            1 if named => Target::Name,
                            2 => Target::Absent,
                            _ => Target::Number,
                        },
                        check: match check {
                            1 => Check::HttpNumber,
                            2 if named => Check::HttpName,
                            3 => Check::TcpNumber,
                            _ => Check::None,
                        },
                        shared,
                    }
                },
            )
    }

    fn workload_json(name: &str, labels: &Value, container: &Value) -> Value {
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": "demo", "resourceVersion": "1"},
            "spec": {
                "selector": {"matchLabels": {"app": name}},
                "template": {"metadata": {"labels": labels},
                             "spec": {"containers": [container]}}
            }
        })
    }

    /// `web` as the case describes it, a Service of `web` beside an unrelated `other` whose
    /// Service also sends to `from`, and `web2` when the Service is shared.
    fn port_snapshot(case: &PortCase) -> Snapshot {
        let mut snapshot = build(&[Spec {
            name: "other".to_owned(),
            env: BTreeMap::new(),
            exposed: true,
            config: false,
            hosts: BTreeSet::new(),
        }]);
        snapshot.services[0]
            .spec
            .as_mut()
            .unwrap()
            .ports
            .as_mut()
            .unwrap()[0]
            .target_port = Some(from_value(json!(case.from)).unwrap());
        let mut ports = Vec::new();
        if case.declared {
            ports.push(if case.named {
                json!({"name": "http", "containerPort": case.from})
            } else {
                json!({"containerPort": case.from})
            });
        }
        if case.udp {
            ports.push(json!({"name": "dns", "containerPort": case.from, "protocol": "UDP"}));
        }
        let mut env = vec![json!({"name": "KEEP", "value": "1"})];
        if case.port_env {
            env.push(json!({"name": "PORT", "value": case.from.to_string()}));
        }
        let mut container = json!({"name": "app", "image": "example/app:1", "env": env,
            "livenessProbe": {"tcpSocket": {"port": 9999}}});
        if !ports.is_empty() {
            container["ports"] = json!(ports);
        }
        container["readinessProbe"] = match case.check {
            Check::None => Value::Null,
            Check::HttpNumber => json!({"httpGet": {"path": "/", "port": case.from}}),
            Check::HttpName => json!({"httpGet": {"path": "/", "port": "http"}}),
            Check::TcpNumber => json!({"tcpSocket": {"port": case.from}}),
        };
        let labels = json!({"app": "web", "tier": "web"});
        snapshot
            .deployments
            .push(from_value(workload_json("web", &labels, &container)).unwrap());
        if case.shared {
            let labels = json!({"app": "web2", "tier": "web"});
            let sibling = json!({"name": "app", "image": "example/app:1"});
            snapshot
                .deployments
                .push(from_value(workload_json("web2", &labels, &sibling)).unwrap());
        }
        let (port, target) = match case.target {
            Target::Number => (80, Some(json!(case.from))),
            Target::Name => (80, Some(json!("http"))),
            Target::Absent => (case.from, None),
        };
        let mut service_port = json!({"name": "http", "port": port});
        if let Some(target) = target {
            service_port["targetPort"] = target;
        }
        let mut service_ports = vec![service_port];
        if case.udp {
            service_ports.push(json!({"name": "dns", "protocol": "UDP", "port": case.from,
                                      "targetPort": case.from}));
        }
        let selector = if case.shared {
            json!({"tier": "web"})
        } else {
            json!({"app": "web"})
        };
        snapshot.services.push(
            from_value(json!({
                "apiVersion": "v1", "kind": "Service",
                "metadata": {"name": "web", "namespace": "demo"},
                "spec": {"selector": selector, "ports": service_ports}
            }))
            .unwrap(),
        );
        snapshot
    }

    fn move_port(case: &PortCase) -> Change {
        Change::Port {
            workload: web(),
            container: None,
            from: case.from,
            to: case.to,
        }
    }

    fn raw<T: serde::Serialize>(object: &T) -> Value {
        serde_json::to_value(object).unwrap()
    }

    proptest! {
        #[test]
        fn a_port_move_follows_the_container_probes_and_service_and_nothing_else(case in port_case()) {
            let snapshot = port_snapshot(&case);
            let before = project(&snapshot);
            let request = PlanRequest { changes: vec![move_port(&case)] };
            let secrets = BTreeMap::new();
            let result = plan(
                Input {
                    reads: &Reads { secret_values: &secrets, ..Reads::default() },
                    ..Input::new(&snapshot, "2026-10-15T00:00:00Z")
                },
                &request,
            );
            if case.shared {
                // One target number serves every pod a Service selects, so it is refused.
                let error = result.unwrap_err();
                prop_assert_eq!(error.code, "shared_service");
                return Ok(());
            }
            let plan = result.unwrap();
            prop_assert!(plan.objects.iter().all(|o| o.target.name == "web"), "only web's objects are written");
            let next = after(&snapshot, &plan);
            let projected = project(&next);

            // The container listens on `to` (over TCP) and no longer on `from`; the UDP port
            // with the old number stays.
            let ports = &service(&projected, "web").containers[0].ports;
            let tcp: Vec<i32> = ports
                .iter()
                .filter(|p| matches!(p.protocol.as_deref(), None | Some("TCP")))
                .map(|p| p.port)
                .collect();
            prop_assert_eq!(tcp, vec![case.to]);
            let udp: Vec<i32> = ports
                .iter()
                .filter(|p| p.protocol.as_deref() == Some("UDP"))
                .map(|p| p.port)
                .collect();
            prop_assert_eq!(udp, if case.udp { vec![case.from] } else { vec![] });

            // PORT is `to`, whether or not it was set before; the other variables stay.
            let env = literal_env(&projected, "web");
            prop_assert_eq!(
                env.iter().filter(|(n, _)| n == "PORT").cloned().collect::<Vec<_>>(),
                vec![("PORT".to_owned(), case.to.to_string())]
            );
            prop_assert_eq!(
                env.iter().filter(|(n, _)| n != "PORT").cloned().collect::<Vec<_>>(),
                vec![("KEEP".to_owned(), "1".to_owned())]
            );

            // The probes that checked the port check `to`; the one that checked another does not move.
            let web_object = next.deployments.iter().find(|d| d.metadata.name.as_deref() == Some("web")).unwrap();
            let container = raw(web_object)["spec"]["template"]["spec"]["containers"][0].clone();
            prop_assert_eq!(&container["livenessProbe"]["tcpSocket"]["port"], &json!(9999));
            let readiness = &container["readinessProbe"];
            match case.check {
                Check::None => prop_assert_eq!(readiness, &Value::Null),
                Check::HttpNumber | Check::HttpName => prop_assert_eq!(&readiness["httpGet"]["port"], &json!(case.to)),
                Check::TcpNumber => prop_assert_eq!(&readiness["tcpSocket"]["port"], &json!(case.to)),
            }

            // The Service sends to `to` and keeps its own port and its UDP port.
            let service_object = next.services.iter().find(|s| s.metadata.name.as_deref() == Some("web")).unwrap();
            let ports = raw(service_object)["spec"]["ports"].clone();
            let (own, sends) = match case.target {
                Target::Number | Target::Name => (80, case.to),
                Target::Absent => (case.from, case.to),
            };
            prop_assert_eq!(&ports[0]["port"], &json!(own));
            prop_assert_eq!(&ports[0]["targetPort"], &json!(sends));
            if case.udp {
                prop_assert_eq!(&ports[1], &json!({"name": "dns", "protocol": "UDP", "port": case.from, "targetPort": case.from}));
            }

            // `other` keeps its Service to `from`, and nothing it is connected to moves.
            let other_service = next.services.iter().find(|s| s.metadata.name.as_deref() == Some("other")).unwrap();
            prop_assert_eq!(&raw(other_service)["spec"]["ports"][0]["targetPort"], &json!(case.from));
            nothing_else_moved(&before, &projected, "web")?;
        }
    }

    /// The three readers of a shared ConfigMap, a bystander that reads another one, and
    /// `extra` workloads that read none.
    fn shared_config(extra: &[Spec]) -> Snapshot {
        let mut snapshot = build(extra);
        let configmap = |name: &str| {
            from_value(json!({
                "metadata": {"name": name, "namespace": "demo", "resourceVersion": "1"},
                "data": {"A": "1", "B": "2"}
            }))
            .unwrap()
        };
        snapshot.config_maps.push(configmap("shared"));
        snapshot.config_maps.push(configmap("private"));
        let reader = |name: &str, container: Value, volumes: Value| {
            let mut spec = json!({"containers": [container]});
            spec["volumes"] = volumes;
            from_value(json!({
                "apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": {"name": name, "namespace": "demo", "resourceVersion": "1"},
                "spec": {"selector": {"matchLabels": {"app": name}},
                         "template": {"metadata": {"labels": {"app": name}}, "spec": spec}}
            }))
            .unwrap()
        };
        let mount = json!([{"name": "config", "mountPath": "/etc/app"}]);
        let app = |extra: Value| {
            let mut container = json!({"name": "app", "image": "example/app:1"});
            container
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            container
        };
        snapshot.deployments.extend([
            reader(
                "c-env",
                app(json!({"envFrom": [{"configMapRef": {"name": "shared"}}]})),
                json!([]),
            ),
            reader(
                "c-volume",
                app(json!({"volumeMounts": mount})),
                json!([{"name": "config", "configMap": {"name": "shared"}}]),
            ),
            reader(
                "c-projected",
                app(json!({"volumeMounts": mount})),
                json!([{"name": "config", "projected": {"sources": [
                    {"secret": {"name": "unrelated"}},
                    {"configMap": {"name": "shared", "items": [{"key": "A", "path": "a"}]}}
                ]}}]),
            ),
            reader(
                "c-private",
                app(json!({"envFrom": [{"configMapRef": {"name": "private"}}]})),
                json!([]),
            ),
        ]);
        snapshot
    }

    proptest! {
        #[test]
        fn a_shared_configmap_edit_reaches_exactly_its_readers_and_the_data_lands(
            extra in namespace(),
            sets in prop::collection::btree_map(name(), value(), 0..3),
            removal in prop::option::of(prop::sample::select(vec!["A", "B"])),
        ) {
            let removal = removal.filter(|key| !sets.contains_key(*key));
            let mut edits: Vec<DataEdit> = sets
                .iter()
                .map(|(key, value)| DataEdit { op: "set".to_owned(), key: key.clone(), value: Some(value.clone()) })
                .collect();
            edits.extend(removal.map(|key| DataEdit { op: "remove".to_owned(), key: key.to_owned(), value: None }));
            prop_assume!(!edits.is_empty());
            let snapshot = shared_config(&extra);
            let before = project(&snapshot);
            let plan = planned(&snapshot, vec![Change::Data { resource_version: None, kind: DataKind::ConfigMap, name: "shared".to_owned(), changes: edits }]);

            // Every reader, by environment, by a volume and by a projected volume, and no other.
            let readers: BTreeSet<_> = ["c-env", "c-volume", "c-projected"].map(deployment).into();
            prop_assert_eq!(plan.impact.iter().cloned().collect::<BTreeSet<_>>(), readers);
            prop_assert!(plan.objects.iter().all(|o| o.target.kind == "ConfigMap" && o.target.name == "shared"));

            // The edited data is in the object (the projection omits values), the other
            // ConfigMap and everything the projection shows are as they were.
            let next = after(&snapshot, &plan);
            let data_of = |snapshot: &Snapshot, name: &str| -> BTreeMap<String, String> {
                snapshot.config_map(name).unwrap().data.clone().unwrap_or_default().into_iter().collect()
            };
            let mut expected = data_of(&snapshot, "shared");
            expected.extend(sets.clone());
            if let Some(key) = removal {
                expected.remove(key);
            }
            prop_assert_eq!(data_of(&next, "shared"), expected);
            prop_assert_eq!(data_of(&next, "private"), data_of(&snapshot, "private"));
            let projected = project(&next);
            // What the projection shows of the importer is the keys the ConfigMap now holds;
            // every other service projects exactly as before.
            for b in before.services.iter().filter(|s| s.workload.name != "c-env") {
                prop_assert_eq!(b, service(&projected, &b.workload.name));
            }
            let imported = &service(&projected, "c-env").containers[0].imported_env;
            prop_assert_eq!(
                imported.iter().map(|e| e.keys.clone()).collect::<Vec<_>>(),
                vec![Some(data_of(&next, "shared").into_keys().collect::<Vec<_>>())]
            );
            prop_assert_eq!(&projected.connections, &before.connections);
        }
    }

    #[test]
    fn a_restart_changes_nothing_the_projection_shows() {
        let snapshot = snapshot(&[("A".to_owned(), "1".to_owned())]);
        let before = project(&snapshot);
        let plan = planned(&snapshot, vec![Change::Restart { workload: web() }]);
        let projected = project(&after(&snapshot, &plan));
        assert_eq!(literal_env(&projected, "web"), literal_env(&before, "web"));
        assert_eq!(projected.connections, before.connections);
        assert_eq!(
            plan.objects[0].after.as_ref().unwrap()["spec"]["template"]["metadata"]["annotations"]
                ["kubectl.kubernetes.io/restartedAt"],
            json!("2026-10-15T00:00:00Z")
        );
    }
}
