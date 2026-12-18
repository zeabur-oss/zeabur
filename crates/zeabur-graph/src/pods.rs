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

use k8s_openapi::api::core::v1::{
    ConfigMap, ContainerState, ContainerStateTerminated, ContainerStatus, PersistentVolumeClaim,
    Pod, PodSpec, Secret, Service as KubeService,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use k8s_openapi::jiff::Timestamp;
use zeabur_model::{
    ContainerStatusSummary, ContainerTermination, ContainerWaiting, Health, LocalObjectRef,
    ObjectReference, PodCause, PodSummary, WorkloadKind, WorkloadRef,
};

use crate::snapshot::{Snapshot, name_of};
use crate::workload::{Workload, containers, workloads};

/// The pods of `workload`, sorted by name.
#[must_use]
pub fn pods_of(snapshot: &Snapshot, workload: Workload<'_>) -> Vec<PodSummary> {
    let mut pods: Vec<PodSummary> = snapshot
        .pods
        .iter()
        .filter(|pod| belongs(snapshot, workload, &pod.metadata))
        .map(|pod| summary(&snapshot.namespace, pod, snapshot.now))
        .collect();
    pods.sort_by(|a, b| a.name.cmp(&b.name));
    pods
}

/// An object a pod uses ([`pod_uses`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodUse {
    /// The pod.
    pub pod: String,
    /// The workload whose controller chain holds the pod, when the chain resolves.
    pub workload: Option<WorkloadRef>,
    /// The object it uses.
    pub object: LocalObjectRef,
}

/// What the live pods of `snapshot` use, but the pods of `except`.
///
/// The ConfigMaps, Secrets and claims each pod's own spec reads or mounts, and the Kubernetes
/// Services that select it. A workload's relations come from its current pod template; a pod made
/// on its own (`kubectl run`, a Pod manifest) has none, and an old pod of a rollout can still use
/// what the template no longer names, so every pod counts.
///
/// A pod is `except`'s only when it belongs to `except` (the module documentation): a pod whose
/// controller chain does not resolve uses what it uses.
#[must_use]
pub fn pod_uses(snapshot: &Snapshot, except: &WorkloadRef) -> Vec<PodUse> {
    let workloads = workloads(snapshot);
    let mut out = Vec::new();
    for pod in &snapshot.pods {
        let workload = holder(snapshot, &pod.metadata).and_then(|(kind, uid)| {
            workloads
                .iter()
                .find(|w| w.kind() == kind && w.meta().uid.as_deref() == Some(uid))
                .map(|w| w.reference())
        });
        if workload.as_ref() == Some(except) {
            continue;
        }
        let name = name_of(&pod.metadata);
        let labels = pod.metadata.labels.as_ref();
        let mut objects = pod.spec.as_ref().map_or_else(Vec::new, spec_uses);
        objects.extend(
            snapshot
                .services
                .iter()
                .filter(|service| {
                    service
                        .spec
                        .as_ref()
                        .and_then(|spec| spec.selector.as_ref())
                        .is_some_and(|selector| {
                            !selector.is_empty()
                                && selector.iter().all(|(key, value)| {
                                    labels.and_then(|labels| labels.get(key)) == Some(value)
                                })
                        })
                })
                .map(|service| LocalObjectRef::of::<KubeService>(name_of(&service.metadata))),
        );
        out.extend(objects.into_iter().map(|object| PodUse {
            pod: name.to_owned(),
            workload: workload.clone(),
            object,
        }));
    }
    out
}

/// The controller `ownerReference` of `meta`.
fn controller(meta: &ObjectMeta) -> Option<&OwnerReference> {
    meta.owner_references
        .iter()
        .flatten()
        .find(|owner| owner.controller == Some(true))
}

/// The kind and uid of the workload whose controller chain holds the pod of `meta`, when the
/// chain resolves.
fn holder<'a>(snapshot: &'a Snapshot, meta: &'a ObjectMeta) -> Option<(WorkloadKind, &'a str)> {
    let owner = controller(meta)?;
    let uid = owner.uid.as_str();
    match owner.kind.as_str() {
        "ReplicaSet" => {
            let set = snapshot
                .replica_sets
                .iter()
                .find(|set| set.uid.as_deref() == Some(uid))?;
            let deployment = controller(set).filter(|o| o.kind == "Deployment")?;
            Some((WorkloadKind::Deployment, deployment.uid.as_str()))
        }
        "StatefulSet" => Some((WorkloadKind::StatefulSet, uid)),
        "DaemonSet" => Some((WorkloadKind::DaemonSet, uid)),
        "Job" => {
            let job = snapshot
                .jobs
                .iter()
                .find(|job| job.metadata.uid.as_deref() == Some(uid))?;
            Some(
                controller(&job.metadata)
                    .filter(|o| o.kind == "CronJob")
                    .map_or((WorkloadKind::Job, uid), |cron_job| {
                        (WorkloadKind::CronJob, cron_job.uid.as_str())
                    }),
            )
        }
        _ => None,
    }
}

/// Whether the pod of `meta` belongs to `workload` (the module documentation). A pod of a Job a
/// CronJob made belongs to both: the Job is a service of its own, one run of the CronJob.
pub(crate) fn belongs(snapshot: &Snapshot, workload: Workload<'_>, meta: &ObjectMeta) -> bool {
    let uid = workload.meta().uid.as_deref();
    let job = matches!(workload, Workload::Job(_))
        && controller(meta).is_some_and(|o| o.kind == "Job" && Some(o.uid.as_str()) == uid);
    job || holder(snapshot, meta)
        .is_some_and(|(kind, holder)| kind == workload.kind() && uid == Some(holder))
}

/// The ConfigMaps, Secrets and claims a pod spec reads or mounts.
fn spec_uses(spec: &PodSpec) -> Vec<LocalObjectRef> {
    let secret = |name: &str| LocalObjectRef::of::<Secret>(name);
    let config_map = |name: &str| LocalObjectRef::of::<ConfigMap>(name);
    let mut out = Vec::new();
    for container in containers(spec) {
        for from in container.env.iter().filter_map(|v| v.value_from.as_ref()) {
            out.extend(from.secret_key_ref.as_ref().map(|r| secret(&r.name)));
            out.extend(
                from.config_map_key_ref
                    .as_ref()
                    .map(|r| config_map(&r.name)),
            );
        }
        for import in container.env_from {
            out.extend(import.secret_ref.as_ref().map(|r| secret(&r.name)));
            out.extend(import.config_map_ref.as_ref().map(|r| config_map(&r.name)));
        }
    }
    for volume in spec.volumes.iter().flatten() {
        out.extend(
            volume
                .secret
                .as_ref()
                .and_then(|s| s.secret_name.as_deref())
                .map(secret),
        );
        out.extend(volume.config_map.as_ref().map(|c| config_map(&c.name)));
        out.extend(
            volume
                .persistent_volume_claim
                .as_ref()
                .map(|c| LocalObjectRef::of::<PersistentVolumeClaim>(&c.claim_name)),
        );
        for source in volume
            .projected
            .iter()
            .flat_map(|p| p.sources.iter().flatten())
        {
            out.extend(source.secret.as_ref().map(|s| secret(&s.name)));
            out.extend(source.config_map.as_ref().map(|c| config_map(&c.name)));
        }
    }
    out.extend(
        spec.image_pull_secrets
            .iter()
            .flatten()
            .map(|s| secret(&s.name)),
    );
    out
}

/// A pod as a service shows it, at `now` (its age).
#[must_use]
pub fn summary(namespace: &str, pod: &Pod, now: Option<Timestamp>) -> PodSummary {
    let name = name_of(&pod.metadata);
    let status = pod.status.as_ref();
    let statuses = status
        .and_then(|s| s.container_statuses.as_deref())
        .unwrap_or_default();
    let mut summary = PodSummary {
        id: zeabur_model::id::pod(namespace, name),
        name: name.to_owned(),
        phase: status.and_then(|s| s.phase.clone()).unwrap_or_default(),
        ready: !statuses.is_empty() && statuses.iter().all(|c| c.ready),
        restarts: statuses.iter().map(|c| c.restart_count).sum(),
        health: Health::Warn,
        containers: pod
            .spec
            .iter()
            .flat_map(|spec| spec.containers.iter().map(|c| c.name.clone()))
            .collect(),
        reason: reason(statuses),
        cause: None,
        created_at: pod.metadata.creation_timestamp.as_ref().map(|time| time.0),
        node: pod.spec.as_ref().and_then(|spec| spec.node_name.clone()),
        terminating: pod.metadata.deletion_timestamp.is_some(),
        container_statuses: status
            .and_then(|s| s.init_container_statuses.as_deref())
            .unwrap_or_default()
            .iter()
            .map(|c| container_status(c, true))
            .chain(statuses.iter().map(|c| container_status(c, false)))
            .collect(),
        origin: ObjectReference::object("Pod", name),
    };
    let task = pod
        .metadata
        .owner_references
        .iter()
        .flatten()
        .any(|owner| owner.kind == "Job");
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
    use zeabur_model::Service;

    use super::*;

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
        let cron_job = WorkloadRef {
            kind: WorkloadKind::CronJob,
            name: "nightly".to_owned(),
        };
        assert_eq!(pod_uses(&snapshot, &cron_job), Vec::new());
        let other = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let uses: Vec<Option<WorkloadRef>> = pod_uses(&snapshot, &other)
            .into_iter()
            .map(|u| u.workload)
            .collect();
        assert_eq!(uses, [Some(cron_job)]);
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
        let except = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let users: Vec<_> = pod_uses(&snapshot, &except)
            .into_iter()
            .map(|u| (u.pod, u.workload))
            .collect();
        // Deleting the Deployment still counts both pods as other users of the Service.
        assert!(users.iter().any(|(pod, _)| pod == "web-5d8f-a"));
        assert!(users.iter().any(|(pod, _)| pod == "debug"));
        assert!(users.iter().all(|(_, workload)| workload.is_none()));
    }
}
