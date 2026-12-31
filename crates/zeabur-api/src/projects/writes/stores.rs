//! What a plan reads before it deletes an object store or revokes one of its keys (`Delete { owned:
//! true }` on a `Seaweed` or an `S3Credentials`): the objects that go with it, from the store as it
//! is now, and the services that lose it.

use std::borrow::Cow;
use std::collections::BTreeSet;

use zeabur_core::problem::{Kind, Problem, ProblemAt, Status};
use zeabur_graph::Snapshot;
use zeabur_kube::Cluster;
use zeabur_model::{ObjectReference, Reader};
use zeabur_modules::seaweedfs::{self, AccessKey, ObjectStorage, Revocation};
use zeabur_plan::{Change, ObjectName, PlanRequest, Warning};

use super::deletions::{deleted, unread_users};
use super::made::plan_resource;
use crate::error::ApiError;
use crate::projects::object_storage;
use crate::projects::readers::{Root, Users};

/// A request with the objects that go with the stores and keys it deletes.
pub(super) struct Expanded<'a> {
    pub(super) request: Cow<'a, PlanRequest>,
    /// The services that lose the store or key, and what could not be read.
    pub(super) warnings: Vec<Warning>,
}

impl Expanded<'_> {
    fn warn(
        &mut self,
        request: &PlanRequest,
        kind: &str,
        name: &str,
        users: &[Reader],
        missing: Vec<String>,
        keys: &[AccessKey],
    ) {
        let target = ObjectName {
            kind: kind.to_owned(),
            name: name.to_owned(),
        };
        let workloads: Vec<_> = users
            .iter()
            .map(|reader| reader.workload.clone())
            .filter(|workload| {
                !deleted(request).any(|(resource, name)| {
                    zeabur_plan::workload_of(resource, name).as_ref() == Some(workload)
                })
            })
            .collect();
        if !workloads.is_empty() {
            self.warnings.push(Warning::StillUsed {
                target: target.clone(),
                workloads,
            });
        }
        let projects: BTreeSet<String> = keys
            .iter()
            .filter_map(|key| key.secret_namespace.clone())
            .collect();
        if !(missing.is_empty() && projects.is_empty()) {
            self.warnings.push(Warning::UsersUnread {
                target,
                resources: missing,
                projects: projects.into_iter().collect(),
            });
        }
    }
}

/// Whether `change` deletes a store or revokes a key with what goes with it.
fn takes_parts(change: &Change) -> bool {
    matches!(change, Change::Delete { resource, owned: true, .. }
        if [&seaweedfs::SEAWEEDS, &seaweedfs::CREDENTIALS].map(plan_resource).contains(resource))
}

/// Refuses (`400`) such a deletion next to other changes: what goes with it is planned before it,
/// so the others would not keep the place by which a fill or a problem names them.
pub(super) fn refuse_others(request: &PlanRequest) -> Result<(), ApiError> {
    if request.changes.len() > 1 && request.changes.iter().any(takes_parts) {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "Deleting object storage or revoking an access key is planned on its own.",
        )));
    }
    Ok(())
}

/// `request` with each deletion of a store or of a key, with what goes with it, spelled out.
pub(super) async fn with_parts<'a>(
    cluster: &dyn Cluster,
    project: &str,
    request: &'a PlanRequest,
    snapshot: &Snapshot,
    unreadable: &[Status],
) -> Result<Expanded<'a>, ApiError> {
    let (seaweeds, credentials) = (
        plan_resource(&seaweedfs::SEAWEEDS),
        plan_resource(&seaweedfs::CREDENTIALS),
    );
    let mut out = Expanded {
        request: Cow::Borrowed(request),
        warnings: Vec::new(),
    };
    if !request.changes.iter().any(takes_parts) {
        return Ok(out);
    }
    let listed = object_storage::read(cluster, project)
        .await
        .map_err(|e| ApiError::from(e.into_problem(&format!("object storage of {project}"))))?;
    let stores = listed.stores(project);
    let services = zeabur_graph::project(snapshot).services;
    let users = Users::new(snapshot, &services);
    let roots: Vec<Root<'_>> = stores.iter().map(Root::from).collect();
    let readers = users.of_each(&roots);
    let mut unread: BTreeSet<String> = unread_users(unreadable).into_iter().collect();
    let unread_parts: Vec<String> = listed.unlisted().collect();
    unread.extend(unread_parts.iter().cloned());

    let mut changes: Vec<Change> = Vec::new();
    for (at, change) in request.changes.iter().enumerate() {
        let Change::Delete {
            resource,
            name,
            owned: true,
            ..
        } = change
        else {
            changes.push(change.clone());
            continue;
        };
        let missing = unread.iter().cloned();
        if *resource == seaweeds
            && let Some((store, users)) = stores.iter().zip(&readers).find(|(s, _)| s.name == *name)
        {
            let objects = take(&mut changes, request, store.parts());
            changes.push(change.clone());
            if !objects.is_empty() {
                out.warnings.push(Warning::DeletesOwned {
                    target: ObjectName {
                        kind: "Seaweed".to_owned(),
                        name: name.clone(),
                    },
                    objects,
                });
            }
            let missing = missing.chain(unknown(store)).collect();
            out.warn(request, "Seaweed", name, users, missing, &store.keys);
        } else if *resource == credentials
            && (stores.is_empty() || listed.has_key(name) || !unread_parts.is_empty())
        {
            // Without a store here, `read` lists no keys: this one is of a store elsewhere.
            let key = stores
                .iter()
                .flat_map(|store| &store.keys)
                .find(|key| key.name == *name);
            let objects = revoked(key, &unread_parts).map_err(|why| refused(at, name, &why))?;
            take(&mut changes, request, objects);
            let users: Vec<Reader> = key
                .and_then(|key| key.secret.as_deref())
                .map_or_else(Vec::new, |secret| {
                    users.of_secret(seaweedfs::SEAWEEDS.group, secret)
                });
            let keys = key.map_or(&[][..], std::slice::from_ref);
            out.warn(
                request,
                "S3Credentials",
                name,
                &users,
                missing.collect(),
                keys,
            );
        } else {
            changes.push(change.clone());
        }
    }
    out.request = Cow::Owned(PlanRequest { changes });
    Ok(out)
}

/// Adds a deletion of each of `parts` that `request` itself does not have, and names those it adds.
fn take<'a>(
    changes: &mut Vec<Change>,
    request: &PlanRequest,
    parts: impl IntoIterator<Item = &'a ObjectReference>,
) -> Vec<ObjectName> {
    let mut added = Vec::new();
    for part in parts {
        let Some(read) = seaweedfs::MODULE.reads.iter().find(|r| r.kind == part.kind) else {
            continue;
        };
        let resource = plan_resource(read);
        let is_part = |change: &&Change| {
            matches!(change, Change::Delete { resource: of, name, .. }
                if *of == resource && *name == part.name)
        };
        // A revoked key is one of its own parts: its deletion keeps the version it was asked for.
        let (uid, resource_version) = match request.changes.iter().find(is_part) {
            Some(Change::Delete { owned: false, .. }) => continue,
            Some(Change::Delete {
                uid,
                resource_version,
                ..
            }) => (uid.clone(), resource_version.clone()),
            _ => (None, None),
        };
        if !changes.iter().any(|change| is_part(&change)) {
            changes.push(Change::Delete {
                resource,
                name: part.name.clone(),
                resource_version,
                uid,
                owned: false,
                with: None,
            });
            added.push(ObjectName {
                kind: part.kind.clone(),
                name: part.name.clone(),
            });
        }
    }
    added
}

/// The objects that do not read and may be the store's.
fn unknown(store: &ObjectStorage) -> impl Iterator<Item = String> {
    store
        .errors
        .iter()
        .filter_map(|error| error.details.as_ref())
        .filter(|details| !details.name.is_empty())
        .map(|details| format!("{} {}", details.kind, details.name))
}

/// The objects that go when `key` is revoked, or why it cannot be.
fn revoked<'a>(
    key: Option<&'a AccessKey>,
    unread: &[String],
) -> Result<&'a [ObjectReference], String> {
    match key.map(|key| &key.revocation) {
        Some(Revocation::Deletes { objects }) => Ok(objects),
        Some(Revocation::Retained) => {
            Err("its reclaimPolicy keeps the key in the store after the object is gone".to_owned())
        }
        Some(Revocation::Shared { by }) => Err(format!("S3Credentials {by} has the same key")),
        Some(Revocation::Unread) => {
            Err("some objects of the store could not be read, and may use the same key".to_owned())
        }
        None if !unread.is_empty() => Err(format!("could not list {}", unread.join(", "))),
        None => Err("its store is not in this project".to_owned()),
    }
}

fn refused(change: usize, name: &str, why: &str) -> ApiError {
    ApiError::from(Problem {
        at: Some(ProblemAt {
            change,
            line: None,
            field: None,
        }),
        ..Problem::new(
            Kind::Refused,
            format!("Deleting S3Credentials {name} does not revoke the key: {why}."),
        )
    })
}
