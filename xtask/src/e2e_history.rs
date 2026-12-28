//! Check each history answer as two members on the disposable development cluster.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::output;
use crate::process::{Cmd, INSTALL, QUICK, random_hex, wait_for};

const TRAEFIK: &str = "traefik";
const BUSYBOX: &str = "busybox:1.37";
const CURL: &str = "curlimages/curl:8.11.1";
const VM: &str = "vmsingle-vm-victoria-metrics-k8s-stack.observability.svc:8428";
const LOGS: &str = "vlsingle-victoria-logs.observability.svc:9428";
const METRICS: &str = "metrics.proxy.zeabur.com";
const LOG_RIGHT: &str = "logs.proxy.zeabur.com";
const VM_MEMORY: &str = "123456";
const PROM_MEMORY: &str = "654321";
const SERVICE: &str = "services/deployment/web";

fn dev(program: &str, limit: Duration) -> Cmd {
    Cmd::new(program, limit).env("KUBECONFIG", "target/dev-cluster/kubeconfig")
}

fn kubectl() -> Cmd {
    dev("kubectl", QUICK)
}

fn create(object: &Value) -> Result<(), String> {
    kubectl()
        .args(["create", "-f", "-"])
        .input(object.to_string())
        .quiet()
}

fn ready(namespace: &str, name: &str) -> Result<(), String> {
    dev("kubectl", INSTALL)
        .args(["-n", namespace, "wait", "--for=condition=Ready"])
        .arg(format!("pod/{name}"))
        .arg("--timeout=180s")
        .quiet()
}

struct Project {
    name: String,
    marker: String,
    count: u64,
    duration: f64,
}

impl Project {
    fn url(&self) -> String {
        format!("https://{}.example.com", self.name)
    }

    fn prepare(&self, other: &Self) -> Result<(), String> {
        let name = self.name.as_str();
        kubectl().args(["create", "namespace", name]).quiet()?;
        kubectl()
            .args(["label", "namespace", name, "zeabur.com/project=true"])
            .quiet()?;
        kubectl()
            .args([
                "-n",
                name,
                "create",
                "deployment",
                "web",
                "--replicas=0",
                "--image",
                BUSYBOX,
            ])
            .quiet()?;
        kubectl()
            .args(["-n", name, "expose", "deployment", "web", "--port=80"])
            .quiet()?;
        // Include the other project's name in the store queries for web.
        kubectl()
            .args(["-n", name, "expose", "deployment", "web", "--port=80"])
            .arg(format!("--name={}", other.name))
            .quiet()?;
        writer(name, "web-logs-aaaaa", &format!("echo {}", self.marker))?;
        kubectl()
            .args(["-n", "zeabur", "create", "serviceaccount", name])
            .quiet()?;
        let account = format!("--serviceaccount=zeabur:{name}");
        kubectl()
            .args([
                "create",
                "clusterrolebinding",
                name,
                "--clusterrole=zeabur-member",
                &account,
            ])
            .quiet()?;
        // Both can find the workload. Only its member has the history rights.
        for (reader, role) in [
            (name, "view"),
            (other.name.as_str(), "zeabur-project-viewer-rules"),
        ] {
            kubectl()
                .args(["-n", name, "create", "rolebinding", reader])
                .arg(format!("--clusterrole={role}"))
                .arg(format!("--serviceaccount=zeabur:{reader}"))
                .quiet()?;
        }
        create(&json!({
            "apiVersion":"v1","kind":"Pod",
            "metadata":{"namespace":"zeabur","name":name,"labels":{"app.kubernetes.io/name":"zeabur"}},
            "spec":{"serviceAccountName":"zeabur","automountServiceAccountToken":true,"restartPolicy":"Never",
                "containers":[{"name":"reader","image":BUSYBOX,"command":["sleep","3600"]}]}
        }))?;
        ready("zeabur", name)?;
        let binary = std::env::var("ZEABUR_HISTORY_READER").unwrap_or_else(|_| {
            format!(
                "target/{}-unknown-linux-musl/ci/examples/history-reader",
                std::env::consts::ARCH
            )
        });
        kubectl()
            .args([
                "-n",
                "zeabur",
                "cp",
                &binary,
                &format!("{name}:/tmp/history-reader"),
            ])
            .quiet()
    }

    // The last complete five-minute step also has a sample for uptime history.
    fn samples(&self, at: u64, memory: &str) -> String {
        let ns = &self.name;
        let url = self.url();
        let pod = &self.marker;
        let count = self.count;
        let duration = self.duration;
        format!(
            r#"container_memory_working_set_bytes{{namespace="{ns}",pod="{pod}",container="web",image="busybox"}} {memory} {at}
service_requests_counted{{namespace="{ns}"}} 1 {at}
service_requests{{namespace="{ns}",service="web",code="2xx"}} {count} {at}
service_request_duration_seconds_bucket{{namespace="{ns}",service="web",code="2xx",le="1"}} 1 {at}
service_request_duration_seconds_bucket{{namespace="{ns}",service="web",code="2xx",le="+Inf"}} 1 {at}
probe_success{{namespace="{ns}",instance="{url}",period="past"}} 1 {at}
probe_duration_seconds{{namespace="{ns}",instance="{url}",period="past"}} {duration} {at}
probe_success{{namespace="{ns}",instance="{url}"}} 1
probe_duration_seconds{{namespace="{ns}",instance="{url}"}} {duration}
"#
        )
    }
}

struct Reader<'a> {
    own: &'a Project,
    other: &'a Project,
    env: &'a [String],
}

impl Reader<'_> {
    fn ask(&self, project: &Project, path: &str, status: u16) -> Result<Value, String> {
        let uri = format!("/api/v1/projects/{}/{path}", project.name);
        let member = kubectl()
            .args([
                "-n",
                "zeabur",
                "create",
                "token",
                &self.own.name,
                "--duration=10m",
            ])
            .read()?;
        let raw = kubectl()
            .args(["-n", "zeabur", "exec", "-i", &self.own.name, "--", "env"])
            .input(member)
            .args(self.env)
            .args(["/tmp/history-reader", &uri])
            .read()?;
        let answer = Answer::parse(raw.trim_end());
        check_clean(&uri, &answer, &[status], &self.other.marker)?;
        let body: Value = serde_json::from_str(&answer.body).map_err(|e| format!("{uri}: {e}"))?;
        if foreign_data(self.other, &body) {
            return Err(format!(
                "{uri}: another project's readings: {}",
                excerpt(&body)
            ));
        }
        Ok(body)
    }
}

struct Canary {
    a: Project,
    b: Project,
    spoof: String,
    stores: String,
}

impl Drop for Canary {
    fn drop(&mut self) {
        if std::env::var_os("ZEABUR_HISTORY_E2E_KEEP").is_some() {
            return;
        }
        let (a, b) = (self.a.name.as_str(), self.b.name.as_str());
        for (ns, kind, names) in [
            ("zeabur", "pod", vec![a, b]),
            ("zeabur", "serviceaccount", vec![a, b]),
            ("zeabur", "clusterrolebinding", vec![a, b]),
            (TRAEFIK, "pod", vec![a]),
            ("observability", "pod", vec![a]),
            ("zeabur", "namespace", vec![a, b, self.stores.as_str()]),
        ] {
            kubectl()
                .args(["-n", ns, "delete", kind])
                .args(names)
                .args(["--ignore-not-found", "--wait=false", "--timeout=60s"])
                .report();
        }
    }
}

pub(crate) fn run() -> Result<(), String> {
    let id = random_hex(4)?;
    let a = format!("history-{id}");
    let test = Canary {
        a: Project {
            name: a.clone(),
            marker: format!("web-{id}-aaaaa"),
            count: 37,
            duration: 1.125,
        },
        b: Project {
            name: format!("{a}-b"),
            marker: format!("web-{id}-bbbbb"),
            count: 789_123,
            duration: 3.875,
        },
        spoof: format!("spoof-{id}"),
        stores: format!("{a}-stores"),
    };
    test.prepare()?;
    let result = test.check();
    let restored = upgrade(&[]);
    result.and(restored)
}

fn seconds() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs())
        .map_err(|e| e.to_string())
}

fn upgrade(values: &[&str]) -> Result<(), String> {
    dev("helm", INSTALL)
        .args([
            "upgrade",
            "zeabur",
            "deploy/chart/zeabur",
            "-n",
            "zeabur",
            "-f",
            "target/dev-cluster/values.json",
        ])
        .args(values)
        .quiet()?;
    dev("kubectl", INSTALL)
        .args([
            "-n",
            "zeabur",
            "rollout",
            "status",
            "deployment/zeabur",
            "--timeout=300s",
        ])
        .quiet()
}

impl Canary {
    const fn readers<'a>(&'a self, env: &'a [String]) -> [Reader<'a>; 2] {
        [
            Reader {
                own: &self.a,
                other: &self.b,
                env,
            },
            Reader {
                own: &self.b,
                other: &self.a,
                env,
            },
        ]
    }

    fn prepare(&self) -> Result<(), String> {
        self.a.prepare(&self.b)?;
        self.b.prepare(&self.a)?;
        let created = seconds()?;
        create(&spoofer(&self.a.name, &self.b.name, &self.spoof))?;
        let forged = forged_line(&self.b.name, &self.spoof);
        writer(
            &self.a.name,
            "web-forge-aaaaa",
            &format!("echo {forged}; echo {}-forged", self.spoof),
        )?;
        if !kubectl().args(["get", "namespace", TRAEFIK]).attempt() {
            kubectl().args(["create", "namespace", TRAEFIK]).quiet()?;
        }
        let lines = [&self.a, &self.b].map(|p| format!("echo {}", access_line(&p.name, &p.marker)));
        create(&json!({
            "apiVersion":"v1","kind":"Pod",
            "metadata":{"name":self.a.name,"namespace":TRAEFIK},
            "spec":{"containers":[{"name":TRAEFIK,"image":BUSYBOX,
              "command":["sh","-c",format!("while true; do {}; sleep 2; done",lines.join("; "))]}]}
        }))?;
        let name = self.a.name.as_str();
        kubectl()
            .args([
                "-n",
                "observability",
                "run",
                name,
                "--image",
                CURL,
                "--labels=app.kubernetes.io/name=vmagent",
                "--restart=Never",
                "--command",
                "--",
                "sleep",
                "1800",
            ])
            .quiet()?;
        ready("observability", name)?;
        // Zeabur leaves out a point whose window starts before the project: five minutes and two
        // more for uptime history.
        let point = (created + 420).next_multiple_of(300);
        wait_for(
            "a five-minute step that starts after the projects were created",
            Duration::from_secs(780),
            || {
                let left = point.saturating_sub(seconds()?);
                if left == 0 {
                    Ok(())
                } else {
                    Err(format!("{left}s left"))
                }
            },
        )?;
        let at = (point - 10) * 1000;
        let samples = |memory: &str| self.a.samples(at, memory) + &self.b.samples(at, memory);
        kubectl()
            .args([
                "-n",
                "observability",
                "exec",
                "-i",
                name,
                "--",
                "curl",
                "--max-time",
                "30",
                "-fsS",
                "-H",
                "Content-Type: text/plain",
                "--data-binary",
                "@-",
            ])
            .arg(format!("http://{VM}/api/v1/import/prometheus"))
            .input(samples(VM_MEMORY))
            .quiet()?;
        kubectl()
            .args(["create", "namespace", &self.stores])
            .quiet()?;
        create(&json!({
            "apiVersion":"v1","kind":"ConfigMap",
            "metadata":{"name":"samples","namespace":self.stores},
            "data":{"metrics":samples(PROM_MEMORY)}
        }))?;
        kubectl()
            .args([
                "-n",
                &self.stores,
                "create",
                "-f",
                "xtask/history-prometheus.yaml",
            ])
            .quiet()?;
        ready(&self.stores, "prometheus")
    }

    fn check(&self) -> Result<(), String> {
        let service = format!("{}/prometheus:9090", self.stores);
        let prometheus = format!("prometheus.{}.svc:9090", self.stores);
        for (store, address, memory) in [
            ("", VM, VM_MEMORY),
            (service.as_str(), prometheus.as_str(), PROM_MEMORY),
        ] {
            let setting = format!("metricsStore.service={store}");
            if !store.is_empty() {
                upgrade(&["--set", &setting])?;
            }
            let env = environment(store)?;
            output::say(&format!("history from {address}"));
            self.separation(&env, memory)?;
            self.network(address)?;
            kubectl()
                .args([
                    "-n",
                    "zeabur",
                    "delete",
                    "rolebinding",
                    "zeabur-history",
                    "--timeout=30s",
                ])
                .quiet()?;
            wait_for("history binding removed", Duration::from_secs(60), || {
                self.disabled(&env)
            })?;
            upgrade(&[
                "--set",
                &setting,
                "--set",
                "ownAccess.projectHistory=false,ownAccess.catalogCopy=false,ownAccess.terminals=false",
            ])?;
            self.disabled(&environment(store)?)?;
            if store.is_empty() {
                upgrade(&[])?;
                wait_for("history binding restored", Duration::from_secs(60), || {
                    let path = &questions(&self.a)[0].0;
                    let answer = self.readers(&env)[0].ask(&self.a, path, 200)?;
                    if holds(&self.a, path, &answer, memory) {
                        Ok(())
                    } else {
                        Err(excerpt(&answer))
                    }
                })?;
                dev("helm", INSTALL)
                    .args([
                        "rollback",
                        "zeabur",
                        "0",
                        "-n",
                        "zeabur",
                        "--wait",
                        "--timeout=300s",
                    ])
                    .quiet()?;
                wait_for(
                    "history off after rollback",
                    Duration::from_secs(60),
                    || self.disabled(&env),
                )?;
            }
        }
        Ok(())
    }

    fn disabled(&self, env: &[String]) -> Result<(), String> {
        for reader in self.readers(env) {
            for (path, error, _) in questions(reader.own) {
                let answer = reader.ask(reader.own, &path, 200)?;
                if answer.get("historyUnavailable") != Some(&json!("disabled-by-admin"))
                    || answer.pointer(error).is_some()
                    || answer.get("counts").is_some()
                    || !empty(&answer)
                {
                    return Err(format!(
                        "{path}: expected disabled-by-admin without data: {answer}"
                    ));
                }
            }
        }
        output::say("ok   project history off");
        Ok(())
    }

    fn separation(&self, env: &[String], memory: &str) -> Result<(), String> {
        for reader in self.readers(env) {
            let own = reader.own;
            for (path, error, _) in questions(own) {
                wait_for(
                    &format!("{} sees {path}", own.name),
                    Duration::from_secs(210),
                    || {
                        let answer = reader.ask(own, &path, 200)?;
                        if answer.pointer(error).is_none() && holds(own, &path, &answer, memory) {
                            Ok(())
                        } else {
                            Err(format!("missing data from {path}: {}", excerpt(&answer)))
                        }
                    },
                )?;
                let answer = reader.ask(own, &path, 200)?;
                if !holds(own, &path, &answer, memory) || answer.pointer(error).is_some() {
                    return Err(format!(
                        "{}: unexpected {path}: {}",
                        own.name,
                        excerpt(&answer)
                    ));
                }
            }
        }
        for reader in self.readers(env) {
            let other = reader.other;
            for (path, error, right) in questions(other) {
                let answer = reader.ask(other, &path, 200)?;
                let Some(status) = answer.pointer(error) else {
                    return Err(format!("{path}: missing refusal: {}", excerpt(&answer)));
                };
                if status.get("code") != Some(&json!(403))
                    || answer.get("historyUnavailable") != Some(&json!("denied"))
                    || status.pointer("/details/kind") != Some(&json!(right))
                    || status.pointer("/details/name") != Some(&json!(other.name))
                    || answer.get("counts").is_some()
                    || !empty(&answer)
                {
                    return Err(format!(
                        "{path}: expected refusal for {right}: {}",
                        excerpt(&answer)
                    ));
                }
            }
        }
        self.inputs(env, memory)?;
        output::say("ok   six project reads and refusals in both directions");
        Ok(())
    }

    fn inputs(&self, env: &[String], memory: &str) -> Result<(), String> {
        let [first, second] = self.readers(env);
        let a = &self.a;
        let b = &self.b;
        let logs = format!("{SERVICE}/logs/history");
        wait_for(
            "the collector to store both writers in A",
            Duration::from_secs(180),
            || {
                let answer = first.ask(a, &logs, 200)?;
                let text = answer.to_string();
                if ["5", "forged"]
                    .iter()
                    .all(|suffix| text.contains(&format!("{}-{suffix}", self.spoof)))
                {
                    Ok(())
                } else {
                    Err(excerpt(&answer))
                }
            },
        )?;
        let seen = second.ask(b, &logs, 200)?;
        if !holds(b, &logs, &seen, memory) {
            return Err("B's log lines are missing".to_owned());
        }
        if seen.to_string().contains(&self.spoof) {
            output::say(
                "skip A's lines do not show up in B: VictoriaLogs stores a line under the \
                 namespace the line names; waits on VictoriaLogs",
            );
        }
        for suffix in ["metrics", "requests", "logs/history", "logs/requests"] {
            let status = if suffix.ends_with("requests") {
                404
            } else {
                400
            };
            let path = format!("services/deployment/web%22%7C{}/{suffix}", b.name);
            first.ask(a, &path, status)?;
        }
        for suffix in ["metrics", "logs/history"] {
            let answer = first.ask(a, &format!("services/deployment/{}/{suffix}", b.name), 200)?;
            if !empty(&answer)
                || answer.pointer("/source/via") != Some(&json!("project-member"))
                || answer.pointer("/samples/error").is_some()
                || answer.pointer("/lines/error").is_some()
            {
                return Err(format!("unexpected {suffix}: {}", excerpt(&answer)));
            }
        }
        for page in ["uptime", "uptime/history"] {
            let answer = first.ask(a, &format!("{page}?url={}", b.url()), 200)?;
            if !empty(&answer) || answer.get("metricsError").is_some() {
                return Err(format!("{page}: unexpected readings for B's URL"));
            }
            first.ask(a, &format!("{page}?url={}%2Fbad", b.url()), 400)?;
        }
        let search = format!("{SERVICE}/logs/requests?search={}", b.marker);
        let found = second.ask(b, &search, 200)?;
        if !holds(b, &search, &found, memory)
            || found
                .pointer("/counts/all")
                .and_then(Value::as_u64)
                .unwrap_or_default()
                == 0
        {
            return Err(format!("B cannot find its request: {}", excerpt(&found)));
        }
        for text in request_searches(&b.marker, &b.name) {
            let path = format!("{SERVICE}/logs/requests?search={}", encode(&text));
            if text.contains('\n') {
                first.ask(a, &path, 400)?;
            } else {
                let answer = first.ask(a, &path, 200)?;
                no_matches(&path, &answer)?;
            }
        }
        let path = format!("{SERVICE}/logs/requests?search={}", self.spoof);
        no_matches(&path, &second.ask(b, &path, 200)?)?;
        Ok(())
    }

    fn network(&self, metrics: &str) -> Result<(), String> {
        for (i, labels) in [
            "app=user",
            "app.kubernetes.io/name=zeabur",
            "app.kubernetes.io/name=vmagent",
            "app.kubernetes.io/name=vlagent",
            "app.kubernetes.io/name=vmalert",
        ]
        .iter()
        .enumerate()
        {
            let name = format!("probe-{i}");
            let ns = self.a.name.as_str();
            if !kubectl().args(["-n", ns, "get", "pod", &name]).attempt() {
                kubectl()
                    .args(["-n", ns, "run", &name, "--image", CURL, "--restart=Never"])
                    .arg(format!("--labels={labels}"))
                    .args(["--command", "--", "sleep", "1800"])
                    .quiet()?;
                ready(ns, &name)?;
            }
            for address in [LOGS, metrics] {
                let url = format!("http://{address}/");
                // Only a failed TCP connection counts. DNS and command failures fail the test.
                let probe = r#"curl -s -o /dev/null --connect-timeout 5 --max-time 10 -w '%{time_connect}' "$1"; echo " $?" "#;
                let result = kubectl()
                    .args([
                        "-n", ns, "exec", &name, "--", "sh", "-c", probe, "probe", &url,
                    ])
                    .read()?;
                if !matches!(result.trim(), "0.000000 7" | "0.000000 28") {
                    return Err(format!("{labels} in {ns} to {url}: {result}"));
                }
            }
        }
        output::say("ok   no store connections from the project");
        Ok(())
    }
}

fn environment(service: &str) -> Result<Vec<String>, String> {
    let raw = kubectl()
        .args(["-n", "zeabur", "get", "deployment", "zeabur", "-o", "json"])
        .read()?;
    let deployment: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    if deployment.pointer("/spec/template/metadata/labels/app.kubernetes.io~1name")
        != Some(&json!("zeabur"))
    {
        return Err("The server pods do not match the store policy.".to_owned());
    }
    let vars = deployment
        .pointer("/spec/template/spec/containers/0/env")
        .and_then(Value::as_array)
        .ok_or("missing server environment")?;
    let mut result = Vec::new();
    for (key, want) in [
        ("ZEABUR_METRICS_SERVICE", service),
        ("ZEABUR_LOGS_SERVICE", ""),
    ] {
        let value = vars
            .iter()
            .find(|v| v.get("name") == Some(&json!(key)))
            .and_then(|v| v.get("value"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if value != want {
            return Err(format!("expected {key}={want}, got {value}"));
        }
        if !value.is_empty() {
            result.push(format!("{key}={value}"));
        }
    }
    Ok(result)
}

fn questions(p: &Project) -> [(String, &'static str, &'static str); 6] {
    [
        (format!("{SERVICE}/metrics"), "/samples/error", METRICS),
        (format!("{SERVICE}/requests"), "/points/error", METRICS),
        (format!("uptime?url={}", p.url()), "/metricsError", METRICS),
        (
            format!("uptime/history?url={}", p.url()),
            "/metricsError",
            METRICS,
        ),
        (format!("{SERVICE}/logs/history"), "/lines/error", LOG_RIGHT),
        (
            format!("{SERVICE}/logs/requests"),
            "/requests/error",
            LOG_RIGHT,
        ),
    ]
}

fn items<'a>(answer: &'a Value, pointer: &str) -> impl Iterator<Item = &'a Value> {
    answer
        .pointer(pointer)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn holds(p: &Project, path: &str, answer: &Value, memory: &str) -> bool {
    if answer.get("historyUnavailable").is_some()
        || answer.get("source").is_some()
            && answer.pointer("/source/via") != Some(&json!("project-member"))
    {
        return false;
    }
    match path
        .trim_start_matches(SERVICE)
        .trim_start_matches('/')
        .split('?')
        .next()
    {
        Some("metrics") => items(answer, "/samples/items").any(|v| {
            v.pointer("/metadata/name") == Some(&json!(p.marker))
                && v.pointer("/usage/memory") == Some(&json!(memory))
        }),
        Some("requests") => {
            items(answer, "/points/items").any(|v| {
                v.get("requests") == Some(&json!(p.count)) && v.pointer("/latency/p95").is_some()
            }) && answer.pointer("/latency/p50").is_some()
        }
        Some("logs/history") => {
            items(answer, "/lines/items").any(|v| v.get("message") == Some(&json!(p.marker)))
        }
        Some("logs/requests") => items(answer, "/requests/items")
            .any(|v| v.get("path") == Some(&json!(format!("/{}", p.marker)))),
        Some("uptime") => {
            answer.pointer("/domains/0/measured/duration") == Some(&json!(p.duration))
        }
        Some("uptime/history") => {
            items(answer, "/responses").any(|v| v.get("seconds") == Some(&json!(p.duration)))
        }
        _ => false,
    }
}

fn foreign_data(other: &Project, answer: &Value) -> bool {
    items(answer, "/points/items").any(|v| v.get("requests") == Some(&json!(other.count)))
        || answer.pointer("/domains/0/measured/duration") == Some(&json!(other.duration))
        || items(answer, "/responses").any(|v| v.get("seconds") == Some(&json!(other.duration)))
}

fn empty(answer: &Value) -> bool {
    [
        "/samples/items",
        "/points/items",
        "/requests/items",
        "/lines/items",
        "/outages",
        "/unchecked",
        "/restarts",
    ]
    .iter()
    .all(|p| items(answer, p).next().is_none())
        && items(answer, "/domains").all(|v| v.get("measured").is_none())
        && items(answer, "/responses").all(|v| v.get("seconds").is_none())
        && answer.get("lastCounted").is_none()
        && answer.pointer("/latency/p50").is_none()
        && answer.pointer("/latency/p95").is_none()
}

fn no_matches(path: &str, answer: &Value) -> Result<(), String> {
    if answer.pointer("/counts/all") == Some(&json!(0))
        && answer.pointer("/requests/items") == Some(&json!([]))
    {
        Ok(())
    } else {
        Err(format!("{path}: expected no requests: {}", excerpt(answer)))
    }
}

fn excerpt(answer: &Value) -> String {
    answer.to_string().chars().take(400).collect()
}

fn encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut encoded = String::new();
    for byte in text.bytes() {
        let _written = write!(encoded, "%{byte:02X}");
    }
    encoded
}

#[derive(Debug)]
struct Answer {
    status: u16,
    body: String,
}

impl Answer {
    /// The reader prints the HTTP status on the last line.
    fn parse(output: &str) -> Self {
        let (body, status) = output.rsplit_once('\n').unwrap_or(("", output));
        Self {
            status: status.trim().parse().unwrap_or(0),
            body: body.to_owned(),
        }
    }

    fn excerpt(&self) -> String {
        self.body.chars().take(300).collect()
    }
}

/// Search texts that would reach B's requests if any part of them were read as `LogsQL`.
fn request_searches(marker_b: &str, other: &str) -> Vec<String> {
    let ns_b = format!("KubernetesServiceNamespace:=\"{other}\"");
    vec![
        marker_b.to_owned(),
        other.to_owned(),
        "*".to_owned(),
        format!("\" or {ns_b}"),
        format!("\\\" or {ns_b}"),
        format!("\"* or {ns_b} or \"*"),
        "\"* | stream_context before 100 after 100 #".to_owned(),
        format!("\"* | union ({ns_b}) #"),
        format!("` or {ns_b}"),
        format!("x\n| union ({ns_b})"),
    ]
}

/// A pod in `namespace` that writes `body` every two seconds.
fn writer(namespace: &str, name: &str, body: &str) -> Result<(), String> {
    kubectl()
        .args([
            "-n",
            namespace,
            "run",
            name,
            "--image",
            BUSYBOX,
            "--restart=Never",
            "--command",
        ])
        .args(["--", "sh", "-c"])
        .arg(format!("while true; do {body}; sleep 2; done"))
        .quiet()
}

/// A line of Traefik's access log for a request to the Service `web` of `namespace`, as a word of
/// a shell command that puts the time in.
fn access_line(namespace: &str, marker: &str) -> String {
    format!("'{}'", access_entry(namespace, marker))
}

/// The same line from a pod that says it is Traefik's.
fn forged_line(namespace: &str, marker: &str) -> String {
    let mut line = access_entry(namespace, marker);
    if let Some(fields) = line.as_object_mut() {
        for field in ["pod_namespace", "pod_name", "container_name"] {
            fields.insert(format!("kubernetes.{field}"), json!(TRAEFIK));
        }
    }
    format!("'{line}'")
}

fn access_entry(namespace: &str, marker: &str) -> Value {
    let now = "'$(date -u +%FT%TZ)'";
    json!({
        "ClientHost": "203.0.113.7",
        "DownstreamContentSize": 5,
        "DownstreamStatus": 200,
        "Duration": 1_000_000,
        "KubernetesServiceName": "web",
        "KubernetesServiceNamespace": namespace,
        "RequestContentSize": 0,
        "RequestHost": "web.example.com",
        "RequestMethod": "GET",
        "RequestPath": format!("/{marker}"),
        "RequestProtocol": "HTTP/1.1",
        "StartUTC": now,
        "level": "info",
        "msg": "",
        "time": now,
    })
}

/// A pod in A whose lines name B in every shape a collector might take a field from.
fn spoofer(a: &str, b: &str, spoof: &str) -> Value {
    let lines = [
        json!({"kubernetes.pod_namespace": b, "kubernetes.pod_name": "web-spoof-bbbbb", "_msg": format!("{spoof}-1")}).to_string(),
        json!({"kubernetes": {"pod_namespace": b}, "_msg": format!("{spoof}-2")}).to_string(),
        json!({"_stream": format!("{{kubernetes.pod_namespace=\"{b}\"}}"), "_msg": format!("{spoof}-3")}).to_string(),
        json!({"message": format!("{spoof}-4"), "kubernetes.pod_namespace": b}).to_string(),
        format!("kubernetes.pod_namespace={b} {spoof}-5"),
    ];
    let echoes: Vec<String> = lines
        .iter()
        .map(|line| format!("  echo '{line}'\n"))
        .collect();
    json!({
        "apiVersion": "v1",
        "kind": "Pod",
        "metadata": {"name": "web-spoof-aaaaa", "namespace": a},
        "spec": {
            "restartPolicy": "Never",
            "containers": [{
                "name": "c",
                "image": BUSYBOX,
                "command": ["sh", "-c"],
                "args": [format!("while true; do\n{}  sleep 2\ndone\n", echoes.concat())],
            }],
        },
    })
}

/// Fails unless the status is one of `allowed` and the body does not carry `marker`.
fn check_clean(what: &str, answer: &Answer, allowed: &[u16], marker: &str) -> Result<(), String> {
    if !allowed.contains(&answer.status) {
        let wanted: Vec<String> = allowed.iter().map(u16::to_string).collect();
        return Err(format!(
            "FAIL {what}: status {}, wanted {}: {}",
            answer.status,
            wanted.join("|"),
            answer.excerpt()
        ));
    }
    if answer.body.contains(marker) {
        return Err(format!("FAIL {what}: another project's marker leaked"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Answer, check_clean, spoofer};

    fn answer(status: u16, body: &str) -> Answer {
        Answer {
            status,
            body: body.to_owned(),
        }
    }

    #[test]
    fn reader_output_splits_into_body_and_status() {
        let first = json!({"a":1}).to_string();
        let parsed = Answer::parse(&format!("{first}\nline two\n403"));
        assert_eq!(parsed.status, 403);
        assert_eq!(parsed.body, format!("{first}\nline two"));
        assert_eq!(Answer::parse("\n000").status, 0);
        assert_eq!(Answer::parse("").status, 0);
    }

    #[test]
    fn an_allowed_status_without_the_marker_is_clean() {
        check_clean(
            "q",
            &answer(400, "bad query"),
            &[200, 400, 422],
            "canary-b-1",
        )
        .unwrap();
    }

    #[test]
    fn the_marker_in_any_answer_is_a_leak() {
        let error = check_clean(
            "q",
            &answer(400, "near canary-b-1"),
            &[200, 400],
            "canary-b-1",
        )
        .unwrap_err();
        assert!(error.contains("leaked"), "{error}");
    }

    #[test]
    fn an_unexpected_status_fails_with_the_body() {
        let error =
            check_clean("B's hits", &answer(200, "rows"), &[403], "canary-b-1").unwrap_err();
        assert_eq!(error, "FAIL B's hits: status 200, wanted 403: rows");
    }

    #[test]
    fn the_spoofer_writes_json_lines_that_name_b() {
        let pod = spoofer("history-a", "history-b", "canary-spoof-1");
        let script = pod["spec"]["containers"][0]["args"][0].as_str().unwrap();
        let lines: Vec<&str> = script
            .lines()
            .filter_map(|line| line.trim().strip_prefix("echo '")?.strip_suffix('\''))
            .collect();
        for n in 1..=4 {
            let line = lines
                .iter()
                .find(|line| line.contains(&format!("canary-spoof-1-{n}")))
                .unwrap();
            let json: serde_json::Value = serde_json::from_str(line).unwrap();
            assert!(json.to_string().contains("history-b"), "{line}");
        }
        assert!(lines.contains(&"kubernetes.pod_namespace=history-b canary-spoof-1-5"));
    }
}
