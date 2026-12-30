//! The owners that a project's objects name but the project read does not hold, such as a K8up
//! `Backup` that controls a Job: each found through discovery and read as the person
//! ([`zeabur_graph::OwnerGraph::named_owners`]). Their own owners are read in the next round, up
//! to the roots.
//!
//! An owner the person may not read, or that is gone, stays as its dependents name it, without a
//! status. An owner of a kind the cluster does not serve is left out.

use std::collections::BTreeSet;

use futures_util::StreamExt as _;
use serde::Deserialize;
use zeabur_graph::{ObjectKey, OwnerGraph, OwnerObject, Snapshot};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ServedResource};
use zeabur_model::readiness::GenericStatus;

/// How many owners are read at the same time.
const CONCURRENCY: usize = 8;

/// The owners that `snapshot`'s objects name, for `snapshot.owners`.
pub(crate) async fn read(cluster: &dyn Cluster, snapshot: &Snapshot) -> Vec<OwnerObject> {
    let mut graph = OwnerGraph::new(snapshot);
    let mut owners = Vec::new();
    let mut served: Option<Vec<ServedResource>> = None;
    let mut tried = BTreeSet::new();
    loop {
        let wanted: Vec<ObjectKey> = graph
            .named_owners()
            .into_iter()
            .filter(|key| !graph.is_read(key) && !tried.contains(*key))
            .cloned()
            .collect();
        if wanted.is_empty() {
            return owners;
        }
        tried.extend(wanted.iter().cloned());
        if served.is_none() {
            let Ok(found) = cluster.served_resources().await else {
                return owners;
            };
            served = Some(found);
        }
        let served = served.as_deref().unwrap_or_default();
        let to_read: Vec<(ObjectKey, ServedResource)> = wanted
            .into_iter()
            .filter_map(|key| {
                let resource = served
                    .iter()
                    .find(|s| s.namespaced && s.group == key.group && s.kind == key.kind)?;
                Some((key, resource.clone()))
            })
            .collect();
        let found: Vec<OwnerObject> = futures_util::stream::iter(to_read)
            .map(|(key, resource)| async move { one(cluster, key, resource).await })
            .buffered(CONCURRENCY)
            .collect()
            .await;
        for owner in &found {
            graph.insert_object(&owner.api_version, &owner.kind, &owner.metadata);
        }
        owners.extend(found);
    }
}

/// The parts of any object that an owner keeps.
#[derive(Deserialize)]
struct Object {
    metadata: ObjectMeta,
    #[serde(default)]
    status: GenericStatus,
}

async fn one(cluster: &dyn Cluster, key: ObjectKey, served: ServedResource) -> OwnerObject {
    let resource = served.as_ref();
    let read = cluster
        .get_object(&resource, Some(&key.namespace), &key.name)
        .await
        .ok()
        .flatten()
        .and_then(|object| serde_json::to_value(object).ok())
        .and_then(|value| serde_json::from_value::<Object>(value).ok())
        .filter(|object| object.metadata.uid.as_deref() == Some(key.uid.as_str()));
    let (metadata, status) = match read {
        Some(object) => (object.metadata, Some(object.status)),
        None => (
            ObjectMeta {
                namespace: Some(key.namespace),
                name: Some(key.name),
                uid: Some(key.uid),
                ..ObjectMeta::default()
            },
            None,
        ),
    };
    OwnerObject {
        api_version: resource.api_version(),
        kind: resource.kind,
        resource: resource.resource,
        metadata,
        status,
    }
}
