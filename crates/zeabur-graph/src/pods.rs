//! Which pods belong to a workload.
//!
//! A pod belongs to the workload its controller `ownerReference` chain leads to by uid
//! [k8s-owners]: Pod → ReplicaSet → Deployment, Pod → StatefulSet, DaemonSet or Job, Pod → Job →
//! CronJob. Labels do not decide: two Deployments can select the same pods, and a workload made
//! again under the same name has a new uid. A pod whose chain does not resolve belongs to no
//! workload: one made on its own, one of a workload since deleted, and one whose ReplicaSet could
//! not be read ([`Snapshot::replica_sets`]). Ownership is never guessed from labels or names.
//!
//! [k8s-owners]: https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::apps::v1::{Deployment, ReplicaSet};
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{ContainerState, ContainerStateTerminated, ContainerStatus, Pod};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use zeabur_model::kernel::object::owned_by;
use zeabur_model::{
    ContainerStatusSummary, ContainerTermination, ContainerWaiting, Health, ObjectReference,
    PodCause, PodSummary, WorkloadKind,
};

use crate::ownership::{OwnerGraph, controller_of};
use crate::snapshot::{Snapshot, name_of};
use crate::workload::Workload;

/// Names of pods whose ReplicaSet and Deployment have different known revisions.
#[must_use]
pub fn replaced_pods(snapshot: &Snapshot) -> BTreeSet<&str> {
    fn revision(meta: &ObjectMeta) -> Option<&str> {
        meta.annotations
            .as_ref()?
            .get("deployment.kubernetes.io/revision")
            .map(String::as_str)
    }
    let deployments: BTreeMap<_, _> = snapshot
        .deployments
        .iter()
        .filter_map(|d| Some((d.metadata.uid.as_deref()?, revision(&d.metadata)?)))
        .collect();
    let replaced: BTreeSet<_> = snapshot
        .replica_sets
        .iter()
        .filter_map(|rs| {
            let owner = controller_of(rs).filter(|o| owned_by::<Deployment>(o))?;
            let current = deployments.get(owner.uid.as_str())?;
            (revision(rs)? != *current).then_some(rs.uid.as_deref()?)
        })
        .collect();
    snapshot
        .pods
        .iter()
        .filter_map(|pod| {
            let owner = controller_of(&pod.metadata)?;
            (owned_by::<ReplicaSet>(owner) && replaced.contains(owner.uid.as_str()))
                .then_some(pod.metadata.name.as_deref()?)
        })
        .collect()
}

/// The pods of `workload`, sorted by name.
#[must_use]
pub fn pods_of(snapshot: &Snapshot, workload: Workload<'_>) -> Vec<PodSummary> {
    summaries(snapshot, WorkloadPods::new(snapshot).of(workload))
}

/// The summaries of `pods`, sorted by name.
pub(crate) fn summaries(snapshot: &Snapshot, pods: &[&Pod]) -> Vec<PodSummary> {
    let mut pods: Vec<PodSummary> = pods
        .iter()
        .map(|pod| summary(&snapshot.namespace, pod, snapshot.now))
        .collect();
    pods.sort_by(|a, b| a.name.cmp(&b.name));
    pods
}

/// The pods of each workload, by its kind and uid, in the snapshot's order.
///
/// A pod of a Job a CronJob made belongs to both: the Job is a service of its own, one run
/// of the CronJob.
#[derive(Debug)]
pub struct WorkloadPods<'a>(BTreeMap<(WorkloadKind, &'a str), Vec<&'a Pod>>);

impl<'a> WorkloadPods<'a> {
    /// Index the controller chains in this snapshot once.
    #[must_use]
    pub fn new(snapshot: &'a Snapshot) -> Self {
        let controllers = Controllers::new(snapshot);
        let mut pods: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for pod in &snapshot.pods {
            let holder = match controllers.chain(&pod.metadata) {
                Chain::Workload(kind, uid) => Some((kind, uid)),
                Chain::Other(_) => None,
            };
            let job = controller_of(&pod.metadata)
                .filter(|owner| owned_by::<Job>(owner))
                .map(|owner| (WorkloadKind::Job, owner.uid.as_str()))
                .filter(|job| holder != Some(*job));
            for workload in holder.into_iter().chain(job) {
                pods.entry(workload).or_default().push(pod);
            }
        }
        Self(pods)
    }

    /// The pods controlled by this workload, including retained runs.
    #[must_use]
    pub fn of<'p>(&'p self, workload: Workload<'p>) -> &'p [&'p Pod] {
        workload
            .meta()
            .uid
            .as_deref()
            .and_then(|uid| self.0.get(&(workload.kind(), uid)))
            .map_or(&[], Vec::as_slice)
    }
}

/// Where the controller `ownerReference` chain of a pod leads ([`Controllers::chain`]).
pub(crate) enum Chain<'a> {
    /// To the workload of this kind and uid.
    Workload(WorkloadKind, &'a str),
    /// To no workload: the uid of the last controller it names, which is of another kind, or a
    /// ReplicaSet or Job the snapshot does not hold. `None` when the pod has no controller.
    Other(Option<&'a str>),
}

/// The objects that can stand between a pod and its workload, by uid.
pub(crate) struct Controllers<'a> {
    replica_sets: BTreeMap<&'a str, &'a ObjectMeta>,
    jobs: BTreeMap<&'a str, &'a ObjectMeta>,
}

impl<'a> Controllers<'a> {
    pub(crate) fn new(snapshot: &'a Snapshot) -> Self {
        let by_uid = |meta: &'a ObjectMeta| Some((meta.uid.as_deref()?, meta));
        Self {
            replica_sets: snapshot.replica_sets.iter().filter_map(by_uid).collect(),
            jobs: snapshot
                .jobs
                .iter()
                .filter_map(|job| by_uid(&job.metadata))
                .collect(),
        }
    }

    /// Where the controller chain of the pod of `meta` leads.
    pub(crate) fn chain(&self, meta: &'a ObjectMeta) -> Chain<'a> {
        let Some(owner) = controller_of(meta) else {
            return Chain::Other(None);
        };
        let uid = owner.uid.as_str();
        if owned_by::<ReplicaSet>(owner) {
            let set = self.replica_sets.get(uid);
            return match set.and_then(|set| controller_of(set)) {
                Some(owner) if owned_by::<Deployment>(owner) => {
                    Chain::Workload(WorkloadKind::Deployment, &owner.uid)
                }
                owner => Chain::Other(Some(owner.map_or(uid, |owner| &owner.uid))),
            };
        }
        match WorkloadKind::of_owner(owner) {
            Some(kind @ (WorkloadKind::StatefulSet | WorkloadKind::DaemonSet)) => {
                Chain::Workload(kind, uid)
            }
            Some(WorkloadKind::Job) => {
                let Some(job) = self.jobs.get(uid) else {
                    return Chain::Other(Some(uid));
                };
                controller_of(job)
                    .filter(|o| owned_by::<CronJob>(o))
                    .map_or(Chain::Workload(WorkloadKind::Job, uid), |cron_job| {
                        Chain::Workload(WorkloadKind::CronJob, cron_job.uid.as_str())
                    })
            }
            _ => Chain::Other(Some(uid)),
        }
    }
}

/// Whether `workload` is the controller of the pod of `meta` itself, with nothing between them, as
/// a StatefulSet or DaemonSet is.
pub(crate) fn controls(workload: Workload<'_>, meta: &ObjectMeta) -> bool {
    controller_of(meta).is_some_and(|owner| {
        WorkloadKind::of_owner(owner) == Some(workload.kind())
            && Some(owner.uid.as_str()) == workload.meta().uid.as_deref()
    })
}

/// Whether `pod` is a ready endpoint: its `Ready` condition is `True`, which also waits for its
/// readiness gates, and it is not being deleted.
#[must_use]
pub fn ready(pod: &Pod) -> bool {
    pod.metadata.deletion_timestamp.is_none()
        && pod
            .status
            .iter()
            .flat_map(|status| status.conditions.iter().flatten())
            .any(|condition| condition.type_ == "Ready" && condition.status == "True")
}

/// A pod as a service shows it, at `now` (its age).
#[must_use]
pub fn summary(namespace: &str, pod: &Pod, now: Option<Timestamp>) -> PodSummary {
    let name = name_of(&pod.metadata);
    let status = pod.status.as_ref();
    let statuses = status
        .and_then(|s| s.container_statuses.as_deref())
        .unwrap_or_default();
    let init = status
        .and_then(|s| s.init_container_statuses.as_deref())
        .unwrap_or_default();
    let blocked = init
        .iter()
        .filter(|c| !c.ready)
        .filter_map(|c| c.state.as_ref())
        .filter_map(|s| {
            s.waiting
                .as_ref()
                .and_then(|w| w.reason.as_deref())
                .or_else(|| {
                    s.terminated
                        .as_ref()
                        .filter(|t| t.exit_code != 0)?
                        .reason
                        .as_deref()
                })
        })
        .find(|r| crate::health::FAILING_REASONS.contains(r))
        .map(str::to_owned);
    let mut summary = PodSummary {
        id: zeabur_model::id::pod(namespace, name),
        name: name.to_owned(),
        phase: status.and_then(|s| s.phase.clone()).unwrap_or_default(),
        ready: ready(pod),
        restarts: init.iter().chain(statuses).map(|c| c.restart_count).sum(),
        health: Health::Warn,
        containers: pod
            .spec
            .iter()
            .flat_map(|spec| spec.containers.iter().map(|c| c.name.clone()))
            .collect(),
        reason: blocked.or_else(|| reason(statuses)),
        cause: None,
        created_at: pod.metadata.creation_timestamp.as_ref().map(|time| time.0),
        node: pod.spec.as_ref().and_then(|spec| spec.node_name.clone()),
        terminating: pod.metadata.deletion_timestamp.is_some(),
        container_statuses: init
            .iter()
            .map(|c| container_status(c, true))
            .chain(statuses.iter().map(|c| container_status(c, false)))
            .collect(),
        origin: ObjectReference::object("Pod", name),
    };
    let task = OwnerGraph::references(&pod.metadata)
        .iter()
        .any(owned_by::<Job>);
    summary.cause = PodCause::of(summary.reason.as_deref(), task);
    summary.health = crate::health::pod_health(&summary, now);
    summary
}

fn container_status(status: &ContainerStatus, init: bool) -> ContainerStatusSummary {
    let state = status.state.as_ref();
    ContainerStatusSummary {
        name: status.name.clone(),
        init,
        ready: status.ready,
        restarts: status.restart_count,
        waiting: state
            .and_then(|s| s.waiting.as_ref())
            .map(|waiting| ContainerWaiting {
                reason: waiting.reason.clone(),
                message: waiting.message.clone(),
            }),
        started_at: state
            .and_then(|s| s.running.as_ref())
            .and_then(|running| running.started_at.as_ref())
            .map(|time| time.0),
        terminated: state.and_then(|s| s.terminated.as_ref()).map(termination),
        last_termination: status
            .last_state
            .as_ref()
            .and_then(|s| s.terminated.as_ref())
            .map(termination),
    }
}

fn termination(terminated: &ContainerStateTerminated) -> ContainerTermination {
    ContainerTermination {
        reason: terminated.reason.clone(),
        out_of_memory: PodCause::of(terminated.reason.as_deref(), false)
            == Some(PodCause::OutOfMemory),
        exit_code: terminated.exit_code,
        started_at: terminated.started_at.as_ref().map(|time| time.0),
        finished_at: terminated.finished_at.as_ref().map(|time| time.0),
        message: terminated.message.clone(),
    }
}

/// Why a pod is not running or not ready, the way `kubectl get pods` words its STATUS column:
/// the first container waiting with a reason, else the reason a not-ready container last
/// stopped. `None` for a pod whose containers all run and are ready.
fn reason(statuses: &[ContainerStatus]) -> Option<String> {
    let waiting = statuses.iter().find_map(|status| {
        status
            .state
            .as_ref()
            .and_then(|state| state.waiting.as_ref())
            .and_then(|waiting| waiting.reason.clone())
    });
    waiting.or_else(|| {
        statuses
            .iter()
            .filter(|status| !status.ready)
            .find_map(|status| {
                let terminated = |state: Option<&ContainerState>| {
                    state
                        .and_then(|state| state.terminated.as_ref())
                        .and_then(|terminated| terminated.reason.clone())
                };
                terminated(status.state.as_ref()).or_else(|| terminated(status.last_state.as_ref()))
            })
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_model::{Service, WorkloadRef};

    use super::*;
    use crate::Controller;
    use crate::workload::workloads;

    fn snapshot(objects: Vec<Value>) -> Snapshot {
        let mut snapshot = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        for object in objects {
            assert!(snapshot.insert(object).unwrap());
        }
        snapshot
    }

    fn owner(kind: &str, name: &str, uid: &str) -> Value {
        let api_version = if kind == "Job" { "batch/v1" } else { "apps/v1" };
        json!([{"apiVersion": api_version, "kind": kind, "name": name, "uid": uid,
            "controller": true}])
    }

    /// A Deployment selecting `app: web` that reports every replica ready.
    fn deployment(name: &str, uid: &str) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "uid": uid, "generation": 1},
            "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "web"}},
                "template": {"metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{"name": "app", "image": "app:1"}]}}},
            "status": {"observedGeneration": 1, "replicas": 1, "updatedReplicas": 1,
                "readyReplicas": 1, "availableReplicas": 1, "conditions": [
                    {"type": "Available", "status": "True"},
                    {"type": "Progressing", "status": "True",
                        "reason": "NewReplicaSetAvailable"}]}})
    }

    fn replica_set(name: &str, uid: &str, deployment: &str, deployment_uid: &str) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "ReplicaSet",
            "metadata": {"name": name, "uid": uid,
                "ownerReferences": owner("Deployment", deployment, deployment_uid)}})
    }

    /// A running pod labelled `app: web`, ready or crash looping.
    fn pod(name: &str, owners: &Value, crashing: bool) -> Value {
        let state = if crashing {
            json!({"waiting": {"reason": "CrashLoopBackOff"}})
        } else {
            json!({"running": {"startedAt": "2026-10-01T10:00:00Z"}})
        };
        json!({"apiVersion": "v1", "kind": "Pod",
            "metadata": {"name": name, "labels": {"app": "web"}, "ownerReferences": owners},
            "spec": {"containers": [{"name": "app", "image": "app:1"}]},
            "status": {"phase": "Running", "startTime": "2026-10-01T10:00:00Z",
                "conditions": [{"type": "Ready", "status": if crashing { "False" } else { "True" }}],
                "containerStatuses": [{"name": "app", "image": "app:1", "imageID": "",
                    "ready": !crashing, "restartCount": if crashing { 9 } else { 0 },
                    "state": state}]}})
    }

    fn pod_names(snapshot: &Snapshot, kind: WorkloadKind, name: &str) -> Vec<String> {
        let workload = workloads(snapshot)
            .into_iter()
            .find(|w| w.kind() == kind && w.name() == name)
            .unwrap();
        pods_of(snapshot, workload)
            .into_iter()
            .map(|pod| pod.name)
            .collect()
    }

    fn service<'a>(services: &'a [Service], name: &str) -> &'a Service {
        services.iter().find(|s| s.workload.name == name).unwrap()
    }

    #[test]
    fn blocking_init_failures_and_restarts_are_visible() {
        let mut value = pod("web", &json!([]), true);
        let status = &mut value["status"];
        status["phase"] = json!("Pending");
        status["containerStatuses"][0]["state"] = json!({"waiting":{"reason":"PodInitializing"}});
        status["initContainerStatuses"] = json!([{"name":"migrate","image":"db","imageID":"","ready":false,
            "restartCount":3,"state":{"waiting":{"reason":"ImagePullBackOff"}}}]);
        let read = summary(
            "shop",
            &serde_json::from_value(value.clone()).unwrap(),
            None,
        );
        assert_eq!(read.reason.as_deref(), Some("ImagePullBackOff"));
        assert_eq!(read.health, Health::Fail);
        assert_eq!(read.restarts, 12);
        let init = &mut value["status"]["initContainerStatuses"][0];
        init["lastState"] = json!({"terminated":{"reason":"Error","exitCode":1}});
        init["state"] = json!({"running":{}});
        let read = summary("shop", &serde_json::from_value(value).unwrap(), None);
        assert_eq!(read.reason.as_deref(), Some("PodInitializing"));
    }

    #[test]
    fn a_pod_is_ready_by_its_condition_and_not_while_it_is_deleted() {
        let ready = |change: fn(&mut Value)| {
            let mut object = pod("web-1", &json!([]), false);
            change(&mut object);
            summary("shop", &serde_json::from_value(object).unwrap(), None).ready
        };
        assert!(ready(|_| {}));
        assert!(!ready(|pod| {
            pod["spec"]["readinessGates"] = json!([{"conditionType": "example.com/in-pool"}]);
            pod["status"]["conditions"][0]["status"] = json!("False");
        }));
        assert!(!ready(|pod| {
            pod["metadata"]["deletionTimestamp"] = json!("2026-10-01T11:00:00Z");
        }));
    }

    #[test]
    fn a_failing_pod_fails_only_the_deployment_its_replica_set_leads_to() {
        let snapshot = snapshot(vec![
            deployment("web", "web-uid"),
            deployment("canary", "canary-uid"),
            replica_set("web-5d8f", "rs-web", "web", "web-uid"),
            replica_set("canary-7c9d", "rs-canary", "canary", "canary-uid"),
            pod(
                "web-5d8f-a",
                &owner("ReplicaSet", "web-5d8f", "rs-web"),
                false,
            ),
            pod(
                "canary-7c9d-b",
                &owner("ReplicaSet", "canary-7c9d", "rs-canary"),
                true,
            ),
        ]);
        let project = crate::project(&snapshot);
        let web = service(&project.services, "web");
        let canary = service(&project.services, "canary");
        assert_eq!(
            web.pods.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["web-5d8f-a"]
        );
        assert_eq!(web.status.health, Health::Ok);
        assert_eq!(
            canary
                .pods
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["canary-7c9d-b"]
        );
        assert_eq!(canary.status.health, Health::Fail);
    }

    #[test]
    fn a_rolling_update_keeps_the_pods_of_both_replica_sets_with_the_deployment() {
        let snapshot = snapshot(vec![
            deployment("web", "web-uid"),
            replica_set("web-old", "rs-old", "web", "web-uid"),
            replica_set("web-new", "rs-new", "web", "web-uid"),
            pod(
                "web-old-a",
                &owner("ReplicaSet", "web-old", "rs-old"),
                false,
            ),
            pod(
                "web-new-b",
                &owner("ReplicaSet", "web-new", "rs-new"),
                false,
            ),
        ]);
        assert_eq!(
            pod_names(&snapshot, WorkloadKind::Deployment, "web"),
            ["web-new-b", "web-old-a"]
        );
    }

    /// Given a Job a CronJob made, when its pod runs, then the pod shows under both the Job (one
    /// run) and the CronJob, and deleting the CronJob counts the pod as its own.
    #[test]
    fn a_pod_of_a_scheduled_run_belongs_to_its_job_and_its_cron_job() {
        let cron_job = json!({"apiVersion": "batch/v1", "kind": "CronJob",
            "metadata": {"name": "nightly", "uid": "nightly-uid"},
            "spec": {"schedule": "0 3 * * *", "jobTemplate": {"spec": {"template": {"spec": {
                "containers": [{"name": "app", "image": "app:1"}],
                "restartPolicy": "Never"}}}}}});
        let job = json!({"apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": "nightly-1", "uid": "run-uid",
                "ownerReferences": [{"apiVersion": "batch/v1", "kind": "CronJob",
                    "name": "nightly", "uid": "nightly-uid", "controller": true}]},
            "spec": {"template": {"spec": {"containers": [{"name": "app", "image": "app:1"}],
                "restartPolicy": "Never"}}}});
        let mut run = pod("nightly-1-x", &owner("Job", "nightly-1", "run-uid"), false);
        run["spec"]["containers"][0]["envFrom"] = json!([{"configMapRef": {"name": "flags"}}]);
        let snapshot = snapshot(vec![cron_job, job, run]);
        assert_eq!(
            pod_names(&snapshot, WorkloadKind::Job, "nightly-1"),
            ["nightly-1-x"]
        );
        assert_eq!(
            pod_names(&snapshot, WorkloadKind::CronJob, "nightly"),
            ["nightly-1-x"]
        );
        let controllers: Vec<Controller> = crate::evidence(&snapshot)
            .pods()
            .iter()
            .map(|u| u.controller.clone())
            .collect();
        assert_eq!(
            controllers,
            [Controller::Workload(WorkloadRef {
                kind: WorkloadKind::CronJob,
                name: "nightly".to_owned(),
            })]
        );
    }

    #[test]
    fn a_pod_of_a_workload_made_again_under_its_name_belongs_to_neither() {
        let stateful_set = json!({"apiVersion": "apps/v1", "kind": "StatefulSet",
            "metadata": {"name": "db", "uid": "db-new"},
            "spec": {"serviceName": "db", "selector": {"matchLabels": {"app": "web"}},
                "template": {"metadata": {"labels": {"app": "web"}},
                    "spec": {"containers": [{"name": "app", "image": "app:1"}]}}}});
        let job = json!({"apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": "migrate", "uid": "migrate-new"},
            "spec": {"template": {"spec": {"containers": [{"name": "app", "image": "app:1"}],
                "restartPolicy": "Never"}}}});
        let snapshot = snapshot(vec![
            stateful_set,
            job,
            pod("db-0", &owner("StatefulSet", "db", "db-old"), true),
            pod("migrate-x", &owner("Job", "migrate", "migrate-old"), true),
        ]);
        assert_eq!(
            pod_names(&snapshot, WorkloadKind::StatefulSet, "db"),
            Vec::<String>::new()
        );
        assert_eq!(
            pod_names(&snapshot, WorkloadKind::Job, "migrate"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_pod_whose_controller_chain_does_not_resolve_belongs_to_no_deployment() {
        // The ReplicaSet could not be read, and a pod made on its own carries the labels.
        let snapshot = snapshot(vec![
            deployment("web", "web-uid"),
            json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": "web"},
                "spec": {"selector": {"app": "web"}}}),
            pod(
                "web-5d8f-a",
                &owner("ReplicaSet", "web-5d8f", "rs-web"),
                true,
            ),
            pod("debug", &json!([]), true),
        ]);
        assert_eq!(
            pod_names(&snapshot, WorkloadKind::Deployment, "web"),
            Vec::<String>::new()
        );
        let users: Vec<(String, Controller)> = crate::evidence(&snapshot)
            .pods()
            .iter()
            .map(|u| (u.pod.clone(), u.controller.clone()))
            .collect();
        // Deleting the Deployment still counts both pods as other users of the Service.
        assert_eq!(
            users,
            [
                (
                    "web-5d8f-a".to_owned(),
                    Controller::Other(Some("rs-web".to_owned()))
                ),
                ("debug".to_owned(), Controller::Other(None)),
            ]
        );
    }

    #[test]
    fn a_pod_of_a_job_of_another_group_is_no_run_of_a_kubernetes_job() {
        let mut owners = owner("Job", "train", "train-uid");
        owners[0]["apiVersion"] = json!("batch.volcano.sh/v1alpha1");
        let job = json!({"apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": "train", "uid": "train-uid"},
            "spec": {"template": {"spec": {"containers": [{"name": "app", "image": "app:1"}],
                "restartPolicy": "Never"}}}});
        let snapshot = snapshot(vec![job, pod("train-0", &owners, false)]);
        assert_eq!(
            pod_names(&snapshot, WorkloadKind::Job, "train"),
            Vec::<String>::new()
        );
    }
}
