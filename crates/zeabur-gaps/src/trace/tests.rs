use serde_json::{Value, json};

use super::*;

fn typed<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn snapshot() -> Snapshot {
    Snapshot {
        namespace: "shop".to_owned(),
        deployments: vec![
            serde_json::from_value(json!({
                "metadata": {"name": "web", "namespace": "shop"},
                "spec": {"selector": {"matchLabels": {"app": "web"}},
                    "template": {"metadata": {"labels": {"app": "web"}},
                        "spec": {"containers": [{"name": "web", "image": "nginx:1.29",
                            "ports": [{"name": "http", "containerPort": 8080}]}]}}}
            }))
            .unwrap(),
        ],
        services: vec![
            serde_json::from_value(json!({
                "metadata": {"name": "web", "namespace": "shop"},
                "spec": {"selector": {"app": "web"},
                    "ports": [{"name": "http", "port": 80, "targetPort": "http"}]}
            }))
            .unwrap(),
        ],
        ingresses: vec![
            serde_json::from_value(json!({
                "metadata": {"name": "web", "namespace": "shop"},
                "spec": {"tls": [{"hosts": ["shop.example.test"], "secretName": "web-tls"}],
                    "rules": [{"host": "shop.example.test", "http": {"paths": [{"path": "/",
                        "pathType": "Prefix",
                        "backend": {"service": {"name": "web", "port": {"number": 81}}}}]}}]}
            }))
            .unwrap(),
        ],
        ..Snapshot::default()
    }
}

fn input<'a>(
    snapshot: &'a Snapshot,
    routes: &'a [HttpRoute],
    certificates: Certificates<'a>,
) -> TraceInput<'a> {
    TraceInput {
        snapshot,
        http_routes: routes,
        classes: Some(&[]),
        components: Some(&[]),
        certificates,
        challenges: &[],
        public_records: &[],
        services_readable: true,
        secrets_readable: true,
    }
}

fn statuses(trace: &RouteTrace) -> Vec<(HopStep, HopStatus)> {
    trace.hops.iter().map(|h| (h.step, h.status)).collect()
}

#[test]
fn a_certificate_that_is_not_ready_and_a_port_the_service_lacks_fail_their_hops() {
    let snapshot = snapshot();
    let project = zeabur_graph::project(&snapshot);
    let certificates: [Certificate; 1] = [typed(json!({
        "metadata": {"name": "web-tls"},
        "spec": {"secretName": "web-tls"},
        "status": {"conditions": [{"type": "Ready", "status": "False", "reason": "Failed",
            "message": "challenge failed"}]}
    }))];
    let resolved = BTreeMap::new();
    let input = input(&snapshot, &[], Certificates::Listed(&certificates));
    let ways = trace(&input, &project.services[0]);
    assert_eq!(names(&ways), ["shop.example.test"]);
    let traces = ways.conclude(&project.services[0], &resolved);
    assert_eq!(traces.len(), 2);
    assert_eq!(
        statuses(&traces[0]),
        [
            (HopStep::Dns, HopStatus::Unknown),
            (HopStep::Address, HopStatus::Unknown),
            (HopStep::Controller, HopStatus::Unknown),
            (HopStep::Certificate, HopStatus::Failed),
            (HopStep::Route, HopStatus::Unknown),
            (HopStep::Service, HopStatus::Failed),
            (HopStep::TargetPort, HopStatus::Unknown),
            (HopStep::Ready, HopStatus::Failed),
        ]
    );
    assert_eq!(traces[0].hops[5].expected.as_deref(), Some("81"));
    assert_eq!(traces[0].hops[5].saw.as_deref(), Some("80"));
    assert_eq!(
        statuses(&traces[1]),
        [
            (HopStep::Service, HopStatus::Ok),
            (HopStep::TargetPort, HopStatus::Ok),
            (HopStep::Ready, HopStatus::Failed),
        ]
    );
    let found = diagnoses(&traces, &project.services[0]);
    assert_eq!(
        found[0].cause.key,
        "diagnosis.unreachable.cause.certificateNotReady"
    );
    assert_eq!(found[0].fault.component.as_deref(), Some("cert-manager"));
}

#[test]
fn a_private_address_finds_its_target_port_by_name_and_protocol() {
    for (app_declares_ports, target, protocol, expected) in [
        (true, json!("http"), None, HopStatus::Ok),
        (true, json!("http"), Some("UDP"), HopStatus::Ok),
        (true, json!("http"), Some("SCTP"), HopStatus::Failed),
        (true, json!("smtp"), None, HopStatus::Ok),
        (true, json!("smtp"), Some("UDP"), HopStatus::Failed),
        (false, json!("dns"), Some("UDP"), HopStatus::Ok),
        (false, json!("dns"), Some("SCTP"), HopStatus::Failed),
        (false, json!("setup"), None, HopStatus::Failed),
        (true, json!(2525), None, HopStatus::Ok),
        (true, json!(2525), Some("UDP"), HopStatus::Unknown),
        (true, json!(3000), None, HopStatus::Unknown),
        (false, json!(3000), None, HopStatus::Unknown),
        (false, json!(null), None, HopStatus::Unknown),
    ] {
        let mut snapshot = snapshot();
        snapshot.ingresses.clear();
        let workload = snapshot.deployments[0].spec.as_mut().unwrap();
        let spec = workload.template.spec.as_mut().unwrap();
        if !app_declares_ports {
            spec.containers[0].ports = None;
        }
        spec.init_containers = Some(typed(json!([
            {"name": "setup", "ports": [{"name": "setup", "containerPort": 8081}]},
            {"name": "proxy", "restartPolicy": "Always", "ports": [{"name": "smtp", "containerPort": 2525},
                {"name": "dns", "containerPort": 53, "protocol": "UDP"}, {"name": "http", "containerPort": 8082}]},
            {"name": "udp-proxy", "restartPolicy": "Always", "ports": [{"name": "http", "containerPort": 8083, "protocol": "UDP"}]}
        ])));
        snapshot.services[0].spec.as_mut().unwrap().ports = Some(typed(json!([
            {"name": "relay", "port": 25, "targetPort": "smtp"},
            {"name": "http", "port": 80, "targetPort": target, "protocol": protocol}
        ])));
        let service = &zeabur_graph::project(&snapshot).services[0];
        let resolved = BTreeMap::new();
        let input = input(&snapshot, &[], Certificates::Listed(&[]));
        let routes = trace(&input, service).conclude(service, &resolved);
        let hop = routes[0]
            .hops
            .iter()
            .find(|h| h.step == HopStep::TargetPort)
            .unwrap();
        assert_eq!(hop.status, expected, "{target}/{protocol:?}");
        if target == "http" && expected == HopStatus::Ok {
            let ports = if protocol == Some("UDP") {
                "http (8080), smtp (2525), http (8083/UDP)"
            } else {
                "http (8080), smtp (2525)"
            };
            assert_eq!(hop.expected.as_deref(), Some(ports));
        }
        let evidence = (expected == HopStatus::Failed).then(|| {
            vec![
                zeabur_graph::ports(&snapshot.services[0])[1]
                    .origin
                    .clone()
                    .into(),
            ]
        });
        assert_eq!(hop.evidence, evidence.as_deref().unwrap_or_default());
        let findings = crate::diagnose(service, &snapshot, &[], &[]);
        let mismatch = findings
            .iter()
            .find(|d| d.cause.key == "diagnosis.unreachable.cause.targetPort");
        assert_eq!(mismatch.map(|d| &d.evidence), evidence.as_ref());
    }
}

#[test]
fn a_route_to_a_service_that_selects_no_pod_is_told_once() {
    let mut snapshot = snapshot();
    let mut ingress = serde_json::to_value(&snapshot.ingresses[0]).unwrap();
    ingress["spec"]["rules"][0]["http"]["paths"][0]["backend"]["service"]["port"] =
        json!({"number": 80});
    snapshot.ingresses = vec![typed(ingress)];
    snapshot.deployments[0].metadata.uid = Some("u-web".to_owned());
    let pod = |name: &str, label: &str, owner: Value| {
        typed(
            json!({"metadata": {"name": name, "namespace": "shop", "labels": {"app": label},
            "ownerReferences": owner}}),
        )
    };
    snapshot.replica_sets = vec![typed(json!({"name": "web-1", "uid": "u-web-1",
        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment", "name": "web",
            "uid": "u-web", "controller": true}]}))];
    snapshot.pods = vec![pod(
        "web-1-a",
        "web",
        json!([{"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "web-1",
            "uid": "u-web-1", "controller": true}]),
    )];
    snapshot.services[0].spec.as_mut().unwrap().selector =
        Some(BTreeMap::from([("app".to_owned(), "other".to_owned())]));
    let resolved = BTreeMap::new();
    let hop_and_reasons = |snapshot: &Snapshot| {
        let mut project = zeabur_graph::project(snapshot);
        let service = &mut project.services[0];
        service.diagnoses = crate::diagnose(service, snapshot, &[], &[]);
        let input = input(snapshot, &[], Certificates::NotInstalled);
        let traces = trace(&input, service).conclude(service, &resolved);
        let hop = traces[0]
            .hops
            .iter()
            .find(|h| h.step == HopStep::Service)
            .unwrap();
        let addresses = diagnoses(&traces, service);
        let told = service.diagnoses.iter().chain(&addresses);
        let reasons: Vec<_> = told.filter_map(|d| d.reason).collect();
        (hop.reason, reasons)
    };
    assert_eq!(
        hop_and_reasons(&snapshot),
        (
            Some(DiagnosisReason::SelectsNone),
            vec![DiagnosisReason::SelectsNone]
        )
    );

    snapshot.pods.push(pod("other-1", "other", json!([])));
    assert_eq!(
        hop_and_reasons(&snapshot),
        (
            Some(DiagnosisReason::SelectsOther),
            vec![DiagnosisReason::SelectsOther]
        )
    );
}

#[test]
fn a_domain_that_one_gateway_serves_has_not_failed_because_another_refuses_it() {
    let snapshot = snapshot();
    let project = zeabur_graph::project(&snapshot);
    let status = |gateway: &str, accepted: &str, resolved: &str| {
        let condition = |kind: &str, status: &str| {
            json!({"type": kind, "status": status, "reason": "NoMatchingParent", "message": "",
                "lastTransitionTime": "2026-01-01T00:00:00Z"})
        };
        json!({"parentRef": {"name": gateway}, "controllerName": "x",
            "conditions": [condition("Accepted", accepted), condition("ResolvedRefs", resolved)]})
    };
    let resolved = BTreeMap::new();
    for (second, hop, diagnosed) in [
        (status("private", "True", "True"), HopStatus::Ok, false),
        (status("private", "True", "False"), HopStatus::Failed, true),
        (status("private", "False", "True"), HopStatus::Failed, true),
    ] {
        let routes = [serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"parentRefs": [{"name": "public"}, {"name": "private"}],
                "hostnames": ["api.example.test"],
                "rules": [{"backendRefs": [{"name": "web", "port": 80}]}]},
            "status": {"parents": [status("public", "False", "True"), second]}
        }))
        .unwrap()];
        let input = input(&snapshot, &routes, Certificates::NotInstalled);
        let service = &project.services[0];
        let traces = trace(&input, service).conclude(service, &resolved);
        let route = traces
            .iter()
            .filter(|t| t.address == "api.example.test")
            .flat_map(|t| &t.hops)
            .find(|h| h.step == HopStep::Route)
            .unwrap();
        assert_eq!(route.status, hop, "{routes:?}");
        let found = crate::diagnose(service, &snapshot, &[], &routes);
        assert_eq!(
            found
                .iter()
                .any(|d| d.kind == DiagnosisKind::RouteNotAccepted),
            diagnosed,
            "{routes:?}"
        );
    }
}

#[test]
fn a_refused_route_and_a_wrong_target_port_are_told_by_their_service_alone() {
    let mut snapshot = snapshot();
    snapshot.ingresses.clear();
    let api = |web: Value| web.to_string().replace("\"web\"", "\"api\"");
    let deployment = api(json!(snapshot.deployments[0]));
    let deployment = serde_json::from_str(&deployment).unwrap();
    snapshot.deployments.push(deployment);
    let service = api(json!(snapshot.services[0]));
    snapshot
        .services
        .push(serde_json::from_str(&service).unwrap());
    for service in &mut snapshot.services {
        let ports = service.spec.as_mut().and_then(|s| s.ports.as_mut());
        ports.expect("ports")[0].target_port = Some(typed(json!("grpc")));
    }
    let route = |refused: bool| -> HttpRoute {
        typed(json!({
            "metadata": {"name": "shared", "namespace": "shop"},
            "spec": {"parentRefs": [{"name": "public"}],
                "hostnames": ["shop.example.test", "www.example.test"],
                "rules": [{"backendRefs": [{"name": "web", "port": 80}, {"name": "api", "port": 80}]}]},
            "status": {"parents": [{"parentRef": {"name": "public"}, "controllerName": "x",
                "conditions": [{"type": "Accepted", "status": if refused { "False" } else { "True" },
                    "reason": "Any", "lastTransitionTime": "2026-01-01T00:00:00Z"}]}]}
        }))
    };
    let resolved = BTreeMap::new();
    for refused in [true, false] {
        let routes = [route(refused)];
        let input = input(&snapshot, &routes, Certificates::NotInstalled);
        for mut service in zeabur_graph::project(&snapshot).services {
            service.diagnoses = crate::diagnose(&service, &snapshot, &[], &routes);
            let traces = trace(&input, &service).conclude(&service, &resolved);
            assert!(traces.iter().all(|t| t.problem.is_some()));
            assert_eq!(diagnoses(&traces, &service), []);
            let refusals = service.diagnoses.iter();
            let refusals = refusals.filter(|d| d.kind == DiagnosisKind::RouteNotAccepted);
            assert_eq!(refusals.count(), usize::from(refused));
        }
    }
}

#[test]
fn an_http_route_a_gateway_refused_fails_its_route_hop() {
    let snapshot = snapshot();
    let project = zeabur_graph::project(&snapshot);
    let routes = [serde_json::from_value(json!({
        "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
        "metadata": {"name": "web", "namespace": "shop"},
        "spec": {"parentRefs": [{"name": "public"}], "hostnames": ["api.example.test"],
            "rules": [{"backendRefs": [{"name": "web", "port": 80}]}]},
        "status": {"parents": [{"parentRef": {"name": "public"}, "controllerName": "x",
            "conditions": [{"type": "Accepted", "status": "False", "reason": "NotAllowedByListeners",
                "message": "no listener", "lastTransitionTime": "2026-01-01T00:00:00Z"}]}]}
    }))
    .unwrap()];
    let resolved = BTreeMap::from([(
        "api.example.test".to_owned(),
        Resolved::Addresses(vec!["192.0.2.1".to_owned()]),
    )]);
    let input = input(&snapshot, &routes, Certificates::NotInstalled);
    let traces = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
    let route = traces
        .iter()
        .find(|t| t.address == "api.example.test")
        .unwrap();
    assert_eq!(
        statuses(route)[..2],
        [
            (HopStep::Dns, HopStatus::Ok),
            (HopStep::Route, HopStatus::Failed)
        ]
    );
    assert_eq!(
        route.first_failure().unwrap().message.params.get("reason"),
        Some(&"NotAllowedByListeners".to_owned())
    );
}

#[test]
fn a_domain_that_does_not_resolve_here_and_a_missing_certificate_secret_are_unknown_not_failed() {
    let mut snapshot = snapshot();
    snapshot.ingresses[0] = serde_json::from_value(json!({
        "metadata": {"name": "web", "namespace": "shop"},
        "spec": {"tls": [{"hosts": ["shop.example.test"], "secretName": "web-tls"}],
            "rules": [{"host": "shop.example.test", "http": {"paths": [{"path": "/",
                "pathType": "Prefix",
                "backend": {"service": {"name": "web", "port": {"number": 80}}}}]}}]}
    }))
    .unwrap();
    let project = zeabur_graph::project(&snapshot);
    let resolved = BTreeMap::from([(
        "shop.example.test".to_owned(),
        Resolved::NotFound("no such host".to_owned()),
    )]);
    let input = input(&snapshot, &[], Certificates::Listed(&[]));
    let traces = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
    let domain = &traces[0];
    assert_eq!(domain.hops[0].step, HopStep::Dns);
    assert_eq!(domain.hops[0].status, HopStatus::Unknown);
    assert_eq!(domain.hops[0].saw.as_deref(), Some("no such host"));
    let certificate = domain
        .hops
        .iter()
        .find(|h| h.step == HopStep::Certificate)
        .unwrap();
    assert_eq!(certificate.status, HopStatus::Unknown);
    assert_eq!(certificate.message.key, "trace.certificate.secretMissing");
    assert_eq!(domain.first_failure().map(|h| h.step), Some(HopStep::Ready));
    let causes: Vec<String> = diagnoses(&traces, &project.services[0])
        .into_iter()
        .map(|d| d.cause.key)
        .collect();
    assert!(
        causes
            .iter()
            .all(|c| c == "diagnosis.unreachable.cause.noReadyEndpoints")
    );
}

#[test]
fn hops_that_could_not_be_checked_make_no_diagnosis() {
    let snapshot = snapshot();
    let project = zeabur_graph::project(&snapshot);
    let unknown = finish(
        AddressKind::Domain,
        "shop.example.test".to_owned(),
        ObjectReference::object("Ingress", "web"),
        vec![
            hop(HopStep::Dns, HopStatus::Unknown, "notFound").with("host", "shop.example.test"),
            hop(HopStep::Certificate, HopStatus::Unknown, "secretMissing"),
            hop(HopStep::Ready, HopStatus::Ok, "ok"),
        ],
    );
    assert_eq!(problem(&unknown, &project.services[0]), None);
}

fn with_status(mut snapshot: Snapshot, address: &Value) -> Snapshot {
    snapshot.ingresses[0].status =
        Some(serde_json::from_value(json!({"loadBalancer": {"ingress": [address]}})).unwrap());
    snapshot
}

fn names(ways: &Unresolved) -> Vec<String> {
    let targets = ways.records().filter_map(DnsRecord::host);
    let names = ways.domains().map(str::to_owned).chain(targets);
    names.collect::<BTreeSet<_>>().into_iter().collect()
}

fn domain_of(traces: &[RouteTrace]) -> &DomainCheck {
    traces
        .iter()
        .find_map(|t| t.domain.as_ref())
        .expect("a domain check")
}

#[test]
fn a_domain_says_where_its_dns_should_point_and_whether_it_does() {
    let snapshot = with_status(snapshot(), &json!({"ip": "203.0.113.10"}));
    let project = zeabur_graph::project(&snapshot);
    let service = &project.services[0];
    let check = |answer: Option<Resolved>| {
        let resolved: BTreeMap<_, _> = answer
            .into_iter()
            .map(|a| ("shop.example.test".to_owned(), a))
            .collect();
        let input = input(&snapshot, &[], Certificates::NotInstalled);
        domain_of(&trace(&input, service).conclude(service, &resolved)).clone()
    };
    let here = check(Some(Resolved::Addresses(vec!["203.0.113.10".to_owned()])));
    assert_eq!(here.records, [DnsRecord::new("A", "203.0.113.10")]);
    assert_eq!(here.dns, DnsState::PointsHere);
    let elsewhere = check(Some(Resolved::Addresses(vec!["198.51.100.7".to_owned()])));
    assert_eq!(elsewhere.dns, DnsState::Elsewhere);
    assert_eq!(elsewhere.resolved, ["198.51.100.7"]);
    let missing = check(Some(Resolved::NotFound("no such host".to_owned())));
    assert_eq!(missing.dns, DnsState::Missing);
    assert_eq!(check(None).dns, DnsState::Unknown);
}

fn ready(mut snapshot: Snapshot) -> Snapshot {
    snapshot.deployments[0].status = Some(typed(json!({"replicas": 1, "readyReplicas": 1})));
    snapshot.pods = vec![typed(json!({
        "metadata": {"name": "web-1", "namespace": "shop", "labels": {"app": "web"}},
        "spec": {"containers": [{"name": "web", "image": "nginx:1.29"}]},
        "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}]}
    }))];
    let backend = snapshot.ingresses[0]
        .spec
        .as_mut()
        .and_then(|spec| {
            spec.rules.as_mut()?[0].http.as_mut()?.paths[0]
                .backend
                .service
                .as_mut()
        })
        .expect("a backend");
    backend.port = Some(typed(json!({"number": 80})));
    snapshot
}

#[test]
fn a_domain_without_a_record_fails_and_one_that_points_elsewhere_warns() {
    let serving = ready(with_status(snapshot(), &json!({"ip": "203.0.113.10"})));
    let said = |snapshot: &Snapshot, answer: Resolved| {
        let project = zeabur_graph::project(snapshot);
        let resolved = BTreeMap::from([("shop.example.test".to_owned(), answer)]);
        let input = input(snapshot, &[], Certificates::NotInstalled);
        let traces = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
        (traces[0].state, diagnoses(&traces, &project.services[0]))
    };
    let missing = || Resolved::NotFound("no such host".to_owned());

    let (state, found) = said(&serving, missing());
    assert_eq!(state, AddressState::NoRecord);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, DiagnosisKind::Domain);
    assert_eq!(found[0].severity, DiagnosisSeverity::Fail);
    assert_eq!(found[0].cause.key, "diagnosis.domain.cause.missing");
    assert_eq!(found[0].cause.params["address"], "shop.example.test");
    assert_eq!(found[0].fix.params["records"], "A 203.0.113.10");
    assert_eq!(found[0].browser_check.as_deref(), Some("shop.example.test"));

    let (state, found) = said(
        &serving,
        Resolved::Addresses(vec!["198.51.100.7".to_owned()]),
    );
    assert_eq!(state, AddressState::Elsewhere);
    assert_eq!(found[0].severity, DiagnosisSeverity::Warn);
    assert_eq!(found[0].cause.params["resolved"], "198.51.100.7");
    let here = Resolved::Addresses(vec!["203.0.113.10".to_owned()]);
    assert_eq!(said(&serving, here).1, []);

    let mut starting = serving;
    starting.deployments[0].spec.as_mut().unwrap().replicas = Some(1);
    starting.deployments[0].status = None;
    starting.pods.clear();
    assert_eq!(
        said(&starting, missing()),
        (AddressState::NoReplica, Vec::new())
    );
}

#[test]
fn an_address_waits_for_its_service_unless_a_hop_before_it_fails() {
    let mut snapshot = ready(with_status(snapshot(), &json!({"ip": "203.0.113.10"})));
    snapshot.pods[0].status = None;
    let mut service = zeabur_graph::project(&snapshot).services.remove(0);
    let resolved = BTreeMap::new();
    let state = |snapshot: &Snapshot, service: &Service| {
        let input = input(snapshot, &[], Certificates::NotInstalled);
        let traces = trace(&input, service).conclude(service, &resolved);
        traces.last().map(|t| (t.state, t.problem.is_some()))
    };
    service.status.health = Health::Fail;
    assert_eq!(
        state(&snapshot, &service),
        Some((AddressState::Unreachable, false))
    );
    service.workload.replicas.as_mut().unwrap().desired = 0;
    assert_eq!(
        state(&snapshot, &service),
        Some((AddressState::Stopped, false))
    );
    let sentences = (
        Message::new("cause"),
        Message::new("why"),
        Message::new("fix"),
    );
    service.diagnoses = vec![diagnosis(DiagnosisKind::ImagePull, sentences)];
    assert_eq!(
        state(&snapshot, &service),
        Some((AddressState::WaitsForService, false))
    );
    snapshot.services.clear();
    assert_eq!(
        state(&snapshot, &service),
        Some((AddressState::Unreachable, true))
    );
}

#[test]
fn each_domain_without_a_record_is_a_problem_of_its_own() {
    let mut snapshot = ready(with_status(snapshot(), &json!({"ip": "203.0.113.10"})));
    let rules = snapshot.ingresses[0]
        .spec
        .as_mut()
        .and_then(|spec| spec.rules.as_mut())
        .expect("rules");
    let mut second = rules[0].clone();
    second.host = Some("www.example.test".to_owned());
    rules.push(second);

    let project = zeabur_graph::project(&snapshot);
    let missing = || Resolved::NotFound("no such host".to_owned());
    let resolved = BTreeMap::from([
        ("shop.example.test".to_owned(), missing()),
        ("www.example.test".to_owned(), missing()),
    ]);
    let input = input(&snapshot, &[], Certificates::NotInstalled);
    let traces = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
    let found = diagnoses(&traces, &project.services[0]);
    assert!(
        traces
            .iter()
            .filter(|t| t.kind == AddressKind::Domain)
            .all(|t| t.problem.is_some())
    );
    let addresses: Vec<&str> = found
        .iter()
        .map(|d| d.cause.params["address"].as_str())
        .collect();
    assert_eq!(addresses, ["shop.example.test", "www.example.test"]);
}

#[test]
fn a_new_ingress_without_status_borrows_the_address_of_one_of_its_class() {
    let mut snapshot = snapshot();
    snapshot.ingresses.push(
        serde_json::from_value(json!({
            "metadata": {"name": "other", "namespace": "shop"},
            "spec": {"rules": [{"host": "other.example.test"}]},
            "status": {"loadBalancer": {"ingress": [{"hostname": "lb.example.net"}]}}
        }))
        .unwrap(),
    );
    let project = zeabur_graph::project(&snapshot);
    let service = &project.services[0];
    let resolved = BTreeMap::from([
        (
            "shop.example.test".to_owned(),
            Resolved::Addresses(vec!["192.0.2.5".to_owned()]),
        ),
        (
            "lb.example.net".to_owned(),
            Resolved::Addresses(vec!["192.0.2.5".to_owned()]),
        ),
    ]);
    let input = input(&snapshot, &[], Certificates::NotInstalled);
    let ways = trace(&input, service);
    assert_eq!(names(&ways), ["lb.example.net", "shop.example.test"]);
    let domain = domain_of(&ways.conclude(service, &resolved)).clone();
    assert_eq!(domain.records, [DnsRecord::new("CNAME", "lb.example.net")]);
    assert_eq!(domain.dns, DnsState::PointsHere);
    assert_eq!(
        ingress_records(&snapshot, &[]),
        [DnsRecord::new("CNAME", "lb.example.net")]
    );
}

#[test]
fn an_address_of_another_ingress_hides_no_record_of_a_domain() {
    let mut snapshot = with_status(snapshot(), &json!({"hostname": "lb.example.net"}));
    snapshot.ingresses.push(
        serde_json::from_value(json!({
            "metadata": {"name": "other", "namespace": "shop"},
            "spec": {"ingressClassName": "other", "rules": [{"host": "other.example.test"}]},
            "status": {"loadBalancer": {"ingress": [{"ip": "203.0.113.10"}]}}
        }))
        .unwrap(),
    );
    let project = zeabur_graph::project(&snapshot);
    let input = input(&snapshot, &[], Certificates::NotInstalled);
    let ways = trace(&input, &project.services[0]);
    let records: Vec<_> = ways.records().collect();
    assert_eq!(records, [&DnsRecord::new("CNAME", "lb.example.net")]);
    assert_eq!(
        ingress_records(&snapshot, &[]),
        [DnsRecord::new("A", "203.0.113.10")]
    );
}

#[test]
fn records_the_admin_set_replace_the_ingress_status_and_their_host_names_are_looked_up() {
    let snapshot = with_status(snapshot(), &json!({"ip": "10.0.0.5"}));
    let project = zeabur_graph::project(&snapshot);
    let service = &project.services[0];
    let public = [
        DnsRecord::new("A", "203.0.113.10"),
        DnsRecord::new("ALIAS", "edge.example.net"),
    ];
    let check = |answer: &str| {
        let resolved = BTreeMap::from([
            (
                "shop.example.test".to_owned(),
                Resolved::Addresses(vec![answer.to_owned()]),
            ),
            (
                "edge.example.net".to_owned(),
                Resolved::Addresses(vec!["198.51.100.7".to_owned()]),
            ),
        ]);
        let mut input = input(&snapshot, &[], Certificates::NotInstalled);
        input.public_records = &public;
        let ways = trace(&input, service);
        assert!(names(&ways).contains(&"edge.example.net".to_owned()));
        domain_of(&ways.conclude(service, &resolved)).clone()
    };
    let by_value = check("203.0.113.10");
    assert_eq!(by_value.records, public);
    assert_eq!(by_value.dns, DnsState::PointsHere);
    assert_eq!(check("198.51.100.7").dns, DnsState::PointsHere);
    assert_eq!(check("10.0.0.5").dns, DnsState::Elsewhere);
    assert_eq!(ingress_records(&snapshot, &public), public);
}

#[test]
fn a_certificate_being_issued_is_not_a_failure_and_says_what_its_challenge_waits_for() {
    let snapshot = snapshot();
    let project = zeabur_graph::project(&snapshot);
    let certificates: [Certificate; 1] = [typed(json!({
        "metadata": {"name": "web-tls"},
        "spec": {"secretName": "web-tls"},
        "status": {"conditions": [
            {"type": "Ready", "status": "False", "reason": "DoesNotExist"},
            {"type": "Issuing", "status": "True", "reason": "DoesNotExist"}]}
    }))];
    let challenges: [Challenge; 1] = [typed(json!({
        "metadata": {"name": "web-tls-1-2-3"},
        "spec": {"dnsName": "shop.example.test", "type": "HTTP-01"},
        "status": {"state": "pending",
            "reason": "Waiting for HTTP-01 challenge propagation: wrong status code '404'"}
    }))];
    let resolved = BTreeMap::new();
    let mut input = input(&snapshot, &[], Certificates::Listed(&certificates));
    input.challenges = &challenges;
    let traces = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
    let hop = traces[0]
        .hops
        .iter()
        .find(|h| h.step == HopStep::Certificate)
        .unwrap();
    assert_eq!(hop.status, HopStatus::Unknown);
    let certificate = domain_of(&traces).certificate.clone().unwrap();
    assert_eq!(certificate.health, Health::Progress);
    assert_eq!(certificate.name.as_deref(), Some("web-tls"));
    assert_eq!(certificate.reason.as_deref(), Some("pending"));
    assert!(
        certificate
            .message
            .unwrap()
            .contains("wrong status code '404'")
    );
    assert!(
        diagnoses(&traces, &project.services[0])
            .iter()
            .all(|d| !d.cause.key.ends_with(".certificateNotReady"))
    );
}

#[test]
fn a_failed_issuance_reports_cert_managers_reason_and_words() {
    let snapshot = snapshot();
    let project = zeabur_graph::project(&snapshot);
    let certificates: [Certificate; 1] = [typed(json!({
        "metadata": {"name": "web-tls"},
        "spec": {"secretName": "web-tls"},
        "status": {"conditions": [
            {"type": "Ready", "status": "False", "reason": "DoesNotExist"},
            {"type": "Issuing", "status": "False", "reason": "Failed",
                "message": "The certificate request has failed to complete and will be retried"}]}
    }))];
    let resolved = BTreeMap::new();
    let input = input(&snapshot, &[], Certificates::Listed(&certificates));
    let traces = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
    let certificate = domain_of(&traces).certificate.clone().unwrap();
    assert_eq!(certificate.health, Health::Fail);
    assert_eq!(certificate.reason.as_deref(), Some("Failed"));
    assert!(
        certificate
            .message
            .unwrap()
            .starts_with("The certificate request")
    );
}

#[test]
fn a_certificates_readiness_follows_its_ready_condition_and_its_conditions_are_sent_as_written() {
    use zeabur_model::readiness::{Reason, Status};
    let cases = [
        (
            json!([{"type": "Ready", "status": "True", "reason": "Ready"}]),
            (Status::Current, Reason::Ready),
        ),
        (
            json!([{"type": "Ready", "status": "False", "reason": "SomethingNew"}]),
            (Status::InProgress, Reason::NotReady),
        ),
        (json!(null), (Status::Current, Reason::NoReadyCondition)),
    ];
    let snapshot = snapshot();
    let project = zeabur_graph::project(&snapshot);
    let resolved = BTreeMap::new();
    for (conditions, readiness) in cases {
        let certificates: [Certificate; 1] = [typed(json!({
            "metadata": {"name": "web-tls"},
            "spec": {"secretName": "web-tls"},
            "status": if conditions.is_null() { json!({}) } else { json!({"conditions": conditions}) }
        }))];
        let input = input(&snapshot, &[], Certificates::Listed(&certificates));
        let traces = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
        let certificate = domain_of(&traces).certificate.clone().unwrap();
        assert_eq!(
            certificate.readiness.map(|r| (r.status, r.reason)),
            Some(readiness)
        );
        let written: Vec<Condition> = serde_json::from_value(conditions).unwrap_or_default();
        assert_eq!(certificate.conditions, written);
    }
}

#[test]
fn a_matching_cname_survives_rotating_addresses_in_both_checks() {
    let snapshot = with_status(snapshot(), &json!({"ip": "10.0.0.5"}));
    let project = zeabur_graph::project(&snapshot);
    let records = [DnsRecord::new("CNAME", "edge.example.net")];
    for (alias, ip, dns, hop) in [
        (
            "other.example.net.",
            "192.0.2.20",
            DnsState::PointsHere,
            HopStatus::Ok,
        ),
        (
            "EDGE.example.net.",
            "192.0.2.10",
            DnsState::PointsHere,
            HopStatus::Ok,
        ),
        (
            "other.example.net.",
            "192.0.2.10",
            DnsState::Elsewhere,
            HopStatus::Unknown,
        ),
    ] {
        let resolved = BTreeMap::from([
            (
                "shop.example.test".to_owned(),
                Resolved::Aliased {
                    aliases: vec![
                        "middle.example.net.".to_owned(),
                        alias.to_owned(),
                        "node.example.net.".to_owned(),
                    ],
                    addresses: vec![ip.to_owned()],
                },
            ),
            (
                "edge.example.net".to_owned(),
                Resolved::Addresses(vec!["192.0.2.20".to_owned()]),
            ),
        ]);
        let mut input = input(&snapshot, &[], Certificates::NotInstalled);
        input.public_records = &records;
        let routes = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
        assert_eq!(domain_of(&routes).dns, dns);
        assert_eq!(domain_of(&routes).resolved, [ip]);
        assert!(
            routes
                .iter()
                .flat_map(|r| &r.hops)
                .any(|h| h.step == HopStep::Address && h.status == hop)
        );
    }
}

fn certificate_of(
    snapshot: &Snapshot,
    certificates: &[Certificate],
    challenges: &[Challenge],
) -> Option<CertificateCheck> {
    let project = zeabur_graph::project(snapshot);
    let resolved = BTreeMap::new();
    let mut input = input(snapshot, &[], Certificates::Listed(certificates));
    input.challenges = challenges;
    let traces = trace(&input, &project.services[0]).conclude(&project.services[0], &resolved);
    domain_of(&traces).certificate.clone()
}

#[test]
fn a_wildcard_tls_host_covers_one_label_and_an_exact_host_comes_first() {
    let ready = |name: &str| -> Certificate {
        typed(
            json!({"metadata": {"name": name}, "spec": {"secretName": name},
            "status": {"conditions": [{"type": "Ready", "status": "True"}]}}),
        )
    };
    let certificates = [ready("wildcard"), ready("exact")];
    let wildcard = json!({"hosts": ["*.example.test"], "secretName": "wildcard"});
    let exact = json!({"hosts": ["shop.example.test"], "secretName": "exact"});
    for (host, tls, expected) in [
        ("shop.example.test", json!([wildcard]), Some("wildcard")),
        ("shop.example.test", json!([wildcard, exact]), Some("exact")),
        ("a.shop.example.test", json!([wildcard]), None),
        ("example.test", json!([wildcard]), None),
        ("myexample.test", json!([wildcard]), None),
    ] {
        let mut snapshot = snapshot();
        let mut ingress = serde_json::to_value(&snapshot.ingresses[0]).unwrap();
        ingress["spec"]["rules"][0]["host"] = json!(host);
        ingress["spec"]["tls"] = tls.clone();
        snapshot.ingresses = vec![typed(ingress)];
        let found = certificate_of(&snapshot, &certificates, &[]);
        assert_eq!(
            found.and_then(|c| c.name).as_deref(),
            expected,
            "{host} {tls}"
        );
    }
}

/// cert-manager keeps the conditions of the previous spec until it acts on the new one.
#[test]
fn a_condition_about_an_earlier_generation_of_a_certificate_decides_nothing() {
    use zeabur_model::readiness::Status;
    for (status, observed, health, readiness) in [
        ("True", Some(2), Health::Ok, Status::Current),
        ("True", None, Health::Ok, Status::Current),
        ("True", Some(1), Health::Progress, Status::InProgress),
        ("False", Some(1), Health::Progress, Status::InProgress),
        ("False", Some(2), Health::Fail, Status::InProgress),
    ] {
        let certificate: Certificate = typed(json!({
            "metadata": {"name": "web-tls", "generation": 2}, "spec": {"secretName": "web-tls"},
            "status": {"conditions": [
                {"type": "Ready", "status": status, "observedGeneration": observed}]}
        }));
        assert_eq!(certificate.ready(), health == Health::Ok);
        let found = certificate_of(&snapshot(), &[certificate], &[]).unwrap();
        assert_eq!(found.health, health, "{status} {observed:?}");
        assert_eq!(
            found.readiness.unwrap().status,
            readiness,
            "{status} {observed:?}"
        );
    }
}

/// `spec.dnsName` of a wildcard's challenge is the name without `*.`, and `spec.wildcard` is set.
#[test]
fn a_challenge_belongs_to_the_wildcard_or_to_the_name_itself() {
    let issuing: Certificate = typed(json!({
        "metadata": {"name": "tls"}, "spec": {"secretName": "tls"},
        "status": {"conditions": [{"type": "Issuing", "status": "True", "reason": "Requested"}]}
    }));
    let challenge = |wildcard: bool, reason: &str| -> Challenge {
        typed(
            json!({"spec": {"dnsName": "example.test", "wildcard": wildcard},
            "status": {"state": "pending", "reason": reason}}),
        )
    };
    let challenges = [challenge(true, "wildcard"), challenge(false, "apex")];
    for (host, tls, expected) in [
        ("example.test", "example.test", "apex"),
        ("shop.example.test", "*.example.test", "wildcard"),
    ] {
        let mut snapshot = snapshot();
        let mut ingress = serde_json::to_value(&snapshot.ingresses[0]).unwrap();
        ingress["spec"]["rules"][0]["host"] = json!(host);
        ingress["spec"]["tls"] = json!([{"hosts": [tls], "secretName": "tls"}]);
        snapshot.ingresses = vec![typed(ingress)];
        let found = certificate_of(&snapshot, std::slice::from_ref(&issuing), &challenges);
        assert_eq!(found.unwrap().message.as_deref(), Some(expected), "{host}");
    }
}

fn service_and_target(trace: &RouteTrace) -> Vec<HopStatus> {
    let steps = [HopStep::Service, HopStep::TargetPort];
    let hops = trace.hops.iter().filter(|h| steps.contains(&h.step));
    hops.map(|h| h.status).collect()
}

#[test]
fn each_port_a_domain_sends_to_is_checked_and_no_other() {
    use HopStatus::{Failed, Ok, Unknown};
    let mut snapshot = snapshot();
    snapshot.services[0].spec.as_mut().unwrap().ports = Some(typed(json!([
        {"name": "http", "port": 80, "targetPort": "http"},
        {"name": "broken", "port": 90, "targetPort": "gone"}
    ])));
    for (ports, expected) in [
        (vec![80], vec![vec![Ok, Ok]]),
        (vec![90], vec![vec![Ok, Failed]]),
        (vec![81], vec![vec![Failed, Unknown]]),
        // The broken one speaks for the domain.
        (vec![80, 81], vec![vec![Failed, Unknown], vec![Ok, Ok]]),
        (vec![80, 80], vec![vec![Ok, Ok]]),
    ] {
        let paths: Vec<Value> = ports
            .iter()
            .enumerate()
            .map(|(i, port)| {
                json!({"path": format!("/{i}"), "pathType": "Prefix",
                "backend": {"service": {"name": "web", "port": {"number": port}}}})
            })
            .collect();
        let mut ingress = serde_json::to_value(&snapshot.ingresses[0]).unwrap();
        ingress["spec"]["rules"][0]["http"]["paths"] = json!(paths);
        snapshot.ingresses = vec![typed(ingress)];
        let backends: Vec<Value> = ports
            .iter()
            .map(|port| json!({"name": "web", "port": port}))
            .collect();
        let routes = [typed(json!({
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"parentRefs": [{"name": "public"}], "hostnames": ["api.example.test"],
                "rules": [{"backendRefs": backends}]}
        }))];
        let resolved = BTreeMap::new();
        let input = input(&snapshot, &routes, Certificates::NotInstalled);
        let traces = trace(&input, &zeabur_graph::project(&snapshot).services[0])
            .conclude(&zeabur_graph::project(&snapshot).services[0], &resolved);
        for host in ["shop.example.test", "api.example.test"] {
            let found: Vec<_> = traces
                .iter()
                .filter(|t| t.address == host)
                .map(service_and_target)
                .collect();
            assert_eq!(found, expected, "{host} {ports:?}");
        }
    }
}
