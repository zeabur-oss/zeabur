//! What there is to say about a service that fails while nothing the cluster records tells why:
//! since when, what changed before, and what was looked at.
//!
//! # Since when
//!
//! The kubelet keeps one termination for each container, and events last an hour unless they
//! repeat, so the first failure can be older than what is still known. `since` is the earliest
//! failure on record of the replicas that fail now.
//!
//! # What changed before
//!
//! A change is never called the cause. The newest one came just before when it is at most
//! `CLOSE` older than `since`, and nothing suggests that the replicas already failed when it was
//! made: either `since` is their first failure, or they are younger than the change.

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_gaps::Event;
use zeabur_graph::Snapshot;
use zeabur_kube::k8s_openapi::api::core::v1::{Node, Pod};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_kube::{Cluster, ClusterExt as _, LogOptions};
use zeabur_model::{
    ContainerStatusSummary, ContainerTermination, Message, ObjectReference, PodSummary, Service,
    SourceKind, WorkloadKind, WorkloadSummary, id,
};
use zeabur_plan::PlanRequest;
use zeabur_timeline::{ImageChange, Sources, TimelineEntry, Writer, of_workload};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::{ProjectRead, not_found};
use crate::timeline::history;

/// How long before a failure a change still came just before.
const CLOSE: SignedDuration = SignedDuration::from_hours(1);

/// How many changes are listed.
const CHANGES: usize = 5;

/// A change made before a service began to fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangeBefore {
    /// When.
    pub at: Timestamp,
    /// What changed, one short sentence for each part, as the timeline says it.
    pub changed: Vec<Message>,
    /// The images it replaced.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageChange>,
    /// Who wrote, when it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer: Option<Writer>,
    /// The ConfigMap or Secret written, for a change that is not of the service itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectReference>,
}

/// Whether a change came shortly before the failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum JustBefore {
    /// The newest of the changes did. It is not known to be the cause.
    Changed,
    /// The cluster has none on record for the hour before.
    Nothing,
    /// It is not known when the failure began, or not all changes could be read.
    Unclear,
}

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CheckOutcome {
    /// It is in order.
    Fine,
    /// Something to know, which does not tell the cause.
    Note,
    /// It could not be looked at.
    NotRead,
}

/// One thing that was looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    /// What was found.
    pub outcome: CheckOutcome,
    /// In one sentence: `failure.check.<logs|config|memory|node>.<…>`.
    pub message: Message,
}

impl Check {
    fn new(outcome: CheckOutcome, key: &str) -> Self {
        Self {
            outcome,
            message: Message::new(&format!("failure.check.{key}")),
        }
    }

    fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.message = self.message.with(name, value);
        self
    }
}

/// What is known of a failure whose cause is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceFailure {
    /// `projects/<project>/services/<kind>/<name>/failure`.
    pub id: String,
    /// The earliest failure on record of the replicas that fail now. Absent when none fails, or
    /// the cluster holds no time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    /// Whether a change came shortly before `since`.
    pub just_before: JustBefore,
    /// What people and tools changed up to `since`, newest first, at most five.
    pub changes: Vec<ChangeBefore>,
    /// The changes that undo the one that came just before, to send to `plan`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback: Option<PlanRequest>,
    /// What was looked at.
    pub checks: Vec<Check>,
    /// Reads the person was refused.
    pub errors: Vec<Status>,
}

/// The replicas that fail: those the first diagnosis names, else those that are not ready.
fn failing(service: &Service) -> Vec<&PodSummary> {
    let named = service.diagnoses.first().map(|d| d.pods.as_slice());
    service
        .pods
        .iter()
        .filter(|pod| !pod.terminating)
        .filter(|pod| match named {
            Some(replicas) if !replicas.is_empty() => replicas.contains(&pod.name),
            _ => !pod.ready,
        })
        .collect()
}

/// The last run of `status` that ended.
fn stopped(status: &ContainerStatusSummary) -> Option<&ContainerTermination> {
    status
        .terminated
        .as_ref()
        .or(status.last_termination.as_ref())
}

/// The earliest failure on record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Since {
    at: Timestamp,
    /// Nothing failed before it: an event says when it first happened, or it is the first stop.
    first: bool,
}

/// Since when `pod` fails. A container that keeps restarting fails also while it is ready.
fn failing_since(
    pod: &PodSummary,
    snapshot: &Snapshot,
    events: &[Event],
    now: Timestamp,
) -> Option<Since> {
    let failing: Vec<_> = pod
        .container_statuses
        .iter()
        .filter(|status| !status.ready || zeabur_graph::crash_looping(status, Some(now)))
        .collect();
    let stop = failing
        .iter()
        .filter_map(|status| {
            let ends = [&status.last_termination, &status.terminated];
            let at = ends.into_iter().flatten().find_map(|t| t.finished_at)?;
            Some((at, status.restarts))
        })
        .min_by_key(|(at, _)| *at);
    let Some((at, restarts)) = stop else {
        // It never stopped, so its `Ready` condition changed when it failed, or never did.
        let at = snapshot
            .pods
            .iter()
            .find(|p| p.metadata.name.as_deref() == Some(pod.name.as_str()))
            .and_then(not_ready_since)
            .or(pod.created_at)?;
        return Some(Since { at, first: true });
    };
    let warned = events
        .iter()
        .filter(|event| event.kind == "Warning")
        .filter(|event| {
            event
                .regarding
                .as_ref()
                .is_some_and(|r| r.kind == "Pod" && r.name == pod.name)
        })
        // The container ran, so a warning about the pod's start is over, and one about a container
        // that works says nothing of this failure.
        .filter(|event| {
            event
                .container()
                .is_some_and(|name| failing.iter().any(|status| status.name == name))
        })
        .filter_map(|event| event.first_seen)
        // An earlier Pod of a StatefulSet had the same name.
        .filter(|seen| pod.created_at.is_none_or(|created| *seen >= created))
        .min();
    Some(Since {
        at: warned.map_or(at, |warned| warned.min(at)),
        first: warned.is_some() || restarts <= 1,
    })
}

/// When `pod` stopped being ready.
fn not_ready_since(pod: &Pod) -> Option<Timestamp> {
    pod.status
        .as_ref()?
        .conditions
        .iter()
        .flatten()
        .find(|condition| condition.type_ == "Ready" && condition.status != "True")?
        .last_transition_time
        .as_ref()
        .map(|t| t.0)
}

/// Whether a change made at `at` came shortly before the failure; see the module's notes.
fn is_close(at: Timestamp, since: Since, oldest_replica: Option<Timestamp>) -> bool {
    since.at.duration_since(at) <= CLOSE
        && (since.first || oldest_replica.is_some_and(|made| at <= made))
}

/// The ConfigMaps and Secrets the containers of `service` read.
fn read_by(service: &Service) -> Vec<(&'static str, &str)> {
    let mut names: Vec<(&'static str, &str)> = service
        .containers
        .iter()
        .flat_map(|container| {
            let variables = container
                .env
                .iter()
                .map(|variable| &variable.source)
                .chain(container.imported_env.iter().map(|import| &import.source))
                .filter_map(|source| {
                    let kind = match source.kind {
                        SourceKind::ConfigMap => "ConfigMap",
                        SourceKind::Secret => "Secret",
                        SourceKind::Literal
                        | SourceKind::PodField
                        | SourceKind::ResourceField
                        | SourceKind::File => return None,
                    };
                    Some((kind, source.name.as_deref()?))
                });
            let mounted = container
                .mounts
                .iter()
                .flat_map(|mount| mount.object.iter().chain(&mount.sources))
                .filter_map(|object| match object.kind.as_str() {
                    "ConfigMap" => Some(("ConfigMap", object.name.as_str())),
                    "Secret" => Some(("Secret", object.name.as_str())),
                    _ => None,
                });
            variables.chain(mounted)
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The last write to the ConfigMap or Secret `meta` is of.
fn written(kind: &str, meta: &ObjectMeta) -> Option<ChangeBefore> {
    let entry = meta
        .managed_fields
        .iter()
        .flatten()
        .filter(|entry| entry.time.is_some())
        .max_by_key(|entry| entry.time.as_ref().map(|t| t.0))?;
    let name = meta.name.as_deref()?;
    Some(ChangeBefore {
        at: entry.time.as_ref()?.0,
        changed: vec![
            Message::new(if kind == "Secret" {
                "timeline.changed.secret"
            } else {
                "timeline.changed.configMap"
            })
            .with("name", name),
        ],
        images: Vec::new(),
        writer: Writer::of(entry),
        object: Some(ObjectReference::object(kind, name)),
    })
}

/// The last write to each ConfigMap and Secret of `names`. `None` for one whose last write is not
/// known: it is gone, or the person may not list its kind.
fn last_writes(names: &[(&str, &str)], snapshot: &Snapshot) -> Vec<Option<ChangeBefore>> {
    names
        .iter()
        .map(|&(kind, name)| {
            let wanted = |meta: &&ObjectMeta| meta.name.as_deref() == Some(name);
            let meta = if kind == "Secret" {
                snapshot.secrets.iter().map(|s| &s.metadata).find(wanted)
            } else {
                snapshot
                    .config_maps
                    .iter()
                    .map(|c| &c.metadata)
                    .find(wanted)
            };
            written(kind, meta?)
        })
        .collect()
}

/// The changes up to `since`, newest first, whether the first of them is close, and what undoes
/// it. `complete` says that every change was read.
fn before(
    entries: Vec<TimelineEntry>,
    configuration: Vec<ChangeBefore>,
    since: Option<Since>,
    oldest_replica: Option<Timestamp>,
    complete: bool,
) -> (Vec<ChangeBefore>, JustBefore, Option<PlanRequest>) {
    let mut changes: Vec<(ChangeBefore, Option<PlanRequest>)> = entries
        .into_iter()
        .filter(TimelineEntry::is_change)
        .map(|entry| {
            let change = ChangeBefore {
                at: entry.at,
                changed: entry.changed,
                images: entry.images,
                writer: entry.writer,
                object: None,
            };
            (change, entry.revert)
        })
        .chain(configuration.into_iter().map(|change| (change, None)))
        .collect();
    let all = changes.len();
    changes.retain(|(change, _)| since.is_none_or(|since| change.at <= since.at));
    // An object keeps only the last write of each writer, so one after the failure may hide those
    // before it.
    let complete = complete && changes.len() == all;
    changes.sort_by_key(|(change, _)| std::cmp::Reverse(change.at));
    let newest = changes.first().map(|(change, _)| change.at);
    let just_before = match (since, newest) {
        (Some(since), Some(at)) if is_close(at, since, oldest_replica) => JustBefore::Changed,
        (Some(since), at)
            if complete
                && since.first
                && at.is_none_or(|at| since.at.duration_since(at) > CLOSE) =>
        {
            JustBefore::Nothing
        }
        _ => JustBefore::Unclear,
    };
    let rollback = changes
        .first_mut()
        .filter(|_| just_before == JustBefore::Changed)
        .and_then(|(_, revert)| revert.take());
    changes.truncate(CHANGES);
    (
        changes.into_iter().map(|(change, _)| change).collect(),
        just_before,
        rollback,
    )
}

/// The last line the failing container wrote, looked for in the run that ended.
async fn logs(
    cluster: &dyn Cluster,
    project: &str,
    pod: &PodSummary,
    status: &ContainerStatusSummary,
) -> Check {
    let options = LogOptions {
        container: Some(status.name.clone()),
        tail_lines: Some(1),
        previous: status.terminated.is_none() && status.last_termination.is_some(),
        ..LogOptions::default()
    };
    let check = match cluster.pod_logs(project, &pod.name, &options).await {
        Ok(text) if text.trim().is_empty() => Check::new(CheckOutcome::Note, "logs.empty"),
        Ok(_) => Check::new(CheckOutcome::Note, "logs.written"),
        Err(_) => Check::new(CheckOutcome::NotRead, "logs.notRead"),
    };
    match stopped(status) {
        Some(end) => check.with("exitCode", end.exit_code.to_string()),
        None => check,
    }
}

/// Whether memory stopped the container.
fn memory(service: &Service, status: &ContainerStatusSummary) -> Option<Check> {
    let end = stopped(status)?;
    if end.reason.as_deref() == Some("OOMKilled") {
        return None;
    }
    let limit = service
        .containers
        .iter()
        .find(|container| container.name == status.name)
        .and_then(|container| container.resources.as_ref())
        .and_then(|resources| resources.limits.get("memory"));
    let check = Check::new(CheckOutcome::Fine, "memory.fine");
    Some(match limit {
        Some(limit) => check.with("limit", limit),
        None => check,
    })
}

/// The conditions a server reports when it is short of something.
const PRESSURES: [&str; 4] = [
    "MemoryPressure",
    "DiskPressure",
    "PIDPressure",
    "NetworkUnavailable",
];

/// How the server `name` is.
fn server(nodes: Option<&[Node]>, name: &str) -> Check {
    let conditions = nodes
        .into_iter()
        .flatten()
        .find(|node| node.metadata.name.as_deref() == Some(name))
        .and_then(|node| node.status.as_ref()?.conditions.as_ref());
    let Some(conditions) = conditions else {
        return Check::new(CheckOutcome::NotRead, "node.notRead").with("node", name);
    };
    let is = |type_: &str| {
        conditions
            .iter()
            .any(|c| c.type_ == type_ && c.status == "True")
    };
    if is("Ready") && !PRESSURES.into_iter().any(is) {
        Check::new(CheckOutcome::Fine, "node.fine").with("node", name)
    } else {
        Check::new(CheckOutcome::Note, "node.trouble").with("node", name)
    }
}

/// What was looked at for the first replica that fails.
async fn checks(
    cluster: &dyn Cluster,
    project: &str,
    service: &Service,
    pod: &PodSummary,
) -> Vec<Check> {
    let named = service.diagnoses.first().map(|d| d.container.as_str());
    let status = pod
        .container_statuses
        .iter()
        .find(|status| named == Some(status.name.as_str()))
        .or_else(|| pod.container_statuses.iter().find(|status| !status.ready));
    let mut checks = Vec::new();
    if let Some(status) = status {
        let ran = status.started_at.is_some() || stopped(status).is_some();
        if ran {
            checks.push(logs(cluster, project, pod, status).await);
            // The kubelet starts a container only with its image and all it reads.
            checks.push(Check::new(CheckOutcome::Fine, "config.fine"));
        }
        checks.extend(memory(service, status));
    }
    if let Some(node) = &pod.node {
        let nodes = cluster.list::<Node>(None).await.ok();
        checks.push(server(nodes.as_deref(), node));
    }
    checks
}

/// What is known of the failure of `service`, a service of the project `read`.
pub(crate) async fn of_service(
    cluster: &dyn Cluster,
    read: &ProjectRead,
    service: &Service,
) -> Result<ServiceFailure, ApiError> {
    let project = &read.document.project.namespace;
    let WorkloadSummary { kind, name, .. } = &service.workload;
    let workload = zeabur_graph::workloads(&read.snapshot)
        .into_iter()
        .find(|w| w.kind() == *kind && w.name() == name)
        .ok_or_else(|| not_found(project, kind.as_str(), name))?;
    let mut errors = read.document.errors.clone();
    let refused = errors.len();
    let history = history(cluster, project, &mut errors).await?;
    let sources = Sources {
        snapshot: &read.snapshot,
        events: &read.events,
        history: &history,
    };
    let entries = of_workload(&sources, workload, &mut errors)?;
    let configuration = last_writes(&read_by(service), &read.snapshot);
    let complete = errors.len() == refused && configuration.iter().all(Option::is_some);
    let pods = failing(service);
    let now = Timestamp::now();
    let since = pods
        .iter()
        .filter_map(|pod| failing_since(pod, &read.snapshot, &read.events, now))
        .min_by_key(|since| since.at);
    let (changes, just_before, rollback) = before(
        entries,
        configuration.into_iter().flatten().collect(),
        since,
        pods.iter().filter_map(|pod| pod.created_at).min(),
        complete,
    );
    let checks = match pods.first() {
        Some(pod) => checks(cluster, project, service, pod).await,
        None => Vec::new(),
    };
    Ok(ServiceFailure {
        id: format!("{}/failure", id::service(project, *kind, name)),
        since: since.map(|since| since.at),
        just_before,
        changes,
        rollback,
        checks,
        errors,
    })
}

/// What is known of a failure whose cause is not: since when the service fails, what changed
/// before, and what was looked at. For a service with a diagnosis whose `causeUnknown` is set.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/failure", tag = "services",
    operation_id = "getServiceFailure",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset, daemonset, job or cronjob; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = ServiceFailure), Problems<404>))]
pub(crate) async fn failure(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<ServiceFailure>, ApiError> {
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
    Ok(Json(of_service(cluster, &read, service).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: i64) -> Timestamp {
        "2026-10-26T08:00:00Z".parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minute)
    }

    fn config(minute: i64) -> ChangeBefore {
        ChangeBefore {
            at: at(minute),
            changed: vec![Message::new("timeline.changed.configMap")],
            images: Vec::new(),
            writer: None,
            object: None,
        }
    }

    /// What is said of changes at `minutes` for a failure on record at minute 120.
    fn said(minutes: &[i64], first: bool, oldest_replica: i64, complete: bool) -> JustBefore {
        let since = Since { at: at(120), first };
        let changes = minutes.iter().copied().map(config).collect();
        before(
            Vec::new(),
            changes,
            Some(since),
            Some(at(oldest_replica)),
            complete,
        )
        .1
    }

    #[test]
    fn a_change_came_just_before_only_when_the_failure_is_known_to_follow_it() {
        assert_eq!(said(&[119], true, 0, true), JustBefore::Changed);
        assert_eq!(said(&[60], true, 0, true), JustBefore::Changed);
        assert_eq!(said(&[59], true, 0, true), JustBefore::Nothing);
        // Earlier failures are no longer on record: only a replica made after the change tells.
        assert_eq!(said(&[119], false, 119, true), JustBefore::Changed);
        assert_eq!(said(&[119], false, 0, true), JustBefore::Unclear);
        assert_eq!(said(&[], false, 0, true), JustBefore::Unclear);
    }

    #[test]
    fn nothing_changed_is_said_only_when_every_change_was_read() {
        assert_eq!(said(&[], true, 0, true), JustBefore::Nothing);
        assert_eq!(said(&[], true, 0, false), JustBefore::Unclear);
    }

    #[test]
    fn the_last_write_of_an_object_that_was_not_read_is_not_known() {
        let read = serde_json::from_value(serde_json::json!({"metadata": {"name": "settings",
            "managedFields": [{"manager": "kubectl", "operation": "Update",
                               "time": "2026-10-26T08:00:00Z"}]}}))
        .unwrap();
        let snapshot = Snapshot {
            config_maps: vec![read],
            ..Snapshot::default()
        };
        let writes = last_writes(&[("ConfigMap", "settings"), ("Secret", "token")], &snapshot);
        let times: Vec<_> = writes.iter().map(|w| w.as_ref().map(|w| w.at)).collect();
        assert_eq!(times, [Some(at(0)), None]);
    }

    #[test]
    fn a_write_after_the_failure_hides_the_ones_before_it() {
        assert_eq!(said(&[121], true, 0, true), JustBefore::Unclear);
    }

    #[test]
    fn a_container_that_keeps_stopping_counts_also_while_it_is_ready() {
        let pod = zeabur_graph::pod_summary(
            "shop",
            &serde_json::from_value(serde_json::json!({
                "metadata": {"name": "web-1", "creationTimestamp": at(0)},
                "status": {"containerStatuses": [{
                    "name": "web", "image": "web", "imageID": "", "ready": true,
                    "restartCount": 4,
                    "state": {"running": {"startedAt": at(121)}},
                    "lastState": {"terminated": {"exitCode": 1, "startedAt": at(119),
                                                 "finishedAt": at(120)}}
                }]}
            }))
            .unwrap(),
            None,
        );
        let since = failing_since(&pod, &Snapshot::default(), &[], at(122));
        assert_eq!(
            since,
            Some(Since {
                at: at(120),
                first: false
            })
        );
    }

    #[test]
    fn a_server_that_was_not_read_is_not_called_fine() {
        assert_eq!(server(None, "vps-1").outcome, CheckOutcome::NotRead);
        let node = |condition: &str| -> Node {
            serde_json::from_value(serde_json::json!({"metadata": {"name": "vps-1"},
                "status": {"conditions": [{"type": "Ready", "status": "True"},
                    {"type": condition, "status": "True"}]}}))
            .unwrap()
        };
        let found = |condition| server(Some(&[node(condition)]), "vps-1").outcome;
        assert_eq!(found("Ready"), CheckOutcome::Fine);
        assert_eq!(found("DiskPressure"), CheckOutcome::Note);
    }
}
