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
    let rollup = Rollup {
        graph,
        found: &found,
        health: services
            .iter()
            .map(|s| {
                let workload = WorkloadRef {
                    kind: s.workload.kind,
                    name: s.workload.name.clone(),
                };
                (workload, s.status.health)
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

fn created(meta: &ObjectMeta) -> Option<Timestamp> {
    meta.creation_timestamp.as_ref().map(|time| time.0)
}

struct Rollup<'a> {
    graph: &'a OwnerGraph,
    found: &'a BTreeMap<&'a ObjectKey, OwnerObject>,
    health: BTreeMap<WorkloadRef, Health>,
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
        let own = health_of(self.found.get(key).and_then(readiness_of));
        let children = self.children(key, path);
        let mut newest: BTreeMap<&str, &Child<'_>> = BTreeMap::new();
        let mut worst = own;
        for child in &children {
            if child.completes {
                let slot = newest.entry(child.key.kind.as_str()).or_insert(child);
                if (child.created, &child.key.name) > (slot.created, &slot.key.name) {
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
                health: self.of(key, path),
                completes: !below.is_empty() && below.iter().all(|child| child.completes),
                created: created(&object.metadata),
            });
        }
        let kind = workload_kind(key)?;
        let health = *self.health.get(&WorkloadRef {
            kind,
            name: key.name.clone(),
        })?;
        Some(Child {
            key,
            health,
            completes: kind == WorkloadKind::Job,
            created: self.jobs.get(key).copied().flatten(),
        })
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
        .map(|with| with.status)
        .unwrap_or_default();
    Some(OwnerObject {
        api_version: K::API_VERSION.to_owned(),
        kind: K::KIND.to_owned(),
        resource: K::URL_PATH_SEGMENT.to_owned(),
        metadata: object.metadata().clone(),
        status: Some(status),
    })
}
