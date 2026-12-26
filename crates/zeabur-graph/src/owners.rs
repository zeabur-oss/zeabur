//! The owners of a project's objects, with a health rolled up from the objects below them.
//!
//! An owner is any object that a project's object names as its controller
//! ([`OwnerGraph::named_owners`]). Its readiness is kstatus's for any kind
//! ([`readiness::generic`]). Its rollup is the worst health of the owner and its children. Of the
//! children that run to completion (Jobs, and owners with only such children below them), only
//! the newest of each kind counts, as a CronJob shows its last run.

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use k8s_openapi::{Metadata, Resource};
use serde::{Deserialize, Serialize};
use zeabur_model::adapters::operators::database_engine;
use zeabur_model::readiness::{self, GenericStatus, Readiness, Status};
use zeabur_model::{Health, Owner, Service, WorkloadKind, WorkloadRef};

use crate::ownership::{ObjectKey, OwnerGraph};
use crate::snapshot::{OwnerObject, Snapshot};

/// The owners of `snapshot`'s objects, in key order. An owner that was neither read nor found by
/// whoever built the snapshot is left out.
#[must_use]
pub fn owners(snapshot: &Snapshot, graph: &OwnerGraph, services: &[Service]) -> Vec<Owner> {
    let found: BTreeMap<&ObjectKey, OwnerObject> = graph
        .named_owners()
        .into_iter()
        .filter_map(|key| Some((key, find(snapshot, key)?)))
        .collect();
    let by_workload: BTreeMap<WorkloadRef, Health> = services
        .iter()
        .map(|s| {
            let workload = WorkloadRef {
                kind: s.workload.kind,
                name: s.workload.name.clone(),
            };
            (workload, s.status.health)
        })
        .collect();
    let keys = (snapshot.deployments.iter().map(ObjectKey::of))
        .chain(snapshot.stateful_sets.iter().map(ObjectKey::of))
        .chain(snapshot.daemon_sets.iter().map(ObjectKey::of))
        .chain(snapshot.jobs.iter().map(ObjectKey::of))
        .chain(snapshot.cron_jobs.iter().map(ObjectKey::of));
    let rollup = Rollup {
        graph,
        found: &found,
        health: keys
            .filter_map(|key| {
                let workload = WorkloadRef {
                    kind: workload_kind(&key)?,
                    name: key.name.clone(),
                };
                Some((key, *by_workload.get(&workload)?))
            })
            .collect(),
        jobs: snapshot
            .jobs
            .iter()
            .map(|job| (ObjectKey::of(job), created(&job.metadata)))
            .collect(),
    };
    found
        .iter()
        .map(|(key, object)| {
            let readiness = readiness_of(object);
            let version = object
                .api_version
                .rsplit_once('/')
                .map_or(object.api_version.as_str(), |(_, version)| version);
            let mut metadata = object.metadata.clone();
            metadata.managed_fields = None;
            Owner {
                id: zeabur_model::id::object(
                    &snapshot.namespace,
                    &key.group,
                    version,
                    &object.resource,
                    &key.name,
                ),
                api_version: object.api_version.clone(),
                kind: object.kind.clone(),
                metadata,
                readiness,
                rollup: rollup.of(key, &mut Vec::new()),
                engine: database_engine(&key.group, &key.kind).map(|e| e.as_str().to_owned()),
                capability: None,
            }
        })
        .collect()
}

fn readiness_of(object: &OwnerObject) -> Option<Readiness> {
    object
        .status
        .as_ref()
        .map(|status| readiness::generic(&object.metadata, status).readiness)
}

fn health_of(readiness: Option<Readiness>) -> Health {
    match readiness.map(|r| r.status) {
        Some(Status::Current) => Health::Ok,
        Some(Status::InProgress) => Health::Progress,
        Some(Status::Failed) => Health::Fail,
        None => Health::Idle,
    }
}

pub(crate) const fn run_order(created: Option<Timestamp>, name: &str) -> (Option<Timestamp>, &str) {
    (created, name)
}

pub(crate) fn created(meta: &ObjectMeta) -> Option<Timestamp> {
    meta.creation_timestamp.as_ref().map(|time| time.0)
}

struct Rollup<'a> {
    graph: &'a OwnerGraph,
    found: &'a BTreeMap<&'a ObjectKey, OwnerObject>,
    /// The health of each workload's service, by the workload's key with its UID.
    health: BTreeMap<ObjectKey, Health>,
    jobs: BTreeMap<ObjectKey, Option<Timestamp>>,
}

/// A child with a health.
struct Child<'a> {
    key: &'a ObjectKey,
    health: Health,
    completes: bool,
    created: Option<Timestamp>,
}

impl<'a> Rollup<'a> {
    fn of(&self, key: &'a ObjectKey, path: &mut Vec<&'a ObjectKey>) -> Health {
        let children = self.children(key, path);
        self.combine(key, &children)
    }

    /// The worst of `key`'s own health and its `children`'s. A workload's own health is also its
    /// service's, except a CronJob's: its service holds every kept run, and its runs are children.
    fn combine(&self, key: &ObjectKey, children: &[Child<'_>]) -> Health {
        let mut own = health_of(self.found.get(key).and_then(readiness_of));
        if workload_kind(key) != Some(WorkloadKind::CronJob)
            && let Some(health) = self.workload_health(key)
        {
            own = own.min(health);
        }
        let mut newest: BTreeMap<&str, &Child<'_>> = BTreeMap::new();
        let mut worst = own;
        for child in children {
            if child.completes {
                let slot = newest.entry(child.key.kind.as_str()).or_insert(child);
                if run_order(child.created, &child.key.name)
                    > run_order(slot.created, &slot.key.name)
                {
                    *slot = child;
                }
            } else {
                worst = worst.min(child.health);
            }
        }
        newest
            .values()
            .fold(worst, |worst, child| worst.min(child.health))
    }

    fn children(&self, key: &'a ObjectKey, path: &mut Vec<&'a ObjectKey>) -> Vec<Child<'a>> {
        path.push(key);
        let children = self
            .graph
            .children(key)
            .filter(|child| !path.contains(child))
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|child| self.child(child, path))
            .collect();
        path.pop();
        children
    }

    fn child(&self, key: &'a ObjectKey, path: &mut Vec<&'a ObjectKey>) -> Option<Child<'a>> {
        if let Some(object) = self.found.get(key) {
            let below = self.children(key, path);
            return Some(Child {
                key,
                health: self.combine(key, &below),
                completes: workload_kind(key) == Some(WorkloadKind::Job)
                    || (!below.is_empty() && below.iter().all(|child| child.completes)),
                created: created(&object.metadata),
            });
        }
        Some(Child {
            key,
            health: self.workload_health(key)?,
            completes: workload_kind(key) == Some(WorkloadKind::Job),
            created: self.jobs.get(key).copied().flatten(),
        })
    }

    fn workload_health(&self, key: &ObjectKey) -> Option<Health> {
        self.health.get(key).copied()
    }
}

fn workload_kind(key: &ObjectKey) -> Option<WorkloadKind> {
    match (key.group.as_str(), key.kind.as_str()) {
        ("apps", "Deployment") => Some(WorkloadKind::Deployment),
        ("apps", "StatefulSet") => Some(WorkloadKind::StatefulSet),
        ("apps", "DaemonSet") => Some(WorkloadKind::DaemonSet),
        ("batch", "Job") => Some(WorkloadKind::Job),
        ("batch", "CronJob") => Some(WorkloadKind::CronJob),
        _ => None,
    }
}

/// The owner `key` as whoever built the snapshot found it, or as the snapshot read it.
fn find(snapshot: &Snapshot, key: &ObjectKey) -> Option<OwnerObject> {
    snapshot
        .owners
        .iter()
        .find(|owner| ObjectKey::of_meta(&owner.api_version, &owner.kind, &owner.metadata) == *key)
        .cloned()
        .or_else(|| read(&snapshot.cron_jobs, key))
        .or_else(|| read(&snapshot.deployments, key))
        .or_else(|| read(&snapshot.stateful_sets, key))
        .or_else(|| read(&snapshot.daemon_sets, key))
        .or_else(|| read(&snapshot.jobs, key))
        .or_else(|| read(&snapshot.services, key))
        .or_else(|| read(&snapshot.config_maps, key))
        .or_else(|| read(&snapshot.secrets, key))
        .or_else(|| read(&snapshot.persistent_volume_claims, key))
        .or_else(|| read(&snapshot.ingresses, key))
}

/// The `status` of any object, as [`readiness::generic`] reads it.
#[derive(Deserialize)]
struct WithStatus {
    #[serde(default)]
    status: GenericStatus,
}

fn read<K>(objects: &[K], key: &ObjectKey) -> Option<OwnerObject>
where
    K: Resource + Metadata<Ty = ObjectMeta> + Serialize,
{
    let object = objects
        .iter()
        .find(|object| ObjectKey::of(*object) == *key)?;
    let status = serde_json::to_value(object)
        .and_then(serde_json::from_value::<WithStatus>)
        .map_or_else(|_| GenericStatus::default(), |with| with.status);
    Some(OwnerObject {
        api_version: K::API_VERSION.to_owned(),
        kind: K::KIND.to_owned(),
        resource: K::URL_PATH_SEGMENT.to_owned(),
        metadata: object.metadata().clone(),
        status: Some(status),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn owner_ref(api_version: &str, kind: &str, name: &str) -> Value {
        json!([{"apiVersion": api_version, "kind": kind, "name": name, "uid": format!("uid-{name}"),
                "controller": true}])
    }

    fn meta(name: &str, created: &str, owner: Option<&Value>) -> Value {
        json!({"name": name, "namespace": "p", "uid": format!("uid-{name}"),
               "creationTimestamp": created, "ownerReferences": owner})
    }

    fn k8up(
        kind: &str,
        name: &str,
        created: &str,
        owner: Option<&Value>,
        read: bool,
    ) -> OwnerObject {
        OwnerObject {
            api_version: "k8up.io/v1".to_owned(),
            kind: kind.to_owned(),
            resource: format!("{}s", kind.to_lowercase()),
            metadata: serde_json::from_value(meta(name, created, owner)).unwrap(),
            status: read.then(GenericStatus::default),
        }
    }

    fn job(name: &str, created: &str, owner: &Value, condition: &str) -> Value {
        json!({"apiVersion": "batch/v1", "kind": "Job", "metadata": meta(name, created, Some(owner)),
               "status": {"startTime": created,
                          "conditions": [{"type": condition, "status": "True"}]}})
    }

    /// A Schedule with two Prunes, each with its Job: `older` ends as `older_ends`, the newer one
    /// as `newer_ends`.
    fn schedule(older_ends: &str, newer_ends: &str) -> Snapshot {
        let mut snapshot = Snapshot {
            namespace: "p".to_owned(),
            ..Snapshot::default()
        };
        let schedule = owner_ref("k8up.io/v1", "Schedule", "nightly");
        snapshot.owners = vec![
            k8up("Schedule", "nightly", "2026-11-01T00:00:00Z", None, true),
            k8up(
                "Prune",
                "older",
                "2026-11-02T00:00:00Z",
                Some(&schedule),
                true,
            ),
            k8up(
                "Prune",
                "newer",
                "2026-11-03T00:00:00Z",
                Some(&schedule),
                true,
            ),
        ];
        for (prune, created, ends) in [
            ("older", "2026-11-02T00:00:00Z", older_ends),
            ("newer", "2026-11-03T00:00:00Z", newer_ends),
        ] {
            let owner = owner_ref("k8up.io/v1", "Prune", prune);
            snapshot
                .insert(job(&format!("{prune}-job"), created, &owner, ends))
                .unwrap();
        }
        snapshot
    }

    fn rollups(snapshot: &Snapshot) -> Vec<(String, Health)> {
        crate::project(snapshot)
            .owners
            .into_iter()
            .map(|owner| (owner.metadata.name.unwrap_or_default(), owner.rollup))
            .collect()
    }

    #[test]
    fn a_schedule_rolls_up_its_newest_prune() {
        let failed = rollups(&schedule("Complete", "Failed"));
        assert!(failed.contains(&("nightly".to_owned(), Health::Fail)));
        assert!(failed.contains(&("newer".to_owned(), Health::Fail)));
        assert!(failed.contains(&("older".to_owned(), Health::Ok)));
        let healthy = rollups(&schedule("Failed", "Complete"));
        assert!(healthy.contains(&("nightly".to_owned(), Health::Ok)));
        assert!(healthy.contains(&("older".to_owned(), Health::Fail)));
    }

    #[test]
    fn an_owner_that_was_not_read_has_no_readiness_and_its_jobs_still_list() {
        let mut snapshot = Snapshot {
            namespace: "p".to_owned(),
            ..Snapshot::default()
        };
        snapshot.owners = vec![k8up("Backup", "b", "2026-11-01T00:00:00Z", None, false)];
        let owner = owner_ref("k8up.io/v1", "Backup", "b");
        snapshot
            .insert(job("b-job", "2026-11-01T00:00:00Z", &owner, "Complete"))
            .unwrap();
        let project = crate::project(&snapshot);
        let [backup] = project.owners.as_slice() else {
            panic!("one owner: {:?}", project.owners);
        };
        assert_eq!(backup.readiness, None);
        assert_eq!(backup.id, "projects/p/objects/k8up.io/v1/backups/b");
        let [service] = project.services.as_slice() else {
            panic!("one service");
        };
        assert!(OwnerGraph::is_owned_job(&service.workload));
        assert_eq!(service.workload.owner_references[0].kind, "Backup");
    }

    #[test]
    fn a_cron_job_owns_its_runs_and_a_replica_set_is_no_owner() {
        let mut snapshot = Snapshot {
            namespace: "p".to_owned(),
            ..Snapshot::default()
        };
        snapshot
            .insert(json!({"apiVersion": "batch/v1", "kind": "CronJob",
                "metadata": meta("nightly", "2026-11-01T00:00:00Z", None),
                "spec": {"schedule": "@daily",
                         "jobTemplate": {"spec": {"template": {"spec": {"containers": []}}}}}}))
            .unwrap();
        let cron_job = owner_ref("batch/v1", "CronJob", "nightly");
        snapshot
            .insert(job(
                "nightly-1",
                "2026-11-01T00:00:00Z",
                &cron_job,
                "Failed",
            ))
            .unwrap();
        snapshot
            .insert(json!({"apiVersion": "v1", "kind": "Pod",
                "metadata": meta("web-1", "2026-11-01T00:00:00Z",
                                 Some(&owner_ref("apps/v1", "ReplicaSet", "web"))),
                "spec": {"containers": []}}))
            .unwrap();
        let project = crate::project(&snapshot);
        assert!(
            project.services.iter().any(
                |s| s.workload.kind == WorkloadKind::CronJob && s.status.health == Health::Fail
            )
        );
        let owners = project.owners;
        let [owner] = owners.as_slice() else {
            panic!("one owner: {owners:?}");
        };
        assert_eq!(owner.id, "projects/p/objects/batch/v1/cronjobs/nightly");
        assert_eq!(owner.rollup, Health::Fail);
    }

    #[test]
    fn a_cron_job_whose_newest_run_completes_is_ok_with_an_older_failed_pod_kept() {
        let mut snapshot = Snapshot {
            namespace: "p".to_owned(),
            ..Snapshot::default()
        };
        snapshot
            .insert(json!({"apiVersion": "batch/v1", "kind": "CronJob",
                "metadata": meta("nightly", "2026-11-01T00:00:00Z", None),
                "spec": {"schedule": "@daily",
                         "jobTemplate": {"spec": {"template": {"spec": {"containers": []}}}}}}))
            .unwrap();
        let cron_job = owner_ref("batch/v1", "CronJob", "nightly");
        for (run, created, ends) in [
            ("nightly-1", "2026-11-01T00:00:00Z", "Failed"),
            ("nightly-2", "2026-11-02T00:00:00Z", "Complete"),
        ] {
            snapshot.insert(job(run, created, &cron_job, ends)).unwrap();
        }
        snapshot
            .insert(json!({"apiVersion": "v1", "kind": "Pod",
                "metadata": meta("nightly-1-x", "2026-11-01T00:00:00Z",
                                 Some(&owner_ref("batch/v1", "Job", "nightly-1"))),
                "spec": {"containers": []}, "status": {"phase": "Failed"}}))
            .unwrap();
        let project = crate::project(&snapshot);
        let cron = project
            .services
            .iter()
            .find(|s| s.workload.kind == WorkloadKind::CronJob)
            .unwrap();
        assert_eq!(cron.status.word, zeabur_model::StatusWord::Scheduled);
        assert!(cron.pods.iter().any(|p| p.name == "nightly-1-x"));
        let owners = project.owners;
        let [owner] = owners.as_slice() else {
            panic!("one owner: {owners:?}");
        };
        assert_eq!(owner.rollup, Health::Ok);
    }

    #[test]
    fn a_failed_job_that_owns_a_config_map_is_still_an_older_run() {
        let mut snapshot = schedule("Failed", "Complete");
        snapshot
            .insert(json!({"apiVersion": "v1", "kind": "ConfigMap",
                "metadata": meta("older-job-env", "2026-11-02T00:00:00Z",
                                 Some(&owner_ref("batch/v1", "Job", "older-job")))}))
            .unwrap();
        let rollups = rollups(&snapshot);
        assert!(rollups.contains(&("older-job".to_owned(), Health::Fail)));
        assert!(rollups.contains(&("nightly".to_owned(), Health::Ok)));
    }

    #[test]
    fn a_job_replaced_under_the_same_name_lends_no_health_to_the_old_one() {
        let mut snapshot = Snapshot {
            namespace: "p".to_owned(),
            ..Snapshot::default()
        };
        let prune = owner_ref("k8up.io/v1", "Prune", "nightly");
        snapshot.owners = vec![
            k8up("Prune", "nightly", "2026-11-01T00:00:00Z", None, true),
            OwnerObject {
                api_version: "batch/v1".to_owned(),
                kind: "Job".to_owned(),
                resource: "jobs".to_owned(),
                metadata: serde_json::from_value(
                    json!({"name": "run", "namespace": "p", "uid": "uid-old"}),
                )
                .unwrap(),
                status: None,
            },
        ];
        let mut job = job("run", "2026-11-02T00:00:00Z", &prune, "Failed");
        job["metadata"]["uid"] = json!("uid-new");
        snapshot.insert(job).unwrap();
        let mut old_job = owner_ref("batch/v1", "Job", "run");
        old_job[0]["uid"] = json!("uid-old");
        snapshot
            .insert(json!({"apiVersion": "v1", "kind": "ConfigMap",
                "metadata": meta("run-env", "2026-11-01T00:00:00Z", Some(&old_job))}))
            .unwrap();
        let rollups = rollups(&snapshot);
        assert!(
            rollups.contains(&("run".to_owned(), Health::Idle)),
            "{rollups:?}"
        );
    }
}
