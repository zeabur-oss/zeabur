//! What route writes cost on each route backend, Traefik Ingress and Gateway API, on a real
//! cluster. Run by hand with `scripts/route-cost.sh` (docs/internal/route-cost.md), never in a
//! pull request's checks. It asserts no number.
//!
//! # The workload
//!
//! A project of [`BASELINE`] web services, each a Deployment of one busybox `httpd` pod and a
//! Service; the 10x layout has ten times as many. Each step below is one plan and one apply per
//! service, sent one after another through the API as the person, as the domain page sends them:
//!
//! 1. add a domain, `a-<i>`, which makes the route;
//! 2. add a second domain, `b-<i>`, which joins it;
//! 3. redirect `b-<i>` to `a-<i>`;
//! 4. rename `a-<i>` to `c-<i>`;
//! 5. ask for a password on the route, then 6. stop asking;
//! 7. let only `192.0.2.0/24` reach the route;
//! 8. remove `b-<i>`, then 9. remove `c-<i>`, the last.
//!
//! A Gateway API route cannot take a password or an address limit, so steps 5 to 7 are refused
//! there at the plan (`422`, the planner's `feature_unsupported`) and only the plan is timed.
//!
//! # What it reports for each step
//!
//! - The median plan and apply times and the step's wall time.
//! - Served: the time from the step's last apply until Traefik answers every hostname of the step
//!   as expected (200, a redirect, 401, 403 or 404), polled every 100 ms at Traefik's `web` entry
//!   point (`ROUTE_COST_TRAEFIK`, which the script sets).
//! - Cluster calls: the semantic calls the API made (`Recording`), not HTTP requests.
//! - What the thread that drives the API allocated during the step (bytes, peak and count). The API
//!   runs on a current-thread runtime, so its kube client runs on that thread too.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
#[expect(dead_code, reason = "the cost run plans and applies by itself")]
mod common;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Write as _;
    use std::time::{Duration, Instant};

    use axum::Router;
    use axum::http::StatusCode;
    use kube::api::{Api, DynamicObject, ListParams};
    use kube::core::{ApiResource, GroupVersionKind};
    use serde::Deserialize;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::Service;
    use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
    use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
    use zeabur_kube::recording::Recording;
    use zeabur_model::http_route::HttpRoute;
    use zeabur_test_support::allocations::{Allocations, measure};
    use zeabur_test_support::sandbox::{Sandbox, create};

    use crate::common::{app, apply_body, send};

    /// How many web services the baseline project has: the six routes of the overview cost run's
    /// baseline (`crates/zeabur-kube/tests/overview_cost.rs`).
    const BASELINE: usize = 6;
    const DOMAIN: &str = "route-cost.test";
    const SERVED_WITHIN: Duration = Duration::from_secs(180);

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Backend {
        TraefikIngress,
        GatewayApi,
    }

    impl Backend {
        const fn label(self) -> &'static str {
            match self {
                Self::TraefikIngress => "Traefik Ingress",
                Self::GatewayApi => "Gateway API",
            }
        }

        const fn kind(self) -> &'static str {
            match self {
                Self::TraefikIngress => "Ingress",
                Self::GatewayApi => "HTTPRoute",
            }
        }
    }

    /// What Traefik answers for a hostname after a step.
    #[derive(Clone, Copy)]
    enum Answer {
        Ok,
        Redirect,
        Password,
        Forbidden,
        Gone,
    }

    impl Answer {
        const fn holds(self, status: u16) -> bool {
            match self {
                Self::Ok => status == 200,
                Self::Redirect => matches!(status, 301 | 308),
                Self::Password => status == 401,
                Self::Forbidden => status == 403,
                Self::Gone => status == 404,
            }
        }
    }

    struct Step {
        name: &'static str,
        /// The change for service `i`.
        change: fn(&Project, usize) -> Value,
        /// What each service's hostnames answer afterwards.
        answers: &'static [(&'static str, Answer)],
        /// Whether a Gateway API route refuses it.
        middleware: bool,
    }

    /// The project a step runs in: its namespace, its backend and each hostname's route.
    struct Project {
        namespace: String,
        backend: Backend,
        routes: BTreeMap<String, String>,
    }

    impl Project {
        fn route(&self, hostname: &str) -> Value {
            json!({"kind": self.backend.kind(), "name": self.routes[hostname]})
        }

        fn add(&self, i: usize, hostname: &str) -> Value {
            let workload = json!({"kind": "Deployment", "name": format!("web-{i}")});
            match self.backend {
                Backend::TraefikIngress => {
                    json!({"op": "addDomain", "workload": workload, "hostname": hostname})
                }
                Backend::GatewayApi => json!({
                    "op": "addDomain", "workload": workload, "hostname": hostname,
                    "route": {"type": "gateway", "namespace": self.namespace, "name": "web", "sectionName": "web"},
                }),
            }
        }
    }

    fn host(prefix: &str, i: usize) -> String {
        format!("{prefix}-{i}.{DOMAIN}")
    }

    const STEPS: [Step; 9] = [
        Step {
            name: "add a domain",
            change: |p, i| p.add(i, &host("a", i)),
            answers: &[("a", Answer::Ok)],
            middleware: false,
        },
        Step {
            name: "add a second domain",
            change: |p, i| p.add(i, &host("b", i)),
            answers: &[("b", Answer::Ok)],
            middleware: false,
        },
        Step {
            name: "redirect",
            change: |p, i| {
                json!({"op": "redirect", "route": p.route(&host("b", i)),
                    "hostname": host("b", i), "to": host("a", i), "permanent": true})
            },
            answers: &[("b", Answer::Redirect)],
            middleware: false,
        },
        Step {
            name: "rename a domain",
            change: |p, i| {
                json!({"op": "renameDomain", "route": p.route(&host("a", i)),
                    "from": host("a", i), "to": host("c", i)})
            },
            answers: &[("c", Answer::Ok), ("a", Answer::Gone)],
            middleware: false,
        },
        Step {
            name: "basic auth on",
            change: |p, i| {
                json!({"op": "basicAuth", "route": p.route(&host("c", i)),
                    "user": {"username": "ops", "password": "cost-run-password"}})
            },
            answers: &[("c", Answer::Password)],
            middleware: true,
        },
        Step {
            name: "basic auth off",
            change: |p, i| json!({"op": "basicAuth", "route": p.route(&host("c", i))}),
            answers: &[("c", Answer::Ok)],
            middleware: true,
        },
        Step {
            name: "address limit on",
            change: |p, i| {
                json!({"op": "ipAllow", "route": p.route(&host("c", i)),
                    "enabled": true, "cidrs": ["192.0.2.0/24"]})
            },
            answers: &[("c", Answer::Forbidden)],
            middleware: true,
        },
        Step {
            name: "remove a domain",
            change: |p, i| {
                json!({"op": "removeDomain", "route": p.route(&host("b", i)),
                    "hostname": host("b", i)})
            },
            answers: &[("b", Answer::Gone)],
            middleware: false,
        },
        Step {
            name: "remove the last domain",
            change: |p, i| {
                json!({"op": "removeDomain", "route": p.route(&host("c", i)),
                    "hostname": host("c", i)})
            },
            answers: &[("c", Answer::Gone)],
            middleware: false,
        },
    ];

    struct Measured {
        plans: Vec<Duration>,
        applies: Vec<Duration>,
        wall: Duration,
        refused: usize,
    }

    fn rules() -> Value {
        json!([{"apiGroups": ["*"], "resources": ["*"], "verbs": ["*"]}])
    }

    /// What the cost run reads of a Gateway's status.
    #[derive(Deserialize)]
    struct Programmed {
        #[serde(default)]
        status: GatewayStatus,
    }

    #[derive(Default, Deserialize)]
    struct GatewayStatus {
        #[serde(default)]
        conditions: Vec<Condition>,
    }

    fn gateway_resource() -> ApiResource {
        ApiResource::from_gvk_with_plural(
            &GroupVersionKind::gvk("gateway.networking.k8s.io", "v1", "Gateway"),
            "gateways",
        )
    }

    /// The services, and for Gateway API the Gateway `web` with one HTTP listener on Traefik's
    /// `web` entry point; then waits until every pod is ready and the Gateway is programmed.
    async fn project(sandbox: &Sandbox, backend: Backend, services: usize) {
        let ns = sandbox.namespace();
        for i in 0..services {
            let name = format!("web-{i}");
            create(
                &sandbox.admin_api::<Deployment>(),
                json!({
                    "metadata": {"name": name},
                    "spec": {
                        "replicas": 1,
                        "selector": {"matchLabels": {"app": name}},
                        "template": {
                            "metadata": {"labels": {"app": name}},
                            "spec": {"containers": [{
                                "name": "web",
                                "image": "busybox:1.37",
                                "imagePullPolicy": "IfNotPresent",
                                "command": ["sh", "-c",
                                    "mkdir -p /www && echo ok > /www/index.html && exec httpd -f -p 8080 -h /www"],
                                "ports": [{"containerPort": 8080}],
                                "resources": {"requests": {"cpu": "5m", "memory": "8Mi"}},
                            }]},
                        },
                    },
                }),
            )
            .await;
            create(
                &sandbox.admin_api::<Service>(),
                json!({
                    "metadata": {"name": name},
                    "spec": {"selector": {"app": name},
                        "ports": [{"name": "http", "port": 80, "targetPort": 8080}]},
                }),
            )
            .await;
        }
        let gateways =
            Api::<DynamicObject>::namespaced_with(sandbox.admin().clone(), ns, &gateway_resource());
        if backend == Backend::GatewayApi {
            create(
                &gateways,
                json!({
                    "apiVersion": "gateway.networking.k8s.io/v1",
                    "kind": "Gateway",
                    "metadata": {"name": "web"},
                    "spec": {"gatewayClassName": "traefik", "listeners": [{
                        "name": "web", "protocol": "HTTP", "port": 8000,
                        "allowedRoutes": {"namespaces": {"from": "Same"}},
                    }]},
                }),
            )
            .await;
        }
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            let ready = sandbox
                .admin_api::<Deployment>()
                .list(&ListParams::default())
                .await
                .unwrap()
                .items
                .iter()
                .filter(|d| {
                    d.status
                        .as_ref()
                        .and_then(|s| s.ready_replicas)
                        .unwrap_or(0)
                        >= 1
                })
                .count();
            let programmed = backend != Backend::GatewayApi
                || gateways
                    .get("web")
                    .await
                    .ok()
                    .and_then(|g| serde_json::from_value::<Programmed>(g.data).ok())
                    .is_some_and(|g| {
                        g.status
                            .conditions
                            .iter()
                            .any(|c| c.type_ == "Programmed" && c.status == "True")
                    });
            if ready == services && programmed {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{ready} of {services} services ready, Gateway programmed: {programmed}"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Each hostname of the project's routes, and the route that has it.
    async fn routes(sandbox: &Sandbox, backend: Backend) -> BTreeMap<String, String> {
        let mut routes = BTreeMap::new();
        match backend {
            Backend::TraefikIngress => {
                for ingress in sandbox
                    .admin_api::<Ingress>()
                    .list(&ListParams::default())
                    .await
                    .unwrap()
                {
                    let name = ingress.metadata.name.unwrap_or_default();
                    for rule in ingress.spec.and_then(|s| s.rules).unwrap_or_default() {
                        if let Some(host) = rule.host {
                            routes.insert(host, name.clone());
                        }
                    }
                }
            }
            Backend::GatewayApi => {
                let resource = ApiResource::from_gvk_with_plural(
                    &GroupVersionKind::gvk("gateway.networking.k8s.io", "v1", "HTTPRoute"),
                    "httproutes",
                );
                let api = Api::<DynamicObject>::namespaced_with(
                    sandbox.admin().clone(),
                    sandbox.namespace(),
                    &resource,
                );
                for object in api.list(&ListParams::default()).await.unwrap() {
                    let route =
                        HttpRoute::from_value(serde_json::to_value(object).unwrap()).unwrap();
                    let name = route.metadata.name.clone().unwrap_or_default();
                    for host in route.spec.hostnames.unwrap_or_default() {
                        routes.insert(host, name.clone());
                    }
                }
            }
        }
        routes
    }

    /// The status Traefik answers for `hostname`.
    async fn status(traefik: &str, hostname: &str) -> u16 {
        let Ok(mut socket) = tokio::net::TcpStream::connect(traefik).await else {
            return 0;
        };
        let request = format!("GET / HTTP/1.1\r\nHost: {hostname}\r\nConnection: close\r\n\r\n");
        if socket.write_all(request.as_bytes()).await.is_err() {
            return 0;
        }
        let mut head = [0; 12];
        if socket.read_exact(&mut head).await.is_err() {
            return 0;
        }
        std::str::from_utf8(&head[9..12])
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    /// How long after now until every service's hostnames answer as `step` says, or `None`.
    async fn served(traefik: &str, step: &Step, services: usize) -> Option<Duration> {
        let started = Instant::now();
        while started.elapsed() < SERVED_WITHIN {
            let mut all = true;
            'hosts: for i in 0..services {
                for (prefix, answer) in step.answers {
                    if !answer.holds(status(traefik, &host(prefix, i)).await) {
                        all = false;
                        break 'hosts;
                    }
                }
            }
            if all {
                return Some(started.elapsed());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        None
    }

    async fn run_step(app: &Router, project: &Project, step: &Step, services: usize) -> Measured {
        let (ns, backend) = (&project.namespace, project.backend);
        let mut measured = Measured {
            plans: Vec::new(),
            applies: Vec::new(),
            wall: Duration::ZERO,
            refused: 0,
        };
        let started = Instant::now();
        for i in 0..services {
            let changes = json!([(step.change)(project, i)]);
            let planning = Instant::now();
            let (status, planned) = send(
                app,
                "POST",
                &format!("/api/v1/projects/{ns}/plan"),
                Some(&json!({"changes": changes})),
            )
            .await;
            measured.plans.push(planning.elapsed());
            if step.middleware && backend == Backend::GatewayApi {
                assert_eq!(
                    status,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "{}: {planned}",
                    step.name
                );
                measured.refused += 1;
                continue;
            }
            assert_eq!(status, StatusCode::OK, "{}: {planned}", step.name);
            let applying = Instant::now();
            let (status, applied) = send(
                app,
                "POST",
                &format!("/api/v1/projects/{ns}/apply"),
                Some(&apply_body(&changes, &planned)),
            )
            .await;
            measured.applies.push(applying.elapsed());
            assert_eq!(status, StatusCode::OK, "{}: {applied}", step.name);
        }
        measured.wall = started.elapsed();
        measured
    }

    fn median(times: &mut [Duration]) -> String {
        times.sort();
        times.get(times.len() / 2).map_or_else(
            || "-".to_owned(),
            |t| format!("{:.0} ms", t.as_secs_f64() * 1000.0),
        )
    }

    fn run(
        out: &mut impl std::io::Write,
        traefik: &str,
        backend: Backend,
        label: &str,
        scale: usize,
    ) {
        let services = BASELINE * scale;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let sandbox = runtime.block_on(Sandbox::new("zeabur-route-cost", rules()));
        let ns = sandbox.namespace().to_owned();
        runtime.block_on(project(&sandbox, backend, services));
        let cluster = Recording::new(sandbox.user().clone());
        let app = app(&cluster);
        let total = Instant::now();
        for step in &STEPS {
            let project = Project {
                namespace: ns.clone(),
                backend,
                routes: runtime.block_on(routes(&sandbox, backend)),
            };
            let calls = cluster.calls().len();
            let (mut measured, allocations): (Measured, Allocations) =
                measure(&runtime, run_step(&app, &project, step, services));
            let calls = cluster.calls().len() - calls;
            let served = if measured.refused > 0 {
                "refused".to_owned()
            } else {
                runtime
                    .block_on(served(traefik, step, services))
                    .map_or_else(
                        || format!("not within {} s", SERVED_WITHIN.as_secs()),
                        |t| format!("{:.1} s", t.as_secs_f64()),
                    )
            };
            writeln!(
                out,
                "| {} | {label} | {} | {} | {} | {} | {:.1} s | {served} | {calls} | {} | {} | {} |",
                backend.label(),
                step.name,
                services,
                median(&mut measured.plans),
                median(&mut measured.applies),
                measured.wall.as_secs_f64(),
                allocations.bytes_total,
                allocations.bytes_peak,
                allocations.count,
            )
            .unwrap();
        }
        writeln!(
            out,
            "| {} | {label} | all steps | {} | | | {:.1} s | | | | | |",
            backend.label(),
            services * STEPS.len(),
            total.elapsed().as_secs_f64(),
        )
        .unwrap();
        drop(app);
        drop(sandbox);
    }

    #[test]
    #[ignore = "a manual cost run on a disposable cluster, not a check"]
    fn print_what_route_writes_cost() {
        let traefik = std::env::var("ROUTE_COST_TRAEFIK")
            .expect("ROUTE_COST_TRAEFIK, Traefik's web entry point as host:port");
        let mut out = std::io::stdout().lock();
        writeln!(out, "| Backend | Layout | Step | Plans | Plan (median) | Apply (median) | Step wall time | Served after | Cluster calls | Bytes allocated | Peak bytes | Allocations |").unwrap();
        writeln!(
            out,
            "|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
        )
        .unwrap();
        for backend in [Backend::TraefikIngress, Backend::GatewayApi] {
            for (label, scale) in [("baseline (1x)", 1), ("10x", 10)] {
                run(&mut out, &traefik, backend, label, scale);
            }
        }
    }
}
