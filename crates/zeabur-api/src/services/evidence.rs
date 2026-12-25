//! Everything about one service that someone helping with it would ask for, as Markdown to copy.
//!
//! One text for an issue or a message: its problems, the way to it hop by hop, its recent events,
//! the end of the log of each container's previous run, and its objects.
//!
//! # What it never holds
//!
//! - A Secret: neither its values nor the object (a Secret's values never reach Zeabur's reads
//!   except through `reveal`).
//! - A variable's value: every `env[].value` in the objects shows `(hidden)`, so a password typed
//!   into a literal variable is not pasted along; names and where each value comes from stay. A
//!   variable read from a Secret has no value in the object to begin with.
//! - The `kubectl.kubernetes.io/last-applied-configuration` annotation, `managedFields` and
//!   `status`, as the YAML view leaves them out (`zeabur_graph::manifest`).
//!
//! Logs are included as the containers wrote them: a program that prints a secret prints it here
//! too. They are bounded: the last 50 lines of each container that restarted, in at most three
//! pods, each line cut to 500 characters.
//!
//! Sentences are their keys with their values, as the API gives them (`diagnosis.crashLoop.cause.
//! exitCode`, `exitCode=1`): the text reads the same whoever's language made it.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_graph::Workload;
use zeabur_graph::manifest::{HIDDEN, to_yaml};
use zeabur_kube::k8s_openapi::Metadata;
use zeabur_kube::k8s_openapi::api::core::v1::{EnvVar, PodSpec};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, LogOptions};
use zeabur_model::{Evidence, Message, ObjectReference, Service, WorkloadKind, id};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::{ProjectRead, not_found};
use crate::services::failure::{self, ServiceFailure};
use crate::services::trace::{ServiceTrace, of_service};

const LOG_LINES: i64 = 50;
const LOG_PODS: usize = 3;
const LINE_CHARS: usize = 500;
const EVENTS: usize = 20;

/// The Markdown text, line by line.
#[derive(Debug, Default)]
struct Doc(String);

impl Doc {
    fn line(&mut self, text: impl AsRef<str>) {
        self.0.push_str(text.as_ref());
        self.0.push('\n');
    }

    fn push_str(&mut self, text: &str) {
        self.0.push_str(text);
    }
}

/// A service's evidence, as Markdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceBundle {
    /// `projects/<project>/services/<kind>/<name>/evidence`.
    pub id: String,
    /// When it was read.
    pub generated_at: Timestamp,
    /// The text to copy.
    pub markdown: String,
    /// What could not be read; the text names it too.
    pub errors: Vec<Status>,
}

fn word<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn sentence(message: &Message) -> String {
    let params: Vec<String> = message
        .params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if params.is_empty() {
        format!("`{}`", message.key)
    } else {
        format!("`{}` ({})", message.key, params.join(", "))
    }
}

fn origin(origin: &ObjectReference) -> String {
    let path = origin
        .field_path
        .as_ref()
        .map_or_else(String::new, |path| format!(" `{path}`"));
    format!("{}/{}{path}", origin.kind, origin.name)
}

fn evidence_line(evidence: &Evidence) -> String {
    let value = evidence
        .value
        .as_ref()
        .map_or_else(String::new, |value| format!(" = `{value}`"));
    format!("{}{value}", origin(&evidence.object))
}

/// A code fence longer than any run of backticks in `text`.
fn fenced(text: &str, language: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{language}\n{}\n{fence}\n", text.trim_end())
}

/// `env` with every literal `value` hidden; a variable read from elsewhere has none.
fn hide_env(env: Option<&mut Vec<EnvVar>>) {
    for variable in env.into_iter().flatten() {
        if variable.value.is_some() {
            variable.value = Some(HIDDEN.to_owned());
        }
    }
}

/// `spec` with every `env[].value` hidden, in every container list.
fn hide_values(spec: Option<&mut PodSpec>) {
    let Some(spec) = spec else {
        return;
    };
    for container in &mut spec.containers {
        hide_env(container.env.as_mut());
    }
    for container in spec.init_containers.iter_mut().flatten() {
        hide_env(container.env.as_mut());
    }
    for container in spec.ephemeral_containers.iter_mut().flatten() {
        hide_env(container.env.as_mut());
    }
}

/// The heading and the YAML of `object`.
///
/// The YAML view is a raw wire format and an edge: `to_yaml` takes the object as JSON.
fn section<K: Metadata<Ty = ObjectMeta> + Serialize>(out: &mut Doc, object: &K) {
    let name = object.metadata().name.as_deref().unwrap_or_default();
    let yaml = serde_json::to_value(object)
        .ok()
        .and_then(|value| to_yaml(&value).ok())
        .unwrap_or_default();
    out.line(format!("\n### {} `{name}`\n", K::KIND));
    out.push_str(&fenced(&yaml, "yaml"));
}

/// `none`, for a list with nothing in it, or which of the `resources` it is made of could not be
/// read.
fn nothing(out: &mut Doc, errors: &[Status], resources: &[&str], none: &str) {
    let unread: Vec<String> = errors
        .iter()
        .filter_map(|error| error.details.as_ref())
        .filter(|details| resources.contains(&details.kind.as_str()))
        .map(|details| format!("`{}`", details.kind))
        .collect();
    if unread.is_empty() {
        out.line(none);
    } else {
        out.line(format!("Not known: could not read {}.", unread.join(", ")));
    }
}

fn problems(out: &mut Doc, service: &Service, errors: &[Status]) {
    out.push_str("\n## Problems\n\n");
    if service.diagnoses.is_empty() {
        nothing(out, errors, &["pods", "events"], "None found.");
    }
    for d in &service.diagnoses {
        out.line(format!(
            "- **{}**{}{}: where the cause lies: {}{}; who can fix it: {}",
            word(&d.kind),
            if d.container.is_empty() {
                String::new()
            } else {
                format!(" in container `{}`", d.container)
            },
            if d.pods.is_empty() {
                String::new()
            } else {
                format!(" (pods {})", d.pods.join(", "))
            },
            word(&d.fault.layer),
            d.fault
                .component
                .as_ref()
                .map_or_else(String::new, |c| format!(" ({c})")),
            word(&d.fault.fixer),
        ));
        out.line(format!("  - cause: {}", sentence(&d.cause)));
        out.line(format!("  - why: {}", sentence(&d.why)));
        out.line(format!("  - fix: {}", sentence(&d.fix)));
        if let Some(problem) = &d.caused_by {
            out.line(format!("  - caused by `{problem}`"));
        }
        for e in &d.evidence {
            out.line(format!("  - evidence: {}", evidence_line(e)));
        }
    }
}

/// What is known of a failure whose cause is not.
fn before(out: &mut Doc, service: &Service, failure: &ServiceFailure) {
    out.push_str("\n## Before it failed\n\n");
    if let Some(since) = failure.since {
        out.line(format!("The first failure on record: {since}."));
    }
    if failure.changes.is_empty() {
        let mut sources = vec!["replicasets", "controllerrevisions"];
        for (kind, _) in failure::read_by(service) {
            sources.push(if kind == "Secret" {
                "secrets"
            } else {
                "configmaps"
            });
        }
        nothing(out, &failure.errors, &sources, "No change is on record.");
    }
    for change in &failure.changes {
        let changed: Vec<String> = change.changed.iter().map(sentence).collect();
        let images: Vec<String> = change
            .images
            .iter()
            .map(|image| format!(", `{}` to `{}`", image.before, image.after))
            .collect();
        out.line(format!(
            "- {} {}{}{}",
            change.at,
            changed.join(", "),
            images.concat(),
            change
                .writer
                .as_ref()
                .map_or_else(String::new, |w| format!(", by {}", w.manager)),
        ));
    }
    out.push_str("\nWhat was looked at:\n\n");
    for check in &failure.checks {
        out.line(format!(
            "- {}: {}",
            word(&check.outcome),
            sentence(&check.message)
        ));
    }
}

fn routes(out: &mut Doc, trace: &ServiceTrace) {
    out.push_str("\n## The way to it\n");
    if trace.routes.is_empty() {
        out.push_str("\n");
        let sources = ["services", "ingresses", "httproutes"];
        nothing(
            out,
            &trace.errors,
            &sources,
            "No domain or private address.",
        );
    }
    for route in &trace.routes {
        out.line(format!("\n### {} `{}` via {}: {}\n\n| Hop | Status | Expected | Saw | What was seen |\n|---|---|---|---|---|",
            word(&route.trace.kind),
            route.trace.address,
            origin(&route.trace.via),
            word(&route.trace.status),
        ));
        for hop in &route.trace.hops {
            let cell = |s: Option<&String>| s.map_or_else(String::new, |s| s.replace('|', "\\|"));
            out.line(format!(
                "| {} | {} | {} | {} | {} |",
                word(&hop.step),
                word(&hop.status),
                cell(hop.expected.as_ref()),
                cell(hop.saw.as_ref()),
                sentence(&hop.message).replace('|', "\\|"),
            ));
        }
    }
}

fn events(out: &mut Doc, read: &ProjectRead, service: &Service) {
    let pods: Vec<&str> = service.pods.iter().map(|p| p.name.as_str()).collect();
    let mut mine: Vec<&zeabur_gaps::Event> = read
        .events
        .iter()
        .filter(|e| {
            e.regarding.as_ref().is_some_and(|r| {
                (r.kind == "Pod" && pods.contains(&r.name.as_str()))
                    || (r.name == service.workload.name
                        && WorkloadKind::parse(&r.kind).is_some_and(|k| k == service.workload.kind))
            })
        })
        .collect();
    mine.sort_by_key(|e| std::cmp::Reverse(e.last_seen));
    out.push_str("\n## Recent events\n\n");
    if mine.is_empty() {
        let none = "None kept (events last about an hour).";
        nothing(out, &read.document.errors, &["events"], none);
    }
    for e in mine.into_iter().take(EVENTS) {
        out.line(format!(
            "- {} {} {} on {} ×{}: {}",
            e.last_seen.map_or_else(String::new, |t| t.to_string()),
            e.kind,
            e.reason,
            e.regarding.as_ref().map_or_else(String::new, origin),
            e.count,
            e.note.replace('\n', " "),
        ));
    }
}

async fn logs(out: &mut Doc, cluster: &dyn Cluster, read: &ProjectRead, service: &Service) {
    let project = &read.document.project.namespace;
    out.push_str("\n## Previous run logs\n");
    let restarted: Vec<(&str, &str)> = service
        .pods
        .iter()
        .flat_map(|pod| {
            pod.container_statuses
                .iter()
                .filter(|c| c.restarts > 0)
                .map(move |c| (pod.name.as_str(), c.name.as_str()))
        })
        .collect();
    let mut pods_seen: Vec<&str> = Vec::new();
    let mut any = false;
    for (pod, container) in restarted {
        if !pods_seen.contains(&pod) {
            if pods_seen.len() == LOG_PODS {
                continue;
            }
            pods_seen.push(pod);
        }
        any = true;
        let options = LogOptions {
            container: Some(container.to_owned()),
            tail_lines: Some(LOG_LINES),
            previous: true,
            ..LogOptions::default()
        };
        out.line(format!(
            "\n### `{pod}` / `{container}`, the last {LOG_LINES} lines\n"
        ));
        match cluster.pod_logs(project, pod, &options).await {
            Ok(text) => {
                let cut: Vec<String> = text
                    .lines()
                    .map(|l| l.chars().take(LINE_CHARS).collect())
                    .collect();
                out.push_str(&fenced(&cut.join("\n"), "text"));
            }
            Err(error) => {
                out.line(format!("Not read: {error}"));
            }
        }
    }
    if !any {
        out.push_str("\n");
        nothing(
            out,
            &read.document.errors,
            &["pods"],
            "No container restarted.",
        );
    }
}

fn objects(out: &mut Doc, read: &ProjectRead, service: &Service) {
    out.push_str("\n## Objects\n\nVariable values show `(hidden)`; Secrets are not included.\n");
    for workload in zeabur_graph::workloads(&read.snapshot)
        .into_iter()
        .filter(|w| w.kind() == service.workload.kind && w.name() == service.workload.name)
    {
        match workload {
            Workload::Deployment(o) => {
                let mut o = o.clone();
                hide_values(o.spec.as_mut().and_then(|s| s.template.spec.as_mut()));
                section(out, &o);
            }
            Workload::StatefulSet(o) => {
                let mut o = o.clone();
                hide_values(o.spec.as_mut().and_then(|s| s.template.spec.as_mut()));
                section(out, &o);
            }
            Workload::DaemonSet(o) => {
                let mut o = o.clone();
                hide_values(o.spec.as_mut().and_then(|s| s.template.spec.as_mut()));
                section(out, &o);
            }
            Workload::Job(o) => {
                let mut o = o.clone();
                hide_values(o.spec.as_mut().and_then(|s| s.template.spec.as_mut()));
                section(out, &o);
            }
            Workload::CronJob(o) => {
                let mut o = o.clone();
                hide_values(
                    o.spec
                        .as_mut()
                        .and_then(|s| s.job_template.spec.as_mut())
                        .and_then(|s| s.template.spec.as_mut()),
                );
                section(out, &o);
            }
        }
    }
    for endpoint in read.snapshot.services.iter().filter(|s| {
        s.metadata
            .name
            .as_ref()
            .is_some_and(|n| service.endpoint_names.contains(n))
    }) {
        section(out, endpoint);
    }
}

/// The evidence bundle of `service`.
pub(crate) async fn bundle(
    cluster: &dyn Cluster,
    read: &ProjectRead,
    service: &Service,
    trace: &ServiceTrace,
    failure: Option<&ServiceFailure>,
    errors: &[Status],
    generated_at: Timestamp,
) -> String {
    let project = &read.document.project.namespace;
    let mut out = Doc(format!(
        "# {} `{}` in project `{}`\n\nRead {generated_at} by Zeabur {}. Status: {}{}.\n",
        word(&service.workload.kind),
        service.workload.name,
        project,
        env!("CARGO_PKG_VERSION"),
        word(&service.status.word),
        service
            .workload
            .replicas
            .as_ref()
            .map_or_else(String::new, |r| format!(
                ", {} of {} ready",
                r.ready, r.desired
            )),
    ));
    problems(&mut out, service, &read.document.errors);
    if let Some(failure) = failure {
        before(&mut out, service, failure);
    }
    routes(&mut out, trace);
    events(&mut out, read, service);
    logs(&mut out, cluster, read, service).await;
    objects(&mut out, read, service);
    if !errors.is_empty() {
        out.push_str("\n## Not read\n\n");
        for error in errors {
            out.line(format!("- `{}`: {}", error.resource(), error.message));
        }
    }
    out.0
}

/// Everything about one service someone helping would ask for, as Markdown to copy: its
/// problems, the way to it hop by hop, recent events, the end of each restarted container's
/// previous log, and its objects with variable values hidden. Never a Secret.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/evidence", tag = "services",
    operation_id = "getServiceEvidence",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset, daemonset, job or cronjob; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = EvidenceBundle), Problems<404>))]
pub(crate) async fn evidence(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<EvidenceBundle>, ApiError> {
    let Some(workload_kind) = WorkloadKind::parse(&kind) else {
        return Err(not_found(&project, &kind, &name));
    };
    let cluster = cluster.as_ref();
    let read = crate::projects::read(cluster, &project, (state.clock)()).await?;
    let service = read
        .document
        .project
        .services
        .iter()
        .find(|s| s.workload.kind == workload_kind && s.workload.name == name)
        .ok_or_else(|| not_found(&project, workload_kind.as_str(), &name))?;
    let trace = of_service(&state, cluster, &read, service).await?;
    let generated_at = crate::sealing::whole_second((state.clock)())?;
    let failure = if service.diagnoses.iter().any(|d| d.cause_unknown) {
        Some(failure::of_service(cluster, &read, service).await?)
    } else {
        None
    };
    let mut errors = trace.errors.clone();
    for error in failure.iter().flat_map(|failure| &failure.errors) {
        if !errors.contains(error) {
            errors.push(error.clone());
        }
    }
    let markdown = bundle(
        cluster,
        &read,
        service,
        &trace,
        failure.as_ref(),
        &errors,
        generated_at,
    )
    .await;
    crate::used::tell(&state, zeabur_telemetry::Feature::TraceViewed);
    Ok(Json(EvidenceBundle {
        id: format!("{}/evidence", id::service(&project, workload_kind, &name)),
        generated_at,
        markdown,
        errors,
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_fence_outgrows_the_backticks_inside() {
        assert_eq!(fenced("a", "text"), "```text\na\n```\n");
        assert_eq!(fenced("```\nx", ""), "````\n```\nx\n````\n");
    }

    #[test]
    fn every_literal_variable_value_is_hidden() {
        let mut spec: PodSpec = serde_json::from_value(json!({
            "containers": [{"name": "app", "env": [
                {"name": "PASSWORD", "value": "hunter2"},
                {"name": "TOKEN", "valueFrom": {"secretKeyRef": {"name": "s", "key": "t"}}}]}],
            "initContainers": [{"name": "init", "env": [{"name": "A", "value": "b"}]}],
            "ephemeralContainers": [{"name": "debug", "env": [{"name": "C", "value": "d"}]}]}))
        .unwrap();
        hide_values(Some(&mut spec));
        let hidden = serde_json::to_string(&spec).unwrap();
        assert!(!hidden.contains("hunter2"));
        assert!(!hidden.contains("\"b\""));
        assert!(!hidden.contains("\"d\""));
        assert!(hidden.contains("secretKeyRef"));
    }
}
