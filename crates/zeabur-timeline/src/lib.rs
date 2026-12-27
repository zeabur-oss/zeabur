//! What changed, and what went wrong, in a service or a project, newest first: one timeline read
//! from what the cluster keeps, with no store of Zeabur's own.
//!
//! # Sources
//!
//! - **Releases**: a Deployment's `ReplicaSets` and a StatefulSet's or DaemonSet's
//!   `ControllerRevisions` [k8s-deployment-history], each with its creation time, images and
//!   `kubernetes.io/change-cause` (`zeabur_plan::releases`).
//! - **Writes**: the workload's `metadata.managedFields` [k8s-ssa-fields]. Each entry names a field
//!   manager (`zeabur` for Zeabur's plans, `helm`, `argocd-controller`, `kubectl-edit`,
//!   `kube-controller-manager` writing `scale` for a `HorizontalPodAutoscaler` [k8s-hpa]), the
//!   fields it owns and the time of its *last* write. So one manager is one entry at its latest
//!   write: earlier writes by the same manager are not kept by Kubernetes, and the person behind a
//!   manager is not recorded at all. Status writes are left out.
//! - **Warnings**: the namespace's `Warning` events about the workload, its pods and its
//!   `ReplicaSets`, folded by reason: a crash loop, an eviction, a pod that cannot be scheduled
//!   (with the scheduler's reason), an image that cannot be pulled, a failing probe, a replica the
//!   controller could not create. Events last an hour by default [k8s-event-ttl].
//! - **Terminations**: the last termination of each container the pods report
//!   (`lastState.terminated`, `state.terminated`), out-of-memory kills included; a normal exit of a
//!   Job's container is left out.
//!
//! A write that made a release is in the release's entry, which then says who wrote.
//!
//! # Reverting
//!
//! The current release can return to the last older release without a placeholder image (the
//! `rollback` change). A write carries none: `managedFields` keep who owns a field, not the value
//! it held before, so its inverse cannot be computed.
//!
//! [k8s-deployment-history]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#checking-rollout-history-of-a-deployment
//! [k8s-ssa-fields]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
//! [k8s-hpa]: https://kubernetes.io/docs/tasks/run-application/horizontal-pod-autoscale/
//! [k8s-event-ttl]: https://kubernetes.io/docs/reference/command-line-tools-reference/kube-apiserver/
//! [kubelet-events]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/pkg/kubelet/events/event.go

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ManagedFieldsEntry, ObjectMeta};
use k8s_openapi::jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use zeabur_core::problem::Status;
use zeabur_graph::fields::{Fields, Step};
use zeabur_graph::{Snapshot, Workload};
use zeabur_model::kernel::names::CATALOG_FIELD_MANAGER;
use zeabur_model::{Message, ObjectReference, WorkloadKind, WorkloadRef};
use zeabur_plan::json::ReadError;
use zeabur_plan::releases::{self, History};
use zeabur_plan::{Change, PlanRequest, Release};

/// How many entries a timeline holds at most.
pub const LIMIT: usize = 200;

/// What an entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    /// A new pod template: a release.
    Release,
    /// A field manager's last write to the workload.
    Write,
    /// `Warning` events of one reason.
    Warning,
    /// A container that stopped.
    Termination,
}

/// The tool behind a field manager, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum ManagerTool {
    /// Zeabur's plans.
    Zeabur,
    /// Helm.
    Helm,
    /// Argo CD.
    ArgoCd,
    /// Flux.
    Flux,
    /// kubectl.
    Kubectl,
    /// A `HorizontalPodAutoscaler` (kube-controller-manager writing `scale`).
    Autoscaler,
    /// Another Kubernetes controller.
    Controller,
    /// Anything else.
    Other,
}

/// Who wrote, as far as `managedFields` say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Writer {
    /// The field manager.
    pub manager: String,
    /// The tool it is.
    pub tool: ManagerTool,
    /// `Apply` or `Update`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    /// The subresource written, such as `scale`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subresource: Option<String>,
}

/// A release, as an entry names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReleaseRef {
    /// Its number.
    pub revision: i64,
    /// The `ReplicaSet` or `ControllerRevision`.
    pub name: String,
    /// Its images.
    pub images: Vec<String>,
    /// `kubernetes.io/change-cause`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_cause: Option<String>,
    /// It runs now.
    pub current: bool,
}

/// An image a release replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ImageChange {
    /// The image of the release before.
    pub before: String,
    /// The image of this release.
    pub after: String,
}

/// One thing that happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct TimelineEntry {
    /// When: the release's creation, the write, the last event, the termination.
    pub at: Timestamp,
    /// What it records.
    pub kind: EntryKind,
    /// The workload.
    pub workload: WorkloadRef,
    /// What happened, in one sentence: `timeline.release`, `timeline.write.<tool>`,
    /// `timeline.warning.<crashLoop|evicted|imagePull|probe|failedCreate|other>`,
    /// `timeline.warning.unschedulable.<claimMissing|claimUnbound|cpu|memory|placement|other>`,
    /// `timeline.termination.<oomKilled|exited>`. A warning names the service and, when it is
    /// about a pod, the replica; the component's own words are in `note`, not in the sentence.
    pub message: Message,
    /// What a release or a write changed, one short sentence for each part, the most telling
    /// first: those of the release, or
    /// `timeline.changed.<created|replicas|deployed|settings>`. `managedFields` do not say which
    /// field a write changed, so a write that is no release is `settings`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<Message>,
    /// The images a release replaced.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageChange>,
    /// Who wrote, for a write, and for a release whose write is still known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer: Option<Writer>,
    /// The fields the manager owns, for a write.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// The release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<ReleaseRef>,
    /// How many times, for warnings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
    /// The objects and fields it rests on: the events, the pod's container status.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<ObjectReference>,
    /// The changes that undo it, to send to `plan`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revert: Option<PlanRequest>,
}

/// A timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    /// `projects/<project>/timeline` or `projects/<project>/services/<kind>/<name>/timeline`.
    pub id: String,
    /// Newest first, at most 200.
    pub items: Vec<TimelineEntry>,
    /// Older entries were left out.
    pub truncated: bool,
    /// Reads the person was refused; their entries are missing.
    pub errors: Vec<Status>,
}

fn tool(entry: &ManagedFieldsEntry) -> ManagerTool {
    let manager = entry.manager.as_deref().unwrap_or_default();
    match manager {
        m if m == zeabur_model::adapters::FIELD_MANAGER || m == CATALOG_FIELD_MANAGER => {
            ManagerTool::Zeabur
        }
        "helm" => ManagerTool::Helm,
        "helm-controller" | "kustomize-controller" => ManagerTool::Flux,
        m if m.starts_with("argocd") => ManagerTool::ArgoCd,
        m if m.starts_with("kubectl") => ManagerTool::Kubectl,
        "kube-controller-manager" if entry.subresource.as_deref() == Some("scale") => {
            ManagerTool::Autoscaler
        }
        "kube-controller-manager" | "kube-scheduler" | "kubelet" => ManagerTool::Controller,
        _ => ManagerTool::Other,
    }
}

const fn workload_api_version(kind: WorkloadKind) -> &'static str {
    match kind {
        WorkloadKind::CronJob | WorkloadKind::Job => "batch/v1",
        WorkloadKind::DaemonSet | WorkloadKind::Deployment | WorkloadKind::StatefulSet => "apps/v1",
    }
}

const fn tool_key(tool: ManagerTool) -> &'static str {
    match tool {
        ManagerTool::Zeabur => "zeabur",
        ManagerTool::Helm => "helm",
        ManagerTool::ArgoCd => "argoCd",
        ManagerTool::Flux => "flux",
        ManagerTool::Kubectl => "kubectl",
        ManagerTool::Autoscaler => "autoscaler",
        ManagerTool::Controller => "controller",
        ManagerTool::Other => "other",
    }
}

/// The fields a `fieldsV1` trie owns, to two levels under `spec` and one under `metadata`.
fn owned_fields(trie: &Fields) -> Vec<String> {
    let mut out = Vec::new();
    for top in ["metadata", "spec"] {
        let Some(node) = trie.get(&Step::field(top)) else {
            continue;
        };
        for key in node.names() {
            let deeper: Vec<&str> = node
                .get(&Step::field(key))
                .map(Fields::names)
                .into_iter()
                .flatten()
                .collect();
            if top == "spec" && !deeper.is_empty() && key != "template" {
                out.extend(deeper.into_iter().map(|d| format!("spec.{key}.{d}")));
            } else {
                out.push(format!("{top}.{key}"));
            }
        }
    }
    out
}

impl Writer {
    /// Who made the write `entry` records; none when it names no manager.
    #[must_use]
    pub fn of(entry: &ManagedFieldsEntry) -> Option<Self> {
        Some(Self {
            manager: entry.manager.clone()?,
            tool: tool(entry),
            operation: entry.operation.clone(),
            subresource: entry.subresource.clone(),
        })
    }
}

/// The field managers' entries of an object, without its status writes.
fn written(meta: &ObjectMeta) -> impl Iterator<Item = &ManagedFieldsEntry> {
    meta.managed_fields
        .iter()
        .flatten()
        .filter(|entry| entry.subresource.as_deref() != Some("status"))
}

/// When a person or a tool last changed an object: its newest write that
/// [`TimelineEntry::is_change`] counts, or its creation.
#[must_use]
pub fn last_change(meta: &ObjectMeta) -> Option<Timestamp> {
    written(meta)
        .filter(|entry| tool(entry) != ManagerTool::Controller)
        .filter_map(|entry| entry.time.as_ref())
        .chain(&meta.creation_timestamp)
        .map(|time| time.0)
        .max()
}

/// Each field manager's last write to `workload`. An entry whose fields do not read is still a
/// write, without fields, and its error goes to `unreadable`.
fn writes(workload: Workload<'_>, unreadable: &mut Vec<Status>) -> Vec<TimelineEntry> {
    let me = workload.reference();
    written(workload.meta())
        .filter_map(|entry| {
            let at = entry.time.as_ref()?.0;
            let manager = entry.manager.clone()?;
            let tool = tool(entry);
            let fields = match Fields::of(entry) {
                Ok(trie) => owned_fields(&trie),
                Err(error) => {
                    unreadable.push(Status::invalid_field(
                        workload_api_version(me.kind),
                        me.kind.as_str(),
                        &me.name,
                        "metadata.managedFields",
                        &error,
                    ));
                    Vec::new()
                }
            };
            Some(TimelineEntry {
                at,
                kind: EntryKind::Write,
                workload: me.clone(),
                message: Message::new(&format!("timeline.write.{}", tool_key(tool)))
                    .with("manager", manager)
                    .with("fields", fields.join(", ")),
                changed: vec![Message::new(
                    if workload.meta().creation_timestamp.as_ref().map(|t| t.0) == Some(at) {
                        "timeline.changed.created"
                    } else if entry.subresource.as_deref() == Some("scale") {
                        "timeline.changed.replicas"
                    } else {
                        "timeline.changed.settings"
                    },
                )],
                images: Vec::new(),
                writer: Writer::of(entry),
                fields,
                release: None,
                count: None,
                evidence: vec![ObjectReference::field(
                    me.kind.as_str(),
                    &me.name,
                    "metadata.managedFields".to_owned(),
                )],
                revert: None,
            })
        })
        .collect()
}

/// The release that had the number before `release`, when the cluster still holds it.
fn before<'a>(releases: &'a [Release], release: &Release) -> Option<&'a Release> {
    let number = release.revision - 1;
    releases
        .iter()
        .find(|r| r.revision == number || r.earlier_revisions.contains(&number))
}

/// Whether `release` was used again. It then has the number of its last use but the time of its
/// first, so what its last use changed does not belong there. A `ControllerRevision` does not
/// record its earlier numbers, so there the release before it being younger tells.
fn used_again(releases: &[Release], release: &Release) -> bool {
    !release.earlier_revisions.is_empty()
        || before(releases, release).is_some_and(|b| b.created_at > release.created_at)
}

/// What `release` changed when it was made.
fn changed_by(releases: &[Release], release: &Release) -> Vec<Message> {
    release
        .changed
        .clone()
        .filter(|changed| !changed.is_empty() && !used_again(releases, release))
        .unwrap_or_else(|| vec![Message::new("timeline.changed.deployed")])
}

/// The images `release` put in place of others when it was made. Empty when a template does not
/// read: the entry still says that something was deployed.
fn images_replaced(releases: &[Release], release: &Release) -> Vec<ImageChange> {
    before(releases, release)
        .filter(|_| !used_again(releases, release))
        .and_then(|before| releases::images_replaced(before, release).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|(before, after)| ImageChange { before, after })
        .collect()
}

/// How long after a write its release may appear.
const RELEASE_FOLLOWS: SignedDuration = SignedDuration::from_secs(5);

/// Puts the write that made a release and that release into one entry. `managedFields` say which
/// fields a manager owns, not which it changed, so with several writes that could have made the
/// release none is named and all stay.
fn join_writes(releases: &mut [TimelineEntry], writes: &mut Vec<TimelineEntry>) {
    for release in releases {
        let mut made = writes
            .iter()
            .enumerate()
            .filter(|(_, write)| write.fields.iter().any(|f| f == "spec.template"))
            .filter(|(_, write)| {
                let after = release.at.duration_since(write.at);
                (SignedDuration::ZERO..=RELEASE_FOLLOWS).contains(&after)
            })
            .map(|(index, _)| index);
        if let (Some(index), None) = (made.next(), made.next()) {
            release.writer = writes.remove(index).writer;
        }
    }
}

fn releases(workload: &WorkloadRef, releases: &[Release]) -> Vec<TimelineEntry> {
    releases
        .iter()
        .filter_map(|release| {
            let revert = release.rollback_target(releases).map(|before| PlanRequest {
                changes: vec![Change::Rollback {
                    workload: workload.clone(),
                    revision: before.revision,
                }],
            });
            let mut message = Message::new("timeline.release")
                .with("revision", release.revision.to_string())
                .with("images", release.images.join(", "));
            if let Some(cause) = &release.change_cause {
                message = message.with("changeCause", cause.clone());
            }
            Some(TimelineEntry {
                at: release.created_at?,
                kind: EntryKind::Release,
                workload: workload.clone(),
                message,
                changed: changed_by(releases, release),
                images: images_replaced(releases, release),
                writer: None,
                fields: Vec::new(),
                release: Some(ReleaseRef {
                    revision: release.revision,
                    name: release.name.clone(),
                    images: release.images.clone(),
                    change_cause: release.change_cause.clone(),
                    current: release.current,
                }),
                count: None,
                evidence: vec![ObjectReference::object(
                    if workload.kind == WorkloadKind::Deployment {
                        "ReplicaSet"
                    } else {
                        "ControllerRevision"
                    },
                    &release.name,
                )],
                revert,
            })
        })
        .collect()
}

/// Whether `pod` is named as a pod of `workload` or of one of its releases: the pods of earlier
/// releases are gone, but their events remain.
fn names_pod_of(workload: &WorkloadRef, releases: &[Release], pod: &str) -> bool {
    let suffix_of = |prefix: &str| {
        pod.strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('-'))
    };
    let generated = |rest: &str| rest.len() == 5 && rest.chars().all(|c| c.is_ascii_alphanumeric());
    match workload.kind {
        WorkloadKind::Deployment => releases
            .iter()
            .any(|r| suffix_of(&r.name).is_some_and(generated)),
        WorkloadKind::StatefulSet => suffix_of(&workload.name)
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())),
        WorkloadKind::DaemonSet | WorkloadKind::Job => {
            suffix_of(&workload.name).is_some_and(generated)
        }
        WorkloadKind::CronJob => suffix_of(&workload.name).is_some_and(|rest| {
            rest.strip_prefix("manual-")
                .unwrap_or(rest)
                .split_once('-')
                .is_some_and(|(job, pod)| {
                    !job.is_empty() && job.chars().all(|c| c.is_ascii_digit()) && generated(pod)
                })
        }),
    }
}

/// The sentence for a warning: its reason folded, and for a pod that cannot be scheduled what the
/// scheduler says is short, as the diagnosis reads it. The kubelet gives `Failed` and `BackOff`
/// to a pull and to a start alike [kubelet-events], so for those the waiting reason of the pod's
/// containers tells which; the note is evidence only.
fn warning_variant(event: &zeabur_gaps::Event, pods: &[&Pod]) -> String {
    match event.reason.as_str() {
        "Failed" | "BackOff" => waiting(event, pods),
        "CrashLoopBackOff" => "crashLoop",
        "Evicted" | "Preempted" => "evicted",
        "FailedScheduling" => {
            return format!("unschedulable.{}", zeabur_gaps::shortage(&event.note));
        }
        "ErrImagePull" | "ImagePullBackOff" | "InspectFailed" | "ErrImageNeverPull" => "imagePull",
        "Unhealthy" => "probe",
        "FailedCreate" => "failedCreate",
        _ => "other",
    }
    .to_owned()
}

/// What the containers of the pod `event` is about wait for: an image or a restart.
fn waiting(event: &zeabur_gaps::Event, pods: &[&Pod]) -> &'static str {
    let mut reasons = event
        .regarding
        .as_ref()
        .filter(|r| r.kind == "Pod")
        .and_then(|r| {
            pods.iter()
                .find(|p| p.metadata.name.as_deref() == Some(r.name.as_str()))
        })
        .and_then(|p| p.status.as_ref())
        .into_iter()
        .flat_map(|s| {
            let init = s.init_container_statuses.iter().flatten();
            init.chain(s.container_statuses.iter().flatten())
        })
        .filter_map(|c| c.state.as_ref()?.waiting.as_ref()?.reason.as_deref());
    reasons
        .find_map(|reason| match reason {
            "ErrImagePull" | "ImagePullBackOff" | "InvalidImageName" | "ErrImageNeverPull" => {
                Some("imagePull")
            }
            "CrashLoopBackOff" => Some("crashLoop"),
            _ => None,
        })
        .unwrap_or("other")
}

fn warnings(
    workload: &WorkloadRef,
    releases: &[Release],
    events: &[zeabur_gaps::Event],
    pods: &[&Pod],
    live: &BTreeSet<&str>,
) -> Vec<TimelineEntry> {
    let mine: BTreeSet<_> = pods
        .iter()
        .filter_map(|pod| pod.metadata.name.as_deref())
        .collect();
    let about = |event: &zeabur_gaps::Event| {
        event
            .regarding
            .as_ref()
            .is_some_and(|r| match r.kind.as_str() {
                "Pod" if live.contains(r.name.as_str()) => mine.contains(r.name.as_str()),
                "Pod" => names_pod_of(workload, releases, &r.name),
                "ReplicaSet" => releases.iter().any(|release| release.name == r.name),
                kind => {
                    WorkloadKind::parse(kind).is_some_and(|k| k == workload.kind)
                        && r.name == workload.name
                }
            })
    };
    let mut folded = BTreeMap::new();
    for event in events.iter().filter(|e| e.kind == "Warning" && about(e)) {
        let Some(at) = event.last_seen else {
            continue;
        };
        let entry = folded
            .entry((
                event.reason.as_str(),
                warning_variant(event, pods),
                zeabur_gaps::missing_claim(&event.note),
            ))
            .or_insert((at, 0_i32, event, Vec::new()));
        entry.1 = entry.1.saturating_add(event.count);
        entry.3.push(event.origin.clone());
        if at >= entry.0 {
            entry.0 = at;
            entry.2 = event;
        }
    }
    folded
        .into_iter()
        .map(|((_, variant, claim), (at, count, latest, evidence))| {
            let mut message = Message::new(&format!("timeline.warning.{variant}"))
                .with("service", workload.name.clone())
                .with("reason", latest.reason.clone())
                .with("note", latest.note.clone())
                .with("count", count.to_string());
            if let Some(pod) = latest.regarding.as_ref().filter(|r| r.kind == "Pod") {
                message = message.with("replica", pod.name.clone());
            }
            if let Some(claim) = claim {
                message = message.with("claim", claim);
            }
            TimelineEntry {
                at,
                kind: EntryKind::Warning,
                workload: workload.clone(),
                message,
                changed: Vec::new(),
                images: Vec::new(),
                writer: None,
                fields: Vec::new(),
                release: None,
                count: Some(count),
                evidence,
                revert: None,
            }
        })
        .collect()
}

fn terminations(workload: &WorkloadRef, pods: &[&Pod]) -> Vec<TimelineEntry> {
    let mut out = Vec::new();
    for pod in pods {
        let name = pod.metadata.name.as_deref().unwrap_or_default();
        let statuses = pod.status.as_ref().into_iter().flat_map(|s| {
            s.container_statuses
                .iter()
                .flatten()
                .map(|c| ("containerStatuses", c))
                .chain(
                    s.init_container_statuses
                        .iter()
                        .flatten()
                        .map(|c| ("initContainerStatuses", c)),
                )
        });
        for (list, status) in statuses {
            let ended = [
                ("lastState", status.last_state.as_ref()),
                ("state", status.state.as_ref()),
            ];
            for (field, state) in ended {
                let Some(terminated) = state.and_then(|s| s.terminated.as_ref()) else {
                    continue;
                };
                if terminated.exit_code == 0 {
                    continue;
                }
                let Some(at) = terminated.finished_at.as_ref() else {
                    continue;
                };
                let reason = terminated.reason.clone().unwrap_or_default();
                let variant = if reason == "OOMKilled" {
                    "oomKilled"
                } else {
                    "exited"
                };
                out.push(TimelineEntry {
                    at: at.0,
                    kind: EntryKind::Termination,
                    workload: workload.clone(),
                    message: Message::new(&format!("timeline.termination.{variant}"))
                        .with("service", workload.name.clone())
                        .with("replica", name)
                        .with("pod", name)
                        .with("container", status.name.clone())
                        .with("reason", reason)
                        .with("exitCode", terminated.exit_code.to_string()),
                    changed: Vec::new(),
                    images: Vec::new(),
                    writer: None,
                    fields: Vec::new(),
                    release: None,
                    count: None,
                    evidence: vec![ObjectReference::field(
                        "Pod",
                        name,
                        format!("status.{list}[name={}].{field}.terminated", status.name),
                    )],
                    revert: None,
                });
            }
        }
    }
    out
}

/// What the timeline of one namespace is read from.
#[derive(Debug)]
pub struct Sources<'a> {
    snapshot: &'a Snapshot,
    events: &'a [zeabur_gaps::Event],
    history: &'a History,
    pods: zeabur_graph::WorkloadPods<'a>,
    live: BTreeSet<&'a str>,
}

impl<'a> Sources<'a> {
    /// Resolve pod ownership once for the timelines in this request.
    #[must_use]
    pub fn new(
        snapshot: &'a Snapshot,
        events: &'a [zeabur_gaps::Event],
        history: &'a History,
    ) -> Self {
        Self {
            snapshot,
            events,
            history,
            pods: zeabur_graph::WorkloadPods::new(snapshot),
            live: snapshot
                .pods
                .iter()
                .filter_map(|p| p.metadata.name.as_deref())
                .collect(),
        }
    }
}

/// The entries of `workload`, unsorted. What does not read goes to `unreadable`.
///
/// # Errors
///
/// When a release's template does not read.
pub fn of_workload(
    sources: &Sources<'_>,
    workload: Workload<'_>,
    unreadable: &mut Vec<Status>,
) -> Result<Vec<TimelineEntry>, ReadError> {
    let me = workload.reference();
    let held = if matches!(me.kind, WorkloadKind::Job | WorkloadKind::CronJob) {
        Vec::new()
    } else {
        sources.history.of(workload, &sources.snapshot.pods)?
    };
    let pods = sources.pods.of(workload);
    let mut out = releases(&me, &held);
    let mut writes = writes(workload, unreadable);
    join_writes(&mut out, &mut writes);
    out.extend(writes);
    out.extend(warnings(&me, &held, sources.events, pods, &sources.live));
    out.extend(terminations(&me, pods));
    Ok(out)
}

impl TimelineEntry {
    /// Whether a person or a tool changed the workload. Warnings and stops are no changes, and
    /// the cluster's own controllers only carry out what others asked for.
    #[must_use]
    pub fn is_change(&self) -> bool {
        matches!(self.kind, EntryKind::Release | EntryKind::Write)
            && self
                .writer
                .as_ref()
                .is_none_or(|writer| writer.tool != ManagerTool::Controller)
    }
}

/// Newest first, then by kind, at most [`LIMIT`]; whether some were left out.
#[must_use]
pub fn newest(mut items: Vec<TimelineEntry>) -> (Vec<TimelineEntry>, bool) {
    items.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then(a.kind.cmp(&b.kind))
            .then(a.workload.cmp(&b.workload))
    });
    let truncated = items.len() > LIMIT;
    items.truncate(LIMIT);
    (items, truncated)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn release(name: &str, revision: i64, current: bool) -> Release {
        serde_json::from_value(
            json!({"revision": revision, "name": name, "images": ["app:1"],
            "createdAt": "2026-10-01T00:00:00Z", "current": current,
            "pods": {"ready": 0, "total": 0}, "template": {}, "templateYaml": ""}),
        )
        .unwrap()
    }

    #[test]
    fn a_pod_of_an_earlier_release_still_counts() {
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let held = [release("web-7d9f", 2, true), release("web-5c4b", 1, false)];
        assert!(names_pod_of(&web, &held, "web-5c4b-x8k2p"));
        assert!(!names_pod_of(&web, &held, "web-api-5c4b-x8k2p"));
        let db = WorkloadRef {
            kind: WorkloadKind::StatefulSet,
            name: "db".to_owned(),
        };
        assert!(names_pod_of(&db, &[], "db-0"));
        assert!(!names_pod_of(&db, &[], "db-backup-0"));
    }

    #[test]
    fn the_first_real_release_has_no_revert() {
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let pending = Release {
            placeholder: true,
            ..release("pending", 1, false)
        };
        let held = [release("second", 2, true), pending];
        assert_eq!(releases(&web, &held)[0].revert, None);
    }

    #[test]
    fn only_the_running_release_reverts_to_the_one_before() {
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let held = [
            release("third", 3, true),
            release("second", 2, false),
            Release {
                placeholder: true,
                ..release("pending", 1, false)
            },
        ];
        let entries = releases(&web, &held);
        assert_eq!(
            entries[0].revert,
            Some(PlanRequest {
                changes: vec![Change::Rollback {
                    workload: web,
                    revision: 2
                }],
            })
        );
        assert_eq!(entries[1].revert, None);
    }

    #[test]
    fn a_manager_is_named_by_its_tool_and_owned_fields() {
        let entry: ManagedFieldsEntry = serde_json::from_value(json!({
            "manager": "kube-controller-manager", "operation": "Update", "subresource": "scale",
            "time": "2026-10-01T00:00:00Z", "fieldsV1": {"f:spec": {"f:replicas": {}}}}))
        .unwrap();
        assert_eq!(tool(&entry), ManagerTool::Autoscaler);
        let fields = json!({"f:metadata": {"f:labels": {"f:app": {}}},
            "f:spec": {"f:replicas": {}, "f:template": {"f:spec": {}},
                "f:strategy": {"f:type": {}}}});
        assert_eq!(
            owned_fields(&Fields::read(&fields).unwrap()),
            [
                "metadata.labels",
                "spec.replicas",
                "spec.strategy.type",
                "spec.template"
            ]
        );
    }

    #[test]
    fn the_last_change_is_the_newest_write_of_a_person_or_a_tool() {
        let last = |writes: &[(&str, &str, &str)]| {
            let managed: Vec<_> = writes
                .iter()
                .map(|(manager, subresource, time)| {
                    json!({"manager": manager, "operation": "Update",
                        "subresource": subresource, "time": time})
                })
                .collect();
            let meta: ObjectMeta = serde_json::from_value(json!({"name": "web",
                "creationTimestamp": "2026-10-01T00:00:00Z", "managedFields": managed}))
            .unwrap();
            last_change(&meta).unwrap().to_string()
        };
        assert_eq!(
            last(&[
                ("zeabur", "", "2026-10-02T00:00:00Z"),
                ("kubectl-scale", "scale", "2026-10-03T00:00:00Z"),
                ("kube-controller-manager", "", "2026-10-04T00:00:00Z"),
                ("some-operator", "status", "2026-10-05T00:00:00Z"),
            ]),
            "2026-10-03T00:00:00Z"
        );
        assert_eq!(last(&[]), "2026-10-01T00:00:00Z");
    }

    /// The writer of a release made at midnight, and the managers whose writes stay.
    fn joined(writers: &[(&str, &str, &str)]) -> (Option<String>, Vec<String>) {
        let fields: Vec<_> = writers
            .iter()
            .map(|(manager, at, field)| {
                json!({"manager": manager, "operation": "Update", "time": at,
                    "fieldsV1": {"f:spec": {*field: {"f:spec": {}}}}})
            })
            .collect();
        let deployment: k8s_openapi::api::apps::v1::Deployment = serde_json::from_value(json!({
            "metadata": {"name": "web", "creationTimestamp": "2026-09-01T00:00:00Z",
                "managedFields": fields}}))
        .unwrap();
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let manager = |entry: &TimelineEntry| entry.writer.as_ref().map(|w| w.manager.clone());
        let mut entries = releases(&web, &[release("web-7d9f", 1, true)]);
        let mut rest = writes(Workload::Deployment(&deployment), &mut Vec::new());
        join_writes(&mut entries, &mut rest);
        (
            manager(&entries[0]),
            rest.iter().filter_map(manager).collect(),
        )
    }

    /// Only the write of the template just before a release made it.
    #[test]
    fn a_release_says_who_made_it_and_other_writes_stay() {
        let (writer, stay) = joined(&[
            ("helm", "2026-09-30T23:59:59Z", "f:template"),
            ("kubectl-scale", "2026-09-30T23:59:59Z", "f:replicas"),
            ("kubectl-edit", "2026-10-01T00:00:01Z", "f:template"),
            ("argocd-controller", "2026-09-30T23:00:00Z", "f:template"),
        ]);
        assert_eq!(writer.as_deref(), Some("helm"));
        assert_eq!(stay, ["kubectl-scale", "kubectl-edit", "argocd-controller"]);
    }

    #[test]
    fn a_release_that_two_writes_could_have_made_names_neither() {
        let (writer, stay) = joined(&[
            ("kubectl-set", "2026-09-30T23:59:57Z", "f:template"),
            ("helm", "2026-09-30T23:59:59Z", "f:template"),
        ]);
        assert_eq!(writer, None);
        assert_eq!(stay, ["kubectl-set", "helm"]);
    }

    /// A release whose containers have these names and images.
    fn with_containers(revision: i64, containers: &[(&str, &str)]) -> Release {
        let containers: Vec<_> = containers
            .iter()
            .map(|(name, image)| json!({"name": name, "image": image}))
            .collect();
        Release {
            template: json!({"spec": {"containers": containers}}),
            ..release(&format!("web-{revision}"), revision, false)
        }
    }

    #[test]
    fn an_image_is_replaced_in_the_container_of_the_same_name() {
        let before = with_containers(1, &[("web", "web:1"), ("proxy", "proxy:1")]);
        for (after, expected) in [
            (vec![("proxy", "proxy:1"), ("web", "web:1")], vec![]),
            (
                vec![("log", "log:1"), ("web", "web:2"), ("proxy", "proxy:1")],
                vec![("web:1", "web:2")],
            ),
        ] {
            let after = with_containers(2, &after);
            let replaced = images_replaced(&[after.clone(), before.clone()], &after);
            let replaced: Vec<_> = replaced
                .iter()
                .map(|i| (i.before.as_str(), i.after.as_str()))
                .collect();
            assert_eq!(replaced, expected);
        }
    }

    #[test]
    fn an_init_container_with_a_new_image_is_a_replaced_image() {
        let of = |revision, image: &str| {
            let mut release = with_containers(revision, &[("web", "web:1")]);
            release.template["spec"]["initContainers"] =
                json!([{"name": "migrate", "image": image}]);
            release
        };
        let (before, after) = (of(1, "migrate:1"), of(2, "migrate:2"));
        assert_eq!(
            images_replaced(&[after.clone(), before], &after),
            [ImageChange {
                before: "migrate:1".to_owned(),
                after: "migrate:2".to_owned(),
            }]
        );
    }

    #[test]
    fn a_release_used_again_does_not_say_its_last_change_at_its_first_time() {
        let mut again = with_containers(3, &[("app", "app:0")]);
        again.changed = Some(vec![Message::new("release.changed.image")]);
        let mut held = [again.clone(), with_containers(2, &[("app", "app:1")])];
        assert_eq!(images_replaced(&held, &again).len(), 1);
        assert_eq!(changed_by(&held, &again)[0].key, "release.changed.image");
        let says_nothing = |held: &[Release], again: &Release| {
            assert_eq!(images_replaced(held, again), []);
            assert_eq!(changed_by(held, again)[0].key, "timeline.changed.deployed");
        };
        // A ReplicaSet says that it was used before; a ControllerRevision is older than the one
        // before it.
        let mut replica_set = again.clone();
        replica_set.earlier_revisions = vec![1];
        says_nothing(&held, &replica_set);
        held[1].created_at = again
            .created_at
            .map(|at| at + SignedDuration::from_hours(24));
        says_nothing(&held, &again);
    }

    /// A write whose fields do not read still shows, without fields, and its error is reported.
    #[test]
    fn a_write_whose_fields_do_not_read_is_reported() {
        let deployment: k8s_openapi::api::apps::v1::Deployment =
            serde_json::from_value(json!({"metadata": {"name": "web", "managedFields": [{
                "manager": "helm", "operation": "Update", "time": "2026-10-01T00:00:00Z",
                "fieldsV1": {"f:spec": {"k:{\"name\":": {}}}}]}}))
            .unwrap();
        let mut unreadable = Vec::new();
        let entries = writes(Workload::Deployment(&deployment), &mut unreadable);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].fields, Vec::<String>::new());
        assert_eq!(unreadable.len(), 1);
    }

    fn warning(reason: &str, note: &str, count: i32) -> zeabur_gaps::Event {
        zeabur_gaps::Event {
            origin: ObjectReference::object("Event", reason),
            regarding: Some(ObjectReference::object("Pod", "editor-5c8d9-q2w3e")),
            kind: "Warning".to_owned(),
            reason: reason.to_owned(),
            note: note.to_owned(),
            count,
            first_seen: None,
            last_seen: Some("2026-10-01T12:00:00Z".parse().unwrap()),
        }
    }

    #[test]
    fn manual_run_warnings_follow_live_ownership_then_historical_names() {
        let mut snapshot = Snapshot::default();
        snapshot.insert(json!({"apiVersion":"batch/v1","kind":"CronJob","metadata":{"name":"backup","uid":"cron"}})).unwrap();
        let owner = |kind, name, uid| json!([{"apiVersion":"batch/v1","kind":kind,"name":name,"uid":uid,"controller":true}]);
        snapshot.insert(json!({"apiVersion":"batch/v1","kind":"Job","metadata":{"name":"run","uid":"job","ownerReferences":owner("CronJob","backup","cron")}})).unwrap();
        let mut events = Vec::new();
        for (pod, uid, reason) in [
            ("custom-run-abcde", "job", "BackOff"),
            ("backup-12345-abcde", "other", "Evicted"),
            ("backup-manual-1023101530-abcde", "gone", "FailedScheduling"),
        ] {
            if uid != "gone" {
                snapshot.insert(json!({"apiVersion":"v1","kind":"Pod","metadata":{"name":pod,"ownerReferences":owner("Job","run",uid)}})).unwrap();
            }
            let mut event = warning(reason, "", 1);
            event.regarding = Some(ObjectReference::object("Pod", pod));
            events.push(event);
        }
        let history = History::new(Vec::new(), Vec::new());
        let sources = Sources::new(&snapshot, &events, &history);
        let entries = of_workload(
            &sources,
            Workload::CronJob(&snapshot.cron_jobs[0]),
            &mut Vec::new(),
        )
        .unwrap();
        let seen = |name| entries.iter().any(|e| e.message.params["replica"] == name);
        assert!(seen("custom-run-abcde"));
        assert!(seen("backup-manual-1023101530-abcde"));
        assert!(!seen("backup-12345-abcde"));
    }

    #[test]
    fn warning_counts_follow_the_shortage_and_claim() {
        let editor = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "editor".into(),
        };
        let events = [
            warning("FailedScheduling", "Insufficient cpu", 12),
            warning("FailedScheduling", "Insufficient memory", 1),
            warning(
                "FailedScheduling",
                "persistentvolumeclaim \"data\" not found",
                2,
            ),
            warning(
                "FailedScheduling",
                "persistentvolumeclaim \"logs\" not found",
                3,
            ),
        ];
        let entries = warnings(
            &editor,
            &[release("editor-5c8d9", 1, true)],
            &events,
            &[],
            &BTreeSet::new(),
        );
        for (suffix, count) in [("cpu", 12), ("memory", 1), ("data", 2), ("logs", 3)] {
            let entry = entries
                .iter()
                .find(|e| {
                    e.message.key.ends_with(suffix)
                        || e.message.params.get("claim").is_some_and(|v| v == suffix)
                })
                .unwrap();
            assert_eq!(entry.count, Some(count));
        }
    }

    #[test]
    fn a_warning_names_the_service_and_replica_and_reads_the_scheduler_as_the_diagnosis_does() {
        let editor = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "editor".to_owned(),
        };
        let held = [release("editor-5c8d9", 1, true)];
        let note =
            "0/1 nodes are available: persistentvolumeclaim \"editor-data\" not found. not found";
        let crashing: Pod = serde_json::from_value(json!({
            "metadata": {"name": "editor-5c8d9-q2w3e"},
            "status": {"containerStatuses": [{
                "name": "editor", "image": "editor:1", "imageID": "", "ready": false,
                "restartCount": 4,
                "state": {"waiting": {"reason": "CrashLoopBackOff"}}}]}
        }))
        .unwrap();
        let entries = warnings(
            &editor,
            &held,
            &[
                warning("FailedScheduling", note, 119),
                warning(
                    "BackOff",
                    "Back-off restarting failed container editor",
                    541,
                ),
            ],
            &[&crashing],
            &BTreeSet::new(),
        );
        let messages: Vec<_> = entries.iter().map(|e| &e.message).collect();
        assert_eq!(messages[0].key, "timeline.warning.crashLoop");
        assert_eq!(messages[0].params["service"], "editor");
        assert_eq!(messages[0].params["replica"], "editor-5c8d9-q2w3e");
        assert!(!messages[0].params.contains_key("object"));
        assert_eq!(
            messages[1].key,
            "timeline.warning.unschedulable.claimMissing"
        );
        assert_eq!(messages[1].params["claim"], "editor-data");
        assert_eq!(messages[1].params["note"], note);
        assert_eq!(
            warning_variant(
                &warning(
                    "FailedScheduling",
                    "0/3 nodes are available: 3 Insufficient cpu.",
                    1
                ),
                &[]
            ),
            "unschedulable.cpu"
        );
        let pull = warning("BackOff", "Back-off pulling image \"editor:2\"", 3);
        let pulling: Pod = serde_json::from_value(json!({
            "metadata": {"name": "editor-5c8d9-q2w3e"},
            "status": {"containerStatuses": [{
                "name": "editor", "image": "editor:2", "imageID": "", "ready": false,
                "restartCount": 0,
                "state": {"waiting": {"reason": "ImagePullBackOff"}}}]}
        }))
        .unwrap();
        assert_eq!(warning_variant(&pull, &[&pulling]), "imagePull");
        assert_eq!(warning_variant(&pull, &[]), "other");
        assert_eq!(
            warning_variant(&warning("FailedCreate", "exceeded quota: compute", 1), &[]),
            "failedCreate"
        );
    }
}
