//! Why a service's containers fail, from their status and events.
//!
//! Each diagnosis rests on what the kubelet reports, never on the waiting reason alone: on k3s
//! v1.36 a crash-looping container shows `waiting: CrashLoopBackOff` only briefly between runs
//! and `terminated: Error` most of the time, so a crash loop is read from the restart count and
//! how the previous run ended.
//!
//! **Recent.** Restart counts never go down, so a container that crashed last week and has run
//! since is not diagnosed. The kubelet resets a container's back-off once it "has executed for
//! 10 minutes without any problems" [k8s-restart-policy]; Zeabur uses the same window
//! ([`RECENT`]): a failure counts while the container is not ready, waits in
//! `CrashLoopBackOff`, or ended within the window. An event about a pod from before its `Ready`
//! condition last turned `True` ([`before_ready`]) is its start-up and is not diagnosed. A pod
//! that is being deleted is a replica a release replaces and is not diagnosed.
//!
//! **Exit codes.** 126 and 127 are the shell's "not executable" and "command not found"
//! [bash-exit-status]; 128 + n is death by signal n, so 137 is `SIGKILL` and 143 `SIGTERM`.
//!
//! **Beyond the containers.** A service can fail with every container healthy, or before any
//! runs:
//!
//! - *Quota.* A `ResourceQuota` refuses the pods a controller creates; the apply that scaled the
//!   workload succeeded. The Deployment controller copies its ReplicaSet's `ReplicaFailure`
//!   condition onto the Deployment; the other controllers report `FailedCreate` events about the
//!   workload [k8s-quota]. Only a refusal by a quota ("exceeded quota: {name}") is `quotaBlocked`.
//! - *Scheduling.* A pod whose `PodScheduled` condition is `False` with reason `Unschedulable`
//!   waits for a node with room [k8s-pod-conditions]; the scheduler's message says why.
//! - *Pod Security.* A container that must not run as root (`runAsNonRoot`) but whose image would,
//!   or names its user so the kubelet cannot tell, waits in `CreateContainerConfigError` with the
//!   kubelet's words. Pods that break the namespace's enforced level are refused when created,
//!   reported as for a quota, with `violates PodSecurity "<level>:<version>"` [k8s-psa].
//! - *Configuration.* `CreateContainerConfigError` is how the kubelet reports a container whose
//!   Secret or ConfigMap, or a key in one, is missing; it does not start until it exists. A volume
//!   from a missing Secret or ConfigMap shows no such reason: the containers wait in
//!   `ContainerCreating`, and the pod's `FailedMount` event names what is missing.
//! - *Traffic* ([`traffic`]): something sends to it by name but no Service selects the pods, the
//!   Service with its name selects no pod, its replicas have no names for each other, an
//!   `HTTPRoute` to it is not accepted, or a Service's `targetPort` names no port of its
//!   containers. None of these keeps a replica from being ready, so they come last.
//!
//! **Never only a raw reason.** A service with too few ready replicas, or whose controller cannot
//! create them, that none of these explain gets `unexplained`: what was seen of its first replica
//! that is not ready (waiting in a reason, pending, running but not ready, with its readiness
//! check), the newest event about it, and, for a stuck update, how many replicas still serve. The
//! status pill's word is never the only text, and "unknown" is never the whole answer.
//!
//! Every sentence is a [`Message`] key that clients translate, with a `why`: the rule that
//! applies, with this occurrence's numbers; this module writes no prose.
//!
//! [k8s-quota]: https://kubernetes.io/docs/concepts/policy/resource-quotas/
//! [k8s-psa]: https://kubernetes.io/docs/concepts/security/pod-security-admission/
//! [k8s-pod-conditions]: https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/#pod-conditions
//!
//! [k8s-restart-policy]: https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/#restart-policy
//! [bash-exit-status]: https://www.gnu.org/software/bash/manual/html_node/Exit-Status.html

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::apps::v1::DeploymentCondition;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Pod, PodSpec, Probe};
use k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_graph::{Snapshot, Workload, workloads};
use zeabur_model::http_route::HttpRoute;
use zeabur_model::image::split_domain;
use zeabur_model::kernel::object::owned_by;
use zeabur_model::{
    ContainerStatusSummary, ContainerTermination, Diagnosis, DiagnosisKind, DiagnosisReason,
    DiagnosisSeverity, Evidence, Fault, FaultLayer, Fixer, Health, Message, ObjectReference,
    PodSummary, Remedy, Service, StatusWord, WorkloadKind,
};

use crate::event::Event;

pub(crate) mod fault;
mod job;
pub(crate) mod traffic;

use fault::diagnosis;
use job::{JobFailure, Owners};
pub use job::{Owner, failed_job_owners};

/// How long after a failure it still counts, the kubelet's back-off reset window.
pub const RECENT: SignedDuration = SignedDuration::from_mins(10);

/// The longest output a diagnosis carries: a probe's, or a route controller's message.
const OUTPUT_LIMIT: usize = 200;

/// The diagnoses of `service`: why its replicas are not ready, by kind then container, then what
/// keeps traffic from it.
///
/// `snapshot` is the namespace as read: its workloads' conditions and pod templates, its pods'
/// scheduling, and the time of the read ([`Snapshot::now`]), which decides what is recent;
/// without it every failure the status still shows counts. `events` are the project's events
/// and `http_routes` its `HTTPRoutes`. Both can be in any order. Those about other objects are
/// ignored.
///
/// Each call reads the whole namespace again. To diagnose more than one service of a namespace,
/// read it once with [`Namespace::new`] and call [`Namespace::diagnose`] for each.
#[must_use]
pub fn diagnose(
    service: &Service,
    snapshot: &Snapshot,
    events: &[Event],
    http_routes: &[HttpRoute],
) -> Vec<Diagnosis> {
    Namespace::new(snapshot, events, http_routes).diagnose(service)
}

/// A namespace read once for the diagnoses of all its services.
///
/// It holds the workloads, pods and Jobs by name, the events by the object they are about, and
/// what sends to what. Each diagnosis looks up what it needs instead of going through the
/// namespace again, so diagnosing every service takes time in proportion to the namespace's
/// size, not to its square. Of several objects with one name the first counts, and what is
/// listed keeps the order it was given in, so the diagnoses are those of [`diagnose`].
#[derive(Debug)]
pub struct Namespace<'a> {
    snapshot: &'a Snapshot,
    /// The workloads by kind and name, the first of each in [`workloads`]' order.
    workloads: BTreeMap<WorkloadKind, BTreeMap<&'a str, Workload<'a>>>,
    replaced: BTreeSet<&'a str>,
    /// The snapshot's pods by name, with their position in it.
    pods: BTreeMap<&'a str, Vec<(usize, &'a Pod)>>,
    /// The first Job of each name.
    jobs: BTreeMap<&'a str, &'a Job>,
    /// The events by the kind and name of the object they are about, in the order given.
    events: BTreeMap<&'a str, BTreeMap<&'a str, Vec<&'a Event>>>,
    /// The objects that control Jobs, by API group, kind and name.
    owners: Owners<'a>,
    traffic: traffic::Traffic<'a>,
}

impl<'a> Namespace<'a> {
    /// Reads `snapshot`, `events` and `http_routes` as [`diagnose`] takes them.
    #[must_use]
    pub fn new(snapshot: &'a Snapshot, events: &'a [Event], http_routes: &'a [HttpRoute]) -> Self {
        let sorted = workloads(snapshot);
        let mut by_name: BTreeMap<WorkloadKind, BTreeMap<&str, Workload<'_>>> = BTreeMap::new();
        for &workload in &sorted {
            by_name
                .entry(workload.kind())
                .or_default()
                .entry(workload.name())
                .or_insert(workload);
        }
        let mut pods: BTreeMap<&str, Vec<(usize, &Pod)>> = BTreeMap::new();
        for (position, pod) in snapshot.pods.iter().enumerate() {
            pods.entry(pod.metadata.name.as_deref().unwrap_or_default())
                .or_default()
                .push((position, pod));
        }
        let mut jobs = BTreeMap::new();
        for job in &snapshot.jobs {
            if let Some(name) = job.metadata.name.as_deref() {
                jobs.entry(name).or_insert(job);
            }
        }
        let mut by_object: BTreeMap<&str, BTreeMap<&str, Vec<&Event>>> = BTreeMap::new();
        for event in events {
            if let Some(regarding) = &event.regarding {
                by_object
                    .entry(regarding.kind.as_str())
                    .or_default()
                    .entry(regarding.name.as_str())
                    .or_default()
                    .push(event);
            }
        }
        Self {
            snapshot,
            traffic: traffic::Traffic::new(snapshot, &sorted, http_routes),
            workloads: by_name,
            replaced: zeabur_graph::replaced_pods(snapshot),
            pods,
            jobs,
            events: by_object,
            owners: BTreeMap::new(),
        }
    }

    /// Gives the objects that control the namespace's Jobs, so a failed Job's diagnosis can say
    /// what its owner recorded.
    #[must_use]
    pub fn owners(mut self, owners: &'a [Owner]) -> Self {
        for owner in owners {
            self.owners
                .entry((
                    owner.group.as_str(),
                    owner.kind.as_str(),
                    owner.name.as_str(),
                    owner.uid.as_str(),
                ))
                .or_insert(owner);
        }
        self
    }

    /// Says whether the namespace's Services could be listed; [`Namespace::new`] assumes they
    /// could.
    ///
    /// A refused list leaves `snapshot.services` empty because the read was refused, not because
    /// there are none, so with `false` no service is diagnosed as reached by name with no
    /// Service (`noService`). Every other diagnosis stays.
    #[must_use]
    pub const fn services_readable(mut self, readable: bool) -> Self {
        if !readable {
            self.traffic.services_unreadable();
        }
        self
    }

    /// Says whether every kind of workload and the pods could be listed; [`Namespace::new`]
    /// assumes they could.
    ///
    /// With `false` no Service is diagnosed as one that selects no pod (`selectsNone`): it may
    /// select one that was not read.
    #[must_use]
    pub const fn workloads_readable(mut self, readable: bool) -> Self {
        if !readable {
            self.traffic.workloads_unreadable();
        }
        self
    }

    /// The diagnoses of `service`, a service of this namespace, as [`diagnose`] gives them.
    #[must_use]
    pub fn diagnose(&self, service: &Service) -> Vec<Diagnosis> {
        let now = self.snapshot.now;
        let mut found = Found::default();
        let runs = matches!(
            service.workload.kind,
            WorkloadKind::Job | WorkloadKind::CronJob
        );
        let workload = self
            .workloads
            .get(&service.workload.kind)
            .and_then(|by_name| by_name.get(service.workload.name.as_str()))
            .copied();
        for pod in service
            .pods
            .iter()
            .filter(|pod| !pod.terminating && !self.replaced.contains(pod.name.as_str()))
        {
            // What a `CreateContainerConfigError` in this pod already names as missing.
            let mut missing = BTreeSet::new();
            // Events before the pod last became Ready are its start-up, not its state.
            let ready_since = self.pod(&pod.name).and_then(ready_since);
            let pod_events: Vec<&Event> = self
                .events_about("Pod", &pod.name)
                .iter()
                .copied()
                .filter(|e| !before_ready(e.last_seen, ready_since))
                .collect();
            let pod_events = pod_events.as_slice();
            for status in &pod.container_statuses {
                let image = service
                    .containers
                    .iter()
                    .find(|c| c.name == status.name)
                    .and_then(|c| c.image.clone());
                image_pull(&mut found, pod, status, image.as_deref(), pod_events);
                runs_as_root(&mut found, pod, status);
                missing.extend(config_missing(&mut found, pod, status));
                if runs {
                    let job = self.job_of(&pod.name);
                    let failure = job.and_then(|job| JobFailure::of(job, &self.owners));
                    run_failed(&mut found, pod, status, job, failure.as_ref());
                } else {
                    crash_loop(&mut found, service, pod, status, now);
                }
            }
            let spec = self
                .pod(&pod.name)
                .and_then(|p| p.spec.as_ref())
                .or_else(|| workload.and_then(Workload::pod_spec));
            probe_failures(&mut found, pod, spec, pod_events, now);
            volume_missing(&mut found, pod, pod_events, &missing, now);
        }
        let current = self.pods_of(service).into_iter().filter(|pod| {
            !pod.metadata
                .name
                .as_deref()
                .is_some_and(|name| self.replaced.contains(name))
        });
        unschedulable(&mut found, service, current);
        if let Some(workload) = workload {
            let about = self.events_about(workload.kind().as_str(), workload.name());
            quota_blocked(&mut found, workload, about);
            pod_security_refused(&mut found, workload, about);
        }
        let severity = DiagnosisSeverity::of(service.status.health);
        // What its pods hit before is over when the service is healthy. An address that leads
        // nowhere is not.
        let of_pods = match service.status.health {
            Health::Ok | Health::Idle => DiagnosisSeverity::Warn,
            Health::Fail | Health::Warn | Health::Progress => severity,
        };
        let mut diagnoses = found.finish(runs, of_pods);
        let refused = workload.and_then(replica_failure);
        let failing = matches!(service.status.health, Health::Fail | Health::Warn);
        if diagnoses.is_empty() && (failing || refused.is_some()) {
            let spec = |pod: &str| {
                self.pod(pod)
                    .and_then(|p| p.spec.as_ref())
                    .or_else(|| workload.and_then(Workload::pod_spec))
            };
            let failure = (service.workload.kind == WorkloadKind::Job)
                .then(|| self.jobs.get(service.workload.name.as_str()))
                .flatten()
                .and_then(|job| JobFailure::of(job, &self.owners));
            diagnoses.push(unexplained(
                service,
                severity,
                failure.as_ref(),
                refused,
                |pod| self.events_about("Pod", pod),
                spec,
            ));
        }
        if let Some(workload) = workload {
            let pods = self.pods_of(service);
            let mut found = Found::default();
            let told = traffic::unreachable(&mut found, service, &self.traffic, workload, &pods);
            diagnoses.extend(found.finish(runs, severity));
            // One Service can give the workload and its replicas their addresses: it is told once.
            if !told || traffic::governing(workload) != Some(workload.name()) {
                let mut found = Found::default();
                traffic::nameless(&mut found, &self.traffic, workload, &pods);
                diagnoses.extend(found.finish(runs, of_pods));
            }
        }
        diagnoses
    }

    /// The events about object `kind`/`name`, in the order given.
    fn events_about(&self, kind: &str, name: &str) -> &[&'a Event] {
        self.events
            .get(kind)
            .and_then(|by_name| by_name.get(name))
            .map_or(&[], Vec::as_slice)
    }

    /// The first pod called `name`; one without a name has none.
    fn pod(&self, name: &str) -> Option<&'a Pod> {
        self.pods
            .get(name)?
            .iter()
            .map(|&(_, pod)| pod)
            .find(|pod| pod.metadata.name.is_some())
    }

    /// The snapshot's pods that `service` lists, in the snapshot's order.
    fn pods_of(&self, service: &Service) -> Vec<&'a Pod> {
        let names: BTreeSet<&str> = service.pods.iter().map(|p| p.name.as_str()).collect();
        let mut pods: Vec<(usize, &Pod)> = names
            .into_iter()
            .filter_map(|name| self.pods.get(name))
            .flatten()
            .copied()
            .collect();
        pods.sort_by_key(|&(position, _)| position);
        pods.into_iter().map(|(_, pod)| pod).collect()
    }

    /// The Job that owns pod `name`: a Job's run, or a CronJob's.
    fn job_of(&self, name: &str) -> Option<&'a Job> {
        let owner = zeabur_graph::OwnerGraph::references(&self.pod(name)?.metadata)
            .iter()
            .find(|o| owned_by::<Job>(o))?;
        self.jobs.get(owner.name.as_str()).copied()
    }
}

/// What one pod's container shows, gathered across pods by kind, container and sentence.
#[derive(Default)]
struct Found {
    by_key: BTreeMap<(DiagnosisKind, String, String), Gathered>,
    /// Runs of a Job or CronJob that succeeded, by container, for "a later run passed".
    succeeded: BTreeMap<String, Option<Timestamp>>,
}

struct Gathered {
    /// As its newest occurrence tells it.
    told: Diagnosis,
    pods: BTreeSet<String>,
    evidence: BTreeSet<Evidence>,
    last: Option<Timestamp>,
}

impl Found {
    fn add(
        &mut self,
        container: &str,
        pod: &str,
        told: Diagnosis,
        evidence: Vec<Evidence>,
        when: Option<Timestamp>,
    ) {
        let entry = self
            .by_key
            .entry((told.kind, container.to_owned(), told.cause.key.clone()))
            .or_insert_with(|| Gathered {
                told: told.clone(),
                pods: BTreeSet::new(),
                evidence: BTreeSet::new(),
                last: when,
            });
        if !pod.is_empty() {
            entry.pods.insert(pod.to_owned());
        }
        entry.evidence.extend(evidence);
        // The newest occurrence names the values (restarts, exit code, output).
        if when >= entry.last {
            entry.told = told;
            entry.last = when;
        }
    }

    fn finish(self, runs: bool, severity: DiagnosisSeverity) -> Vec<Diagnosis> {
        let succeeded = self.succeeded;
        self.by_key
            .into_iter()
            .filter(|((kind, container, _), gathered)| {
                // A Job or CronJob whose newest run of this container passed is not failing.
                !(runs
                    && *kind == DiagnosisKind::RunFailed
                    && succeeded
                        .get(container)
                        .is_some_and(|passed| *passed > gathered.last))
            })
            .map(|((_, container, _), gathered)| Diagnosis {
                severity,
                container,
                pods: gathered.pods.into_iter().collect(),
                evidence: gathered.evidence.into_iter().collect(),
                last_seen_at: gathered.last,
                ..gathered.told
            })
            .collect()
    }
}

/// The port that `diagnosis` says a readiness probe was refused on. Its cause holds the probe's
/// output as the kubelet writes it, such as
/// `dial tcp 10.42.0.7:8080: connect: connection refused`.
#[must_use]
pub fn refused_port(diagnosis: &Diagnosis) -> Option<u16> {
    if diagnosis.reason != Some(DiagnosisReason::Readiness) {
        return None;
    }
    let output = diagnosis.cause.params.get("output")?;
    let (before, _) = output.split_once(": connect: connection refused")?;
    before.rsplit_once(':')?.1.parse().ok()
}

fn recent(when: Option<Timestamp>, now: Option<Timestamp>) -> bool {
    match (when, now) {
        (Some(when), Some(now)) => now.duration_since(when) <= RECENT,
        _ => true,
    }
}

fn status_field(pod: &PodSummary, status: &ContainerStatusSummary, rest: &str) -> ObjectReference {
    let list = if status.init {
        "initContainerStatuses"
    } else {
        "containerStatuses"
    };
    ObjectReference::field(
        "Pod",
        &pod.name,
        format!("status.{list}[name={}].{rest}", status.name),
    )
}

// ── Image pull ──────────────────────────────────────────────────────────────────────────────────

/// Why an image cannot be pulled, read from the kubelet's and the runtime's words. Registries
/// word their errors differently, so anything unrecognised is `unknown` rather than a guess.
fn pull_class(reason: &str, text: &str) -> &'static str {
    let text = text.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| text.contains(n));
    if reason == "InvalidImageName" {
        "invalidName"
    } else if has(&["toomanyrequests", "429 too many", "rate limit"]) {
        "rateLimited"
    } else if has(&[
        "unauthorized",
        "authentication required",
        "401 unauthorized",
        "403 forbidden",
        "access denied",
        "denied:",
    ]) {
        "unauthorized"
    } else if has(&[
        "not found",
        "manifest unknown",
        "404 not found",
        "name unknown",
    ]) {
        "notFound"
    } else if has(&[
        "no such host",
        "i/o timeout",
        "connection refused",
        "dial tcp",
        "tls handshake timeout",
    ]) {
        "unreachable"
    } else {
        "unknown"
    }
}

fn image_pull(
    found: &mut Found,
    pod: &PodSummary,
    status: &ContainerStatusSummary,
    image: Option<&str>,
    events: &[&Event],
) {
    let Some(waiting) = &status.waiting else {
        return;
    };
    let reason = waiting.reason.as_deref().unwrap_or_default();
    if !matches!(
        reason,
        "ErrImagePull" | "ImagePullBackOff" | "InvalidImageName" | "ErrImageNeverPull"
    ) {
        return;
    }
    let pulls: Vec<&&Event> = events
        .iter()
        .filter(|e| {
            e.kind == "Warning"
                && e.reason == "Failed"
                && e.container().is_none_or(|c| c == status.name)
                && e.note.to_ascii_lowercase().contains("pull")
        })
        .collect();
    let text = pulls
        .iter()
        .map(|e| e.note.as_str())
        .chain(waiting.message.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    let class = pull_class(reason, &text);
    let mut cause =
        Message::new(&format!("diagnosis.imagePull.cause.{class}")).with("container", &status.name);
    if let Some(image) = image {
        cause = cause.with("image", image);
    }
    let fix =
        Message::new(&format!("diagnosis.imagePull.fix.{class}")).with("container", &status.name);
    let why = Message::new("diagnosis.imagePull.why").with("container", &status.name);
    let mut told = diagnosis(DiagnosisKind::ImagePull, (cause, why, fix));
    let upstream = match class {
        "rateLimited" | "unknown" => Some(Fixer::You),
        "unreachable" => Some(Fixer::ClusterAdmin),
        _ => None,
    };
    if let Some(fixer) = upstream {
        told.fault = Fault {
            component: image.map(|image| split_domain(image).0.to_owned()),
            ..Fault::new(FaultLayer::Upstream, fixer)
        };
    }
    let mut evidence: Vec<Evidence> = vec![status_field(pod, status, "state.waiting").into()];
    evidence.extend(pulls.iter().map(|e| e.origin.clone().into()));
    let when = pulls.iter().filter_map(|e| e.last_seen).max();
    found.add(&status.name, &pod.name, told, evidence, when);
}

// ── Crash loop and out of memory ────────────────────────────────────────────────────────────────

/// The sentence for a run that ended with `code`, by what the code means.
const fn exit_variant(code: i32) -> &'static str {
    match code {
        0 => "exitsZero",
        126 => "notExecutable",
        127 => "commandNotFound",
        137 => "killed",
        143 => "terminated",
        _ => "exitCode",
    }
}

/// What to do about a run that ended as `variant`; `logs` where its own logs hold the error (a
/// crash loop's are those of the run before the restart, a task's those of the run that failed).
fn exit_fix(variant: &str, logs: &'static str) -> &'static str {
    match variant {
        "exitsZero" => "diagnosis.crashLoop.fix.exitsZero",
        "notExecutable" | "commandNotFound" => "diagnosis.crashLoop.fix.command",
        "killed" => "diagnosis.crashLoop.fix.killed",
        "terminated" => "diagnosis.crashLoop.fix.terminated",
        _ => logs,
    }
}

/// The diagnosis of a program that ended as `variant`. Its own error and a signal do not say why.
fn ended(kind: DiagnosisKind, variant: &str, sentences: (Message, Message, Message)) -> Diagnosis {
    let mut told = diagnosis(kind, sentences);
    told.cause_unknown = matches!(variant, "exitCode" | "killed" | "terminated");
    if variant == "exitCode" {
        told.fault = Fault::new(FaultLayer::Code, Fixer::You);
    }
    told
}

fn memory_limit<'a>(service: &'a Service, container: &str) -> Option<&'a str> {
    service
        .containers
        .iter()
        .find(|c| c.name == container)
        .and_then(|c| c.resources.as_ref())
        .and_then(|r| r.limits.get("memory"))
}

fn out_of_memory(
    found: &mut Found,
    limit: Option<&str>,
    pod: &PodSummary,
    status: &ContainerStatusSummary,
    field: &str,
    termination: &ContainerTermination,
) {
    // Without a limit the node itself ran out of memory; the sentences differ.
    let variant = if limit.is_some() { "limit" } else { "noLimit" };
    let sentence = |part: &str| {
        let message = Message::new(&format!("diagnosis.outOfMemory.{part}.{variant}"))
            .with("container", &status.name);
        match limit {
            Some(limit) => message.with("limit", limit),
            None => message,
        }
    };
    let (cause, why, fix) = (sentence("cause"), sentence("why"), sentence("fix"));
    let fix = fix.with("restarts", status.restarts.to_string());
    let mut told = diagnosis(DiagnosisKind::OutOfMemory, (cause, why, fix));
    if limit.is_none() {
        told.fault = Fault::new(FaultLayer::Cluster, Fixer::You);
    }
    found.add(
        &status.name,
        &pod.name,
        told,
        vec![
            status_field(pod, status, &format!("{field}.reason"))
                .with_value(termination.reason.clone().unwrap_or_default()),
        ],
        termination.finished_at,
    );
}

/// A container the kubelet backs off restarting (see [`zeabur_graph::crash_looping`]); a single
/// out-of-memory kill is reported on its own.
fn crash_loop(
    found: &mut Found,
    service: &Service,
    pod: &PodSummary,
    status: &ContainerStatusSummary,
    now: Option<Timestamp>,
) {
    if let Some(terminated) = &status.terminated
        && terminated.out_of_memory
    {
        out_of_memory(
            found,
            memory_limit(service, &status.name),
            pod,
            status,
            "state.terminated",
            terminated,
        );
        return;
    }
    let Some(last) = &status.last_termination else {
        return;
    };
    let backing_off = status
        .waiting
        .as_ref()
        .is_some_and(|w| w.reason.as_deref() == Some("CrashLoopBackOff"));
    let when = last.finished_at;
    if status.restarts < 1 {
        return;
    }
    if last.out_of_memory {
        if backing_off || !status.ready || recent(when, now) {
            out_of_memory(
                found,
                memory_limit(service, &status.name),
                pod,
                status,
                "lastState.terminated",
                last,
            );
        }
        return;
    }
    if !zeabur_graph::crash_looping(status, now) {
        return;
    }
    let variant = exit_variant(last.exit_code);
    let mut cause = Message::new(&format!("diagnosis.crashLoop.cause.{variant}"))
        .with("container", &status.name)
        .with("restarts", status.restarts.to_string())
        .with("exitCode", last.exit_code.to_string());
    if let Some(reason) = &last.reason {
        cause = cause.with("reason", reason);
    }
    let fix = Message::new(exit_fix(variant, "diagnosis.crashLoop.fix.logs"))
        .with("container", &status.name);
    // The kubelet backs off a clean exit too [k8s-container-restarts]; only the wording differs.
    let why = if variant == "exitsZero" {
        Message::new("diagnosis.crashLoop.why.exitsZero")
    } else {
        Message::new("diagnosis.crashLoop.why.backOff")
    }
    .with("container", &status.name)
    .with("restarts", status.restarts.to_string());
    found.add(
        &status.name,
        &pod.name,
        ended(DiagnosisKind::CrashLoop, variant, (cause, why, fix)),
        vec![
            status_field(pod, status, "lastState.terminated.exitCode")
                .with_value(last.exit_code.to_string()),
        ],
        when,
    );
}

/// Whether `job` stopped retrying: its `Failed` condition with reason `BackoffLimitExceeded`
/// [k8s-job-backoff].
///
/// [k8s-job-backoff]: https://kubernetes.io/docs/concepts/workloads/controllers/job/#pod-backoff-failure-policy
fn gave_up(job: &Job) -> bool {
    job.status
        .iter()
        .flat_map(|s| s.conditions.iter().flatten())
        .any(|c| {
            c.type_ == "Failed"
                && c.status == "True"
                && c.reason.as_deref() == Some("BackoffLimitExceeded")
        })
}

/// A Job's or CronJob's run that ended with a non-zero code. Runs are not restarted in place
/// (or only with `OnFailure`), so the current termination is read, then the previous one. When
/// the Job has given up, `why` says so with its `backoffLimit`, the retries it allows
/// (kube-apiserver fills in 6 when a Job sets none).
fn run_failed(
    found: &mut Found,
    pod: &PodSummary,
    status: &ContainerStatusSummary,
    job: Option<&Job>,
    failure: Option<&JobFailure<'_>>,
) {
    let (field, termination) = match (&status.terminated, &status.last_termination) {
        (Some(t), _) => ("state.terminated", t),
        (None, Some(t)) => ("lastState.terminated", t),
        (None, None) => return,
    };
    let when = termination.finished_at;
    if termination.exit_code == 0 {
        let passed = found.succeeded.entry(status.name.clone()).or_insert(when);
        *passed = (*passed).max(when);
        return;
    }
    if termination.out_of_memory {
        out_of_memory(found, None, pod, status, field, termination);
        return;
    }
    let variant = exit_variant(termination.exit_code);
    let mut cause = Message::new(&format!("diagnosis.runFailed.cause.{variant}"))
        .with("container", &status.name)
        .with("exitCode", termination.exit_code.to_string());
    if let Some(reason) = &termination.reason {
        cause = cause.with("reason", reason);
    }
    let fix = Message::new(exit_fix(variant, "diagnosis.runFailed.fix.logs"))
        .with("container", &status.name);
    let gave_up = job.is_some_and(gave_up);
    let mut why = Message::new(if gave_up {
        "diagnosis.runFailed.why.gaveUp"
    } else {
        "diagnosis.runFailed.why.exitCode"
    })
    .with("container", &status.name)
    .with("exitCode", termination.exit_code.to_string());
    if let Some(output) = termination.message.as_deref().filter(|m| !m.is_empty()) {
        why = why.with("output", truncate(output));
    }
    let mut evidence = vec![
        status_field(pod, status, &format!("{field}.exitCode"))
            .with_value(termination.exit_code.to_string()),
    ];
    if let Some(failure) = failure {
        why = failure.says(why);
        evidence.extend(failure.evidence());
    }
    if let Some(job) = job {
        let name = job.metadata.name.as_deref().unwrap_or_default();
        if let Some(limit) = job.spec.as_ref().and_then(|s| s.backoff_limit) {
            why = why.with("backoffLimit", limit.to_string());
            cause = cause.with("backoffLimit", limit.to_string());
            evidence.push(
                ObjectReference::field("Job", name, "spec.backoffLimit".to_owned())
                    .with_value(limit.to_string()),
            );
        }
        if gave_up {
            evidence.push(
                ObjectReference::field("Job", name, "status.conditions[type=Failed]".to_owned())
                    .with_value("BackoffLimitExceeded"),
            );
        }
    }
    found.add(
        &status.name,
        &pod.name,
        ended(DiagnosisKind::RunFailed, variant, (cause, why, fix)),
        evidence,
        when,
    );
}

// ── Probes ──────────────────────────────────────────────────────────────────────────────────────

/// Which probe an `Unhealthy` note is about and what it printed. The kubelet writes
/// "Liveness probe failed: …" followed by the probe's output (or "errored" when the probe could
/// not run).
fn probe_note(note: &str) -> Option<(&'static str, &str)> {
    for (prefix, probe) in [
        ("Liveness probe", "liveness"),
        ("Readiness probe", "readiness"),
        ("Startup probe", "startup"),
    ] {
        if let Some(rest) = note.strip_prefix(prefix) {
            let output = rest.split_once(':').map_or("", |(_, output)| output).trim();
            return Some((probe, output));
        }
    }
    None
}

fn truncate(text: &str) -> String {
    match text.char_indices().nth(OUTPUT_LIMIT) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or(text)),
        None => text.to_owned(),
    }
}

/// How often a probe runs when `periodSeconds` is unset [k8s-probe].
///
/// [k8s-probe]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/#lifecycle-1
const PROBE_PERIOD: i32 = 10;

/// How many failures in a row fail a probe when `failureThreshold` is unset [k8s-probe].
///
/// [k8s-probe]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/#lifecycle-1
const PROBE_THRESHOLD: i32 = 3;

/// The `probe` (`liveness`, `readiness`, `startup`) of `container` in `spec`.
fn probe_of<'s>(spec: &'s PodSpec, container: &str, probe: &str) -> Option<&'s Probe> {
    let container = spec
        .containers
        .iter()
        .chain(spec.init_containers.iter().flatten())
        .find(|c| c.name == container)?;
    match probe {
        "liveness" => container.liveness_probe.as_ref(),
        "readiness" => container.readiness_probe.as_ref(),
        "startup" => container.startup_probe.as_ref(),
        _ => None,
    }
}

/// `why` with the probe's period and failure threshold, and whether each is the default
/// ([`PROBE_PERIOD`], [`PROBE_THRESHOLD`]); the kubelet acts after `failureThreshold`
/// failures in a row, one every `periodSeconds` [k8s-configure-probes].
///
/// [k8s-configure-probes]: https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/#configure-probes
fn with_timing(why: Message, probe: &Probe) -> Message {
    let period = probe.period_seconds;
    let threshold = probe.failure_threshold;
    let (every, times) = (
        period.unwrap_or(PROBE_PERIOD),
        threshold.unwrap_or(PROBE_THRESHOLD),
    );
    why.with("period", every.to_string())
        .with("periodDefault", period.is_none().to_string())
        .with("threshold", times.to_string())
        .with("thresholdDefault", threshold.is_none().to_string())
        .with("total", (i64::from(every) * i64::from(times)).to_string())
}

/// When `pod` last became Ready, while it is Ready: its `Ready` condition's
/// `lastTransitionTime`.
fn ready_since(pod: &Pod) -> Option<Timestamp> {
    pod.status
        .as_ref()?
        .conditions
        .iter()
        .flatten()
        .find(|c| c.type_ == "Ready" && c.status == "True")?
        .last_transition_time
        .as_ref()
        .map(|t| t.0)
}

/// Whether an event about a pod, seen at `seen`, is from before the pod became Ready at `since`.
///
/// Such an event is the pod's start-up, not its state. `lastTransitionTime` has whole seconds,
/// so an event within that second counts as before.
fn before_ready(seen: Option<Timestamp>, since: Option<Timestamp>) -> bool {
    since.is_some_and(|since| seen.is_none_or(|seen| seen.as_second() <= since.as_second()))
}

fn probe_failures(
    found: &mut Found,
    pod: &PodSummary,
    spec: Option<&PodSpec>,
    events: &[&Event],
    now: Option<Timestamp>,
) {
    for event in events {
        if event.reason != "Unhealthy" || !recent(event.last_seen, now) {
            continue;
        }
        let Some((probe, output)) = probe_note(&event.note) else {
            continue;
        };
        let container = event
            .container()
            .map(str::to_owned)
            .or_else(|| (pod.containers.len() == 1).then(|| pod.containers.concat()))
            .unwrap_or_default();
        let cause = Message::new(&format!("diagnosis.probeFailure.cause.{probe}"))
            .with("container", &container)
            .with("count", event.count.to_string())
            .with("output", truncate(output));
        let fix = Message::new(&format!("diagnosis.probeFailure.fix.{probe}"))
            .with("container", &container);
        let why = Message::new(&format!("diagnosis.probeFailure.why.{probe}"))
            .with("container", &container);
        // Without the spec the sentence says only what the probe does, not when.
        let why = match spec.and_then(|spec| probe_of(spec, &container, probe)) {
            Some(read) => with_timing(why, read),
            None => why,
        };
        found.add(
            &container,
            &pod.name,
            Diagnosis {
                reason: (probe == "readiness").then_some(DiagnosisReason::Readiness),
                ..diagnosis(DiagnosisKind::ProbeFailure, (cause, why, fix))
            },
            vec![event.origin.clone().into()],
            event.last_seen,
        );
    }
}

// ── Configuration ───────────────────────────────────────────────────────────────────────────────

/// What a `CreateContainerConfigError` message names as missing: the kind (`Secret`,
/// `ConfigMap`), its name, and the key when the object exists without it. The kubelet writes
/// `secret "db" not found` and `couldn't find key PASSWORD in Secret shop/db`.
fn missing_config(message: &str) -> Option<(&'static str, &str, Option<&str>)> {
    if let Some(rest) = message.strip_prefix("couldn't find key ") {
        let (key, rest) = rest.split_once(" in ")?;
        let (kind, object) = rest.split_once(' ')?;
        let kind = match kind {
            "Secret" => "Secret",
            "ConfigMap" => "ConfigMap",
            _ => return None,
        };
        let name = object.rsplit_once('/').map_or(object, |(_, name)| name);
        return Some((kind, name.trim(), Some(key)));
    }
    let (kind, rest) = [
        ("Secret", "secret \""),
        ("Secret", "secrets \""),
        ("ConfigMap", "configmap \""),
        ("ConfigMap", "configmaps \""),
    ]
    .into_iter()
    .find_map(|(kind, prefix)| Some((kind, message.strip_prefix(prefix)?)))?;
    let (name, _) = rest.split_once('"')?;
    Some((kind, name, None))
}

/// A container waiting in `CreateContainerConfigError`; returns the object it names as
/// missing, kind and name.
fn config_missing(
    found: &mut Found,
    pod: &PodSummary,
    status: &ContainerStatusSummary,
) -> Option<(&'static str, String)> {
    let waiting = status.waiting.as_ref()?;
    if waiting.reason.as_deref() != Some("CreateContainerConfigError")
        || waiting.message.as_deref().is_some_and(is_non_root_check)
    {
        return None;
    }
    let missing = waiting.message.as_deref().and_then(missing_config);
    let variant = match missing {
        Some((_, _, Some(_))) => "key",
        Some((_, _, None)) => "object",
        None => "unknown",
    };
    let sentence = |part: &str| {
        let mut message = Message::new(&format!("diagnosis.configMissing.{part}.{variant}"))
            .with("container", &status.name);
        if let Some((kind, name, key)) = missing {
            message = message.with("object", kind).with("name", name);
            if let Some(key) = key {
                message = message.with("key", key);
            }
        }
        message
    };
    let why = Message::new("diagnosis.configMissing.why").with("container", &status.name);
    let mut evidence: Vec<Evidence> = vec![status_field(pod, status, "state.waiting").into()];
    if let Some((kind, name, _)) = missing {
        evidence.push(ObjectReference::object(kind, name).into());
    }
    found.add(
        &status.name,
        &pod.name,
        diagnosis(
            DiagnosisKind::ConfigMissing,
            (sentence("cause"), why, sentence("fix")),
        ),
        evidence,
        None,
    );
    missing.map(|(kind, name, _)| (kind, name.to_owned()))
}

/// What a `FailedMount` note names: the volume, and the Secret or ConfigMap that does not
/// exist. The kubelet writes `MountVolume.SetUp failed for volume "v" : secret "db" not found`
/// [k8s-operation-generator]; the not-found part is the Secret or ConfigMap manager's, whose
/// resource is `secret` or `configmap` [k8s-configmap-manager], as [`missing_config`] reads it.
///
/// [k8s-operation-generator]: https://github.com/kubernetes/kubernetes/blob/master/pkg/volume/util/operationexecutor/operation_generator.go
/// [k8s-configmap-manager]: https://github.com/kubernetes/kubernetes/blob/master/pkg/kubelet/configmap/configmap_manager.go
fn missing_volume(note: &str) -> Option<(&str, &'static str, &str)> {
    let rest = note.strip_prefix("MountVolume.SetUp failed for volume \"")?;
    let (volume, rest) = rest.split_once('"')?;
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    match missing_config(rest)? {
        (kind, name, None) => Some((volume, kind, name)),
        (_, _, Some(_)) => None,
    }
}

/// A volume from a Secret or ConfigMap that does not exist: the pod's containers wait in
/// `ContainerCreating` and only a recent `FailedMount` event says why. An object a
/// `CreateContainerConfigError` in the same pod already names (`already`) is not said twice.
fn volume_missing(
    found: &mut Found,
    pod: &PodSummary,
    events: &[&Event],
    already: &BTreeSet<(&'static str, String)>,
    now: Option<Timestamp>,
) {
    for event in events {
        if event.reason != "FailedMount" || !recent(event.last_seen, now) {
            continue;
        }
        let Some((volume, kind, name)) = missing_volume(&event.note) else {
            continue;
        };
        if already.contains(&(kind, name.to_owned())) {
            continue;
        }
        // The event is about the pod; it names a container only when the pod has one.
        let container = if pod.containers.len() == 1 {
            pod.containers.concat()
        } else {
            String::new()
        };
        let sentence = |key: &str| {
            let message = Message::new(key)
                .with("volume", volume)
                .with("object", kind)
                .with("name", name);
            if container.is_empty() {
                message.with("pod", &pod.name)
            } else {
                message.with("container", &container)
            }
        };
        let sentences = (
            sentence("diagnosis.configMissing.cause.volume"),
            sentence("diagnosis.configMissing.why.volume"),
            sentence("diagnosis.configMissing.fix.volume"),
        );
        found.add(
            &container,
            &pod.name,
            Diagnosis {
                remedy: Remedy::SetStorage,
                ..diagnosis(DiagnosisKind::ConfigMissing, sentences)
            },
            vec![
                event.origin.clone().into(),
                ObjectReference::object(kind, name).into(),
            ],
            event.last_seen,
        );
    }
}

// ── Scheduling and quota ────────────────────────────────────────────────────────────────────────

/// What the scheduler says is short, from its message.
///
/// From "0/3 nodes are available: 3 Insufficient cpu.": `claimMissing` or `claimUnbound` (a
/// volume claim the pod mounts), `cpu`, `memory`, `placement` (taints, affinity, selectors), or
/// `other`.
#[must_use]
pub fn shortage(message: &str) -> &'static str {
    if missing_claim(message).is_some() {
        "claimMissing"
    } else if message.contains("unbound immediate PersistentVolumeClaims") {
        "claimUnbound"
    } else if message.contains("Insufficient cpu") {
        "cpu"
    } else if message.contains("Insufficient memory") {
        "memory"
    } else if ["taint", "affinity", "selector"]
        .iter()
        .any(|word| message.contains(word))
    {
        "placement"
    } else {
        "other"
    }
}

/// The claim a scheduler message says does not exist (`persistentvolumeclaim "data" not found`).
#[must_use]
pub fn missing_claim(message: &str) -> Option<&str> {
    let (_, rest) = message.split_once("persistentvolumeclaim \"")?;
    let (name, rest) = rest.split_once('"')?;
    rest.trim_start().starts_with("not found").then_some(name)
}

/// The pods of `service` that wait for a node; `pods` are the snapshot's pods it lists.
fn unschedulable<'a>(found: &mut Found, service: &Service, pods: impl Iterator<Item = &'a Pod>) {
    let name = &service.workload.name;
    for pod in pods {
        let pod_name = pod.metadata.name.as_deref().unwrap_or_default();
        let Some(condition) = pod
            .status
            .iter()
            .flat_map(|s| s.conditions.iter().flatten())
            .find(|c| {
                c.type_ == "PodScheduled"
                    && c.status == "False"
                    && c.reason.as_deref() == Some("Unschedulable")
            })
        else {
            continue;
        };
        let message = condition.message.as_deref().unwrap_or_default();
        let variant = shortage(message);
        let claim = missing_claim(message).unwrap_or_default();
        let cause = Message::new(&format!("diagnosis.unschedulable.cause.{variant}"))
            .with("service", name)
            .with("claim", claim);
        let why = if variant.starts_with("claim") {
            Message::new("diagnosis.unschedulable.whyClaim")
        } else {
            Message::new("diagnosis.unschedulable.why")
        }
        .with("message", message);
        let fix = Message::new(&format!("diagnosis.unschedulable.fix.{variant}"))
            .with("service", name)
            .with("claim", claim);
        let mut told = diagnosis(DiagnosisKind::Unschedulable, (cause, why, fix));
        match variant {
            "cpu" | "memory" => told.remedy = Remedy::SetRequests,
            "placement" | "claimMissing" => {
                told.fault = Fault::new(FaultLayer::Configuration, Fixer::You);
            }
            _ => {}
        }
        found.add(
            "",
            pod_name,
            told,
            vec![
                ObjectReference::field(
                    "Pod",
                    pod_name,
                    "status.conditions[type=PodScheduled]".to_owned(),
                )
                .into(),
            ],
            condition.last_transition_time.as_ref().map(|t| t.0),
        );
    }
}

/// What the quota admission plugin writes before the quota's name [k8s-quota-admission].
///
/// [k8s-quota-admission]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/admission/plugin/resourcequota/controller.go
const QUOTA_EXCEEDED: &str = "exceeded quota: ";

/// The quota a refusal to create pods names.
fn quota_of(message: &str) -> Option<&str> {
    let (_, rest) = message.split_once(QUOTA_EXCEEDED)?;
    let name = rest.split(',').next()?.trim();
    (!name.is_empty()).then_some(name)
}

/// A quota that refuses the workload's pods; `events` are those about the workload.
fn quota_blocked(found: &mut Found, workload: Workload<'_>, events: &[&Event]) {
    let (kind, name) = (workload.kind().as_str(), workload.name());
    let mut add = |message: &str, evidence: ObjectReference, when: Option<Timestamp>| {
        let Some(quota) = quota_of(message) else {
            return;
        };
        let cause = Message::new("diagnosis.quotaBlocked.cause")
            .with("service", name)
            .with("quota", quota);
        let why = Message::new("diagnosis.quotaBlocked.why").with("quota", quota);
        let fix = Message::new("diagnosis.quotaBlocked.fix")
            .with("service", name)
            .with("quota", quota);
        found.add(
            "",
            "",
            diagnosis(DiagnosisKind::QuotaBlocked, (cause, why, fix)),
            vec![
                evidence.into(),
                ObjectReference::object("ResourceQuota", quota).into(),
            ],
            when,
        );
    };
    if let Some(condition) = replica_failure(workload) {
        add(
            condition.message.as_deref().unwrap_or_default(),
            ObjectReference::field(
                kind,
                name,
                "status.conditions[type=ReplicaFailure]".to_owned(),
            ),
            condition.last_update_time.as_ref().map(|t| t.0),
        );
    }
    for event in events.iter().filter(|e| e.reason == "FailedCreate") {
        add(&event.note, event.origin.clone(), event.last_seen);
    }
}

// ── Pod Security ────────────────────────────────────────────────────────────────────────────────

/// Whether a `CreateContainerConfigError` message is the kubelet's `runAsNonRoot` check
/// [k8s-kuberuntime-security]: `container has runAsNonRoot and image will run as root` or
/// `… image has non-numeric user (nginx), cannot verify user is non-root`.
///
/// [k8s-kuberuntime-security]: https://github.com/kubernetes/kubernetes/blob/master/pkg/kubelet/kuberuntime/security_context_others.go
fn is_non_root_check(message: &str) -> bool {
    message.contains("container has runAsNonRoot")
}

/// A container the kubelet does not start because it must not run as root and its image
/// would, or names its user so the kubelet cannot tell.
fn runs_as_root(found: &mut Found, pod: &PodSummary, status: &ContainerStatusSummary) {
    let Some(waiting) = status.waiting.as_ref() else {
        return;
    };
    let message = waiting.message.as_deref().unwrap_or_default();
    if waiting.reason.as_deref() != Some("CreateContainerConfigError")
        || !is_non_root_check(message)
    {
        return;
    }
    let (cause, fix) = if message.contains("non-numeric user") {
        ("nonNumericUser", "numericUser")
    } else {
        ("runsAsRoot", "compatible")
    };
    let sentence = |key: &str| Message::new(key).with("container", &status.name);
    let sentences = (
        sentence(&format!("diagnosis.podSecurity.cause.{cause}")),
        sentence("diagnosis.podSecurity.why.runAsNonRoot"),
        sentence(&format!("diagnosis.podSecurity.fix.{fix}")),
    );
    found.add(
        &status.name,
        &pod.name,
        diagnosis(DiagnosisKind::PodSecurity, sentences),
        vec![status_field(pod, status, "state.waiting").into()],
        None,
    );
}

/// What Pod Security admission writes when it refuses a pod [k8s-psa-admission]:
/// `violates PodSecurity "restricted:latest": allowPrivilegeEscalation != false (…), …`. Returns
/// the level and what the pod breaks.
///
/// [k8s-psa-admission]: https://github.com/kubernetes/pod-security-admission/blob/master/admission/admission.go
fn pod_security_of(message: &str) -> Option<(&str, &str)> {
    let (_, rest) = message.split_once("violates PodSecurity \"")?;
    let (level, rest) = rest.split_once('"')?;
    let level = level.split(':').next()?;
    let breaks = rest.trim_start_matches(':').trim();
    (!level.is_empty()).then_some((level, breaks))
}

/// Pod Security admission refusing the workload's pods; `events` are those about the workload.
fn pod_security_refused(found: &mut Found, workload: Workload<'_>, events: &[&Event]) {
    let name = workload.name();
    let mut add = |message: &str, evidence: ObjectReference, when: Option<Timestamp>| {
        let Some((level, breaks)) = pod_security_of(message) else {
            return;
        };
        let cause = Message::new("diagnosis.podSecurity.cause.refused")
            .with("service", name)
            .with("level", level);
        let why = Message::new("diagnosis.podSecurity.why.refused")
            .with("level", level)
            .with("breaks", truncate(breaks));
        let fix = if level == "restricted" {
            Message::new("diagnosis.podSecurity.fix.strict")
        } else {
            Message::new("diagnosis.podSecurity.fix.privileged").with("level", level)
        };
        let mut told = diagnosis(DiagnosisKind::PodSecurity, (cause, why, fix));
        if level != "restricted" {
            told.fault = Fault::new(FaultLayer::Configuration, Fixer::ClusterAdmin);
            told.remedy = Remedy::EditObject;
        }
        found.add("", "", told, vec![evidence.into()], when);
    };
    if let Some(condition) = replica_failure(workload) {
        add(
            condition.message.as_deref().unwrap_or_default(),
            ObjectReference::field(
                "Deployment",
                name,
                "status.conditions[type=ReplicaFailure]".to_owned(),
            ),
            condition.last_update_time.as_ref().map(|t| t.0),
        );
    }
    for event in events.iter().filter(|e| e.reason == "FailedCreate") {
        add(&event.note, event.origin.clone(), event.last_seen);
    }
}

// ── The fallback ────────────────────────────────────────────────────────────────────────────────

/// What was seen of a pod nothing else explains: the first of its containers that waits or
/// stopped with a reason, else its phase. Returns the variant, the container and the reason.
fn seen(pod: &PodSummary) -> (&'static str, Option<&str>, Option<&str>) {
    let main = || pod.container_statuses.iter().filter(|c| !c.ready);
    if let Some((status, reason)) = main().find_map(|c| {
        let reason = c.waiting.as_ref()?.reason.as_deref()?;
        Some((c, reason))
    }) {
        return ("waiting", Some(&status.name), Some(reason));
    }
    if let Some((status, reason)) = main().find_map(|c| {
        let reason = c.terminated.as_ref()?.reason.as_deref()?;
        Some((c, reason))
    }) {
        return ("terminated", Some(&status.name), Some(reason));
    }
    match pod.phase.as_str() {
        "Pending" => ("pending", None, None),
        "Running" if !pod.ready => ("notReady", main().next().map(|c| c.name.as_str()), None),
        _ => ("phase", None, None),
    }
}

/// The readiness check of `container` as one could type it: `HTTP GET :80/healthz`,
/// `TCP :5432`, `gRPC :9090` or `exec`.
fn readiness(spec: &PodSpec, container: &str) -> Option<String> {
    let probe = probe_of(spec, container, "readiness")?;
    let port = |port: &k8s_openapi::apimachinery::pkg::util::intstr::IntOrString| match port {
        k8s_openapi::apimachinery::pkg::util::intstr::IntOrString::Int(n) => n.to_string(),
        k8s_openapi::apimachinery::pkg::util::intstr::IntOrString::String(name) => name.clone(),
    };
    if let Some(http) = &probe.http_get {
        return Some(format!(
            "HTTP GET :{}{}",
            port(&http.port),
            http.path.as_deref().unwrap_or("/")
        ));
    }
    if let Some(tcp) = &probe.tcp_socket {
        return Some(format!("TCP :{}", port(&tcp.port)));
    }
    if let Some(grpc) = &probe.grpc {
        return Some(format!("gRPC :{}", grpc.port));
    }
    probe.exec.as_ref().map(|_| "exec".to_owned())
}

/// The Deployment's `ReplicaFailure` condition while it is `True`: its ReplicaSet cannot create or
/// delete a pod.
fn replica_failure(workload: Workload<'_>) -> Option<&DeploymentCondition> {
    let Workload::Deployment(deployment) = workload else {
        return None;
    };
    let conditions = deployment.status.as_ref()?.conditions.as_deref()?;
    conditions
        .iter()
        .find(|c| c.type_ == "ReplicaFailure" && c.status == "True")
}

/// The replicas that fail, else those not ready yet; one being deleted is neither.
fn not_ready(service: &Service) -> Vec<&PodSummary> {
    let of = |health: Health| -> Vec<&PodSummary> {
        service
            .pods
            .iter()
            .filter(|pod| pod.health == health && !pod.terminating)
            .collect()
    };
    let failing = of(Health::Fail);
    if failing.is_empty() {
        of(Health::Warn)
    } else {
        failing
    }
}

/// A service with too few ready replicas that nothing else explains: what was seen of its first
/// replica that is not ready, and the newest event about that replica. With no such replica,
/// `refused` says why the controller creates none.
fn unexplained<'e, 's>(
    service: &Service,
    severity: DiagnosisSeverity,
    failure: Option<&JobFailure<'_>>,
    refused: Option<&DeploymentCondition>,
    events: impl Fn(&str) -> &'e [&'e Event],
    spec: impl Fn(&str) -> Option<&'s PodSpec>,
) -> Diagnosis {
    let name = &service.workload.name;
    let reason = service.status.reason.as_deref();
    let stuck = service.status.word == StatusWord::RolloutStuck;
    let affected = not_ready(service);
    let serving = service.pods.iter().filter(|pod| pod.ready).count();
    let first = affected.first();
    let refused = refused.filter(|_| first.is_none());
    let (variant, container, state) = match first {
        Some(pod) => seen(pod),
        None if refused.is_some() => ("replicaFailure", None, None),
        None => ("none", None, reason),
    };
    let mut cause = Message::new(&format!("diagnosis.unexplained.cause.{variant}"))
        .with("service", name)
        .with("stuck", stuck.to_string());
    let mut fix = Message::new(&format!("diagnosis.unexplained.fix.{variant}"))
        .with("service", name)
        .with("stuck", stuck.to_string());
    let mut evidence: Vec<Evidence> = affected
        .iter()
        .map(|pod| ObjectReference::field("Pod", &pod.name, "status".to_owned()).into())
        .collect();
    let mut why = Message::new("diagnosis.unexplained.why.noEvent");
    let mut last_seen = None;
    if let Some(pod) = first {
        cause = cause.with("pod", &pod.name).with("phase", &pod.phase);
        fix = fix.with("pod", &pod.name);
        if let Some(check) = container
            .filter(|_| variant == "notReady")
            .and_then(|c| Some((c, spec(&pod.name)?)))
            .and_then(|(c, spec)| readiness(spec, c))
        {
            cause = cause.with("check", check);
        }
    }
    let newest = first.and_then(|pod| {
        events(&pod.name)
            .iter()
            .max_by_key(|e| (e.kind == "Warning", e.last_seen))
    });
    if let Some(failure) = failure {
        why = failure.why("diagnosis.unexplained.why.jobFailed");
        evidence.extend(failure.evidence());
        last_seen = failure.since();
        if let Some(event) = newest {
            why = why
                .with("event", &event.reason)
                .with("note", truncate(&event.note));
            evidence.push(event.origin.clone().into());
        }
    } else if let Some(condition) = refused {
        let message = truncate(condition.message.as_deref().unwrap_or_default());
        why = Message::new("diagnosis.unexplained.why.replicaFailure").with("message", message);
        let field = "status.conditions[type=ReplicaFailure]".to_owned();
        evidence.push(ObjectReference::field("Deployment", name, field).into());
        last_seen = condition.last_update_time.as_ref().map(|t| t.0);
    } else if let Some(event) = newest {
        why = Message::new("diagnosis.unexplained.why.event")
            .with("event", &event.reason)
            .with("note", truncate(&event.note));
        evidence.push(event.origin.clone().into());
        last_seen = event.last_seen;
    }
    if let Some(container) = container {
        cause = cause.with("container", container);
    }
    if let Some(state) = state {
        cause = cause.with("reason", state);
    }
    if stuck {
        why = why.with("serving", serving.to_string());
    }
    let concrete = if failure.is_some() {
        Some((None, Message::new("diagnosis.unexplained.fix.jobFailed")))
    } else {
        concrete_fix(&why, state, name)
    };
    let cause_unknown = concrete.is_none() && refused.is_none();
    let (remedy, fix) = concrete.unwrap_or((None, fix));
    let usual = if variant == "notReady" {
        Remedy::ReadLogs
    } else {
        Remedy::ReadEvents
    };
    Diagnosis {
        remedy: remedy.unwrap_or(usual),
        reason: (variant == "none").then_some(DiagnosisReason::NothingSeen),
        severity,
        container: container.unwrap_or_default().to_owned(),
        pods: affected.iter().map(|pod| pod.name.clone()).collect(),
        cause_unknown,
        evidence,
        last_seen_at: last_seen,
        ..diagnosis(DiagnosisKind::Unexplained, (cause, why, fix))
    }
}

/// A step to take, with its cost, where the fallback's fix only says where to look: a volume
/// that the replica being replaced still holds, a container stopped for its memory, or a replica
/// that its node evicted. `why` names the newest event and `reason` the container's state. The
/// remedy is given where the step has one of its own.
fn concrete_fix(
    why: &Message,
    reason: Option<&str>,
    service: &str,
) -> Option<(Option<Remedy>, Message)> {
    let event = why.params.get("event").map(String::as_str);
    let note = why.params.get("note").map_or("", String::as_str);
    if event == Some("FailedAttachVolume")
        && (note.contains("Multi-Attach")
            || note.contains("currently attached to different node")
            || note.contains("already attached to another node"))
    {
        let fix = Message::new("diagnosis.unexplained.fix.multiAttach").with("service", service);
        return Some((Some(Remedy::EditObject), fix));
    }
    if reason == Some("OOMKilled") {
        let fix = Message::new("diagnosis.unexplained.fix.outOfMemory");
        return Some((Some(Remedy::SetMemory), fix));
    }
    if reason != Some("Evicted") && event != Some("Evicted") {
        return None;
    }
    let note = note.to_ascii_lowercase();
    let short = if ["ephemeral-storage", "nodefs", "imagefs", "disk"]
        .iter()
        .any(|word| note.contains(word))
    {
        "evictedDisk"
    } else if note.contains("memory") {
        "evictedMemory"
    } else {
        "evicted"
    };
    let fix = Message::new(&format!("diagnosis.unexplained.fix.{short}"));
    Some((None, fix))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn pull_errors_are_classified_by_their_words() {
        let cases = [
            ("InvalidImageName", "", "invalidName"),
            (
                "ErrImagePull",
                "toomanyrequests: You have reached your pull rate limit",
                "rateLimited",
            ),
            (
                "ErrImagePull",
                "failed to authorize: 401 Unauthorized",
                "unauthorized",
            ),
            (
                "ImagePullBackOff",
                "docker.io/library/nginx:nope: not found",
                "notFound",
            ),
            (
                "ErrImagePull",
                "dial tcp: lookup registry.example.test: no such host",
                "unreachable",
            ),
            ("ErrImagePull", "something new", "unknown"),
        ];
        for (reason, text, class) in cases {
            assert_eq!(pull_class(reason, text), class, "{text}");
        }
    }

    #[test]
    fn a_failed_run_points_at_its_own_logs_and_a_crash_loop_at_the_run_before() {
        let crash = "diagnosis.crashLoop.fix.logs";
        let task = "diagnosis.runFailed.fix.logs";
        assert_eq!(exit_fix(exit_variant(2), crash), crash);
        assert_eq!(exit_fix(exit_variant(1), task), task);
        assert_eq!(
            exit_fix(exit_variant(127), task),
            "diagnosis.crashLoop.fix.command"
        );
    }

    #[test]
    fn a_missing_config_is_read_from_the_kubelets_words() {
        assert_eq!(
            missing_config("secret \"db\" not found"),
            Some(("Secret", "db", None))
        );
        assert_eq!(
            missing_config("configmaps \"app\" not found"),
            Some(("ConfigMap", "app", None))
        );
        assert_eq!(
            missing_config("couldn't find key PASSWORD in Secret shop/db"),
            Some(("Secret", "db", Some("PASSWORD")))
        );
        assert_eq!(missing_config("something new"), None);
    }

    #[test]
    fn a_volume_from_a_missing_config_is_read_from_the_mount_failure() {
        // As k3s v1.36.5 reports a volume from a Secret that does not exist.
        assert_eq!(
            missing_volume(
                "MountVolume.SetUp failed for volume \"v\" : secret \"no-secret\" not found"
            ),
            Some(("v", "Secret", "no-secret"))
        );
        assert_eq!(
            missing_volume(
                "MountVolume.SetUp failed for volume \"settings\" : configmap \"app\" not found"
            ),
            Some(("settings", "ConfigMap", "app"))
        );
        assert_eq!(
            missing_volume(
                "MountVolume.SetUp failed for volume \"data\" : mount failed: exit status 32"
            ),
            None
        );
    }

    #[test]
    fn the_scheduler_message_says_what_is_short_and_a_quota_refusal_names_its_quota() {
        assert_eq!(
            shortage("0/3 nodes are available: 3 Insufficient memory."),
            "memory"
        );
        assert_eq!(
            shortage("0/1 nodes are available: 1 node(s) had untolerated taint {a: b}."),
            "placement"
        );
        assert_eq!(shortage("0/1 nodes are available."), "other");
        assert_eq!(
            shortage(
                "0/1 nodes are available: persistentvolumeclaim \"editor-data\" not found. not found"
            ),
            "claimMissing"
        );
        assert_eq!(
            missing_claim(
                "0/1 nodes are available: persistentvolumeclaim \"editor-data\" not found."
            ),
            Some("editor-data")
        );
        assert_eq!(
            shortage("0/1 nodes are available: pod has unbound immediate PersistentVolumeClaims."),
            "claimUnbound"
        );
        assert_eq!(
            quota_of("pods \"a\" is forbidden: exceeded quota: compute, requested: cpu=1"),
            Some("compute")
        );
        assert_eq!(
            quota_of("pods \"a\" is forbidden: violates PodSecurity"),
            None
        );
    }

    #[test]
    fn a_pod_security_refusal_names_its_level_and_what_the_pod_breaks() {
        assert_eq!(
            pod_security_of(
                "pods \"web-1\" is forbidden: violates PodSecurity \"restricted:latest\": \
                 runAsNonRoot != true (pod or container \"web\" must set \
                 securityContext.runAsNonRoot=true)"
            ),
            Some((
                "restricted",
                "runAsNonRoot != true (pod or container \"web\" must set \
                 securityContext.runAsNonRoot=true)"
            ))
        );
        assert_eq!(
            pod_security_of("pods \"a\" is forbidden: exceeded quota: compute"),
            None
        );
        assert!(is_non_root_check(
            "container has runAsNonRoot and image will run as root (pod: \"web-1_shop\", \
             container: web)"
        ));
        assert!(!is_non_root_check("secret \"db\" not found"));
    }

    #[test]
    fn probe_notes_name_the_probe_and_its_output() {
        assert_eq!(
            probe_note("Readiness probe failed: HTTP probe failed with statuscode: 503"),
            Some(("readiness", "HTTP probe failed with statuscode: 503"))
        );
        assert_eq!(
            probe_note("Liveness probe errored: rpc error"),
            Some(("liveness", "rpc error"))
        );
        assert_eq!(probe_note("Back-off restarting failed container"), None);
    }

    #[test]
    fn long_output_is_cut_on_a_character_boundary() {
        let long = "é".repeat(OUTPUT_LIMIT + 5);
        let cut = truncate(&long);
        assert_eq!(cut.chars().count(), OUTPUT_LIMIT + 1);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn a_refused_readiness_check_names_its_port() {
        let failed = |reason, output: &str| {
            let cause = Message::new("cause").with("output", output);
            let sentences = (cause, Message::new("why"), Message::new("fix"));
            Diagnosis {
                reason,
                ..diagnosis(DiagnosisKind::ProbeFailure, sentences)
            }
        };
        let readiness = Some(DiagnosisReason::Readiness);
        assert_eq!(
            refused_port(&failed(
                readiness,
                "Get \"http://10.42.0.7:8080/\": dial tcp 10.42.0.7:8080: connect: connection refused"
            )),
            Some(8080)
        );
        assert_eq!(
            refused_port(&failed(readiness, "HTTP probe failed with statuscode: 503")),
            None
        );
        assert_eq!(
            refused_port(&failed(
                None,
                "dial tcp 10.42.0.7:8080: connect: connection refused"
            )),
            None
        );
    }

    /// What is wrong with a Deployment `web` whose one pod has `status`.
    fn with_pod(status: &serde_json::Value) -> Diagnosis {
        let snapshot: Snapshot = {
            let mut snapshot = Snapshot {
                namespace: "shop".to_owned(),
                ..Snapshot::default()
            };
            for object in [
                json!({"apiVersion": "apps/v1", "kind": "Deployment",
                    "metadata": {"name": "web", "namespace": "shop", "uid": "web"},
                    "spec": {"selector": {"matchLabels": {"app": "web"}},
                        "template": {"metadata": {"labels": {"app": "web"}}, "spec": {"containers":
                            [{"name": "web", "image": "registry.example.test/web:1"}]}}}}),
                json!({"apiVersion": "apps/v1", "kind": "ReplicaSet",
                    "metadata": {"name": "web-1", "namespace": "shop", "uid": "web-1",
                        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                            "name": "web", "uid": "web", "controller": true}]}}),
                json!({"apiVersion": "v1", "kind": "Pod",
                    "metadata": {"name": "web-1-a", "namespace": "shop", "labels": {"app": "web"},
                        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                            "name": "web-1", "uid": "web-1", "controller": true}]},
                    "spec": {"containers": [{"name": "web", "image": "registry.example.test/web:1"}]},
                    "status": status}),
            ] {
                assert!(snapshot.insert(object).unwrap());
            }
            snapshot
        };
        let project = zeabur_graph::project(&snapshot);
        diagnose(&project.services[0], &snapshot, &[], &[]).remove(0)
    }

    #[test]
    fn an_image_that_cannot_be_pulled_says_who_can_fix_it() {
        let upstream = |fixer| Fault::new(FaultLayer::Upstream, fixer).of("registry.example.test");
        for (message, fault) in [
            ("toomanyrequests", upstream(Fixer::You)),
            ("something new", upstream(Fixer::You)),
            ("dial tcp: i/o timeout", upstream(Fixer::ClusterAdmin)),
            (
                "manifest unknown",
                Fault::new(FaultLayer::Configuration, Fixer::You),
            ),
        ] {
            let found = with_pod(&json!({"phase": "Pending", "containerStatuses": [
                {"name": "web", "image": "", "imageID": "", "ready": false, "restartCount": 0,
                    "state": {"waiting": {"reason": "ImagePullBackOff", "message": message}}}]}));
            assert_eq!(found.kind, DiagnosisKind::ImagePull);
            assert_eq!(found.fault, fault, "{message}");
        }
    }

    #[test]
    fn a_pod_without_a_node_says_what_to_change_and_who_can() {
        let cluster = Fault::new(FaultLayer::Cluster, Fixer::ClusterAdmin);
        let own = Fault::new(FaultLayer::Configuration, Fixer::You);
        for (message, fault, remedy) in [
            ("1 Insufficient memory.", &cluster, Remedy::SetRequests),
            ("1 node(s) had untolerated taint", &own, Remedy::ReadEvents),
            (
                "persistentvolumeclaim \"data\" not found",
                &own,
                Remedy::ReadEvents,
            ),
            (
                "pod has unbound immediate PersistentVolumeClaims",
                &cluster,
                Remedy::ReadEvents,
            ),
        ] {
            let found = with_pod(&json!({"phase": "Pending", "conditions": [
                {"type": "PodScheduled", "status": "False", "reason": "Unschedulable",
                    "message": message}]}));
            assert_eq!((&found.fault, found.remedy), (fault, remedy), "{message}");
        }
    }

    #[test]
    fn cross_node_attachment_requires_a_matching_event_and_message() {
        for (event, note, matches) in [
            (
                "FailedAttachVolume",
                "the volume is currently attached to different node [worker-a]",
                true,
            ),
            (
                "FailedAttachVolume",
                "volume already attached to another node",
                true,
            ),
            ("FailedAttachVolume", "timeout", false),
            ("FailedMount", "Multi-Attach", false),
        ] {
            let why = Message::new("why").with("event", event).with("note", note);
            assert_eq!(concrete_fix(&why, None, "api").is_some(), matches);
        }
    }
    #[test]
    fn the_fallback_says_the_concrete_fix_its_event_or_state_allows() {
        let event = |reason: &str, note: &str| {
            Message::new("diagnosis.unexplained.why.event")
                .with("event", reason)
                .with("note", note)
        };
        let key = |why: &Message, reason: Option<&str>| {
            concrete_fix(why, reason, "web").map(|(_, fix)| fix.key)
        };
        let (remedy, held) = concrete_fix(
            &event(
                "FailedAttachVolume",
                "Multi-Attach error for volume \"pvc-1\"",
            ),
            None,
            "web",
        )
        .unwrap();
        assert_eq!(remedy, Some(Remedy::EditObject));
        assert_eq!(held.key, "diagnosis.unexplained.fix.multiAttach");
        assert_eq!(held.params.get("service").map(String::as_str), Some("web"));
        let quiet = Message::new("diagnosis.unexplained.why.noEvent");
        assert_eq!(
            key(&quiet, Some("OOMKilled")).as_deref(),
            Some("diagnosis.unexplained.fix.outOfMemory")
        );
        let evicted = |note: &str| key(&event("Evicted", note), None);
        assert_eq!(
            evicted("The node was low on resource: ephemeral-storage.").as_deref(),
            Some("diagnosis.unexplained.fix.evictedDisk")
        );
        assert_eq!(
            evicted("The node was low on resource: memory.").as_deref(),
            Some("diagnosis.unexplained.fix.evictedMemory")
        );
        assert_eq!(
            key(&quiet, Some("Evicted")).as_deref(),
            Some("diagnosis.unexplained.fix.evicted")
        );
        assert_eq!(key(&event("BackOff", "Back-off"), Some("Error")), None);
    }
}
