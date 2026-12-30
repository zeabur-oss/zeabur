//! What a plan reads before it deletes an object store or revokes one of its keys (`Delete { owned:
//! true }` on a `Seaweed` or an `S3Credentials`): the objects that go with it, from the store as it
//! is now, and the services that lose it. And the Secrets that an operator would make under a name
//! that is taken.

use std::borrow::Cow;
use std::collections::BTreeSet;

use zeabur_apply::refusals::already_exist;
use zeabur_core::problem::{Kind, Problem, ProblemAt, Status};
use zeabur_graph::{Snapshot, controller_of};
use zeabur_kube::Cluster;
use zeabur_model::{ObjectReference, Reader};
use zeabur_modules::cloudnative_pg;
use zeabur_modules::seaweedfs::{self, AccessKey, ObjectStorage, Revocation};
use zeabur_plan::made::LABELS;
use zeabur_plan::{Change, Fetched, ObjectName, Plan, PlanRequest, Warning, Write};

use super::ReviewedWrite;
use super::deletions::{deleted, unread_users};
use super::made::{fetched, plan_resource};
use crate::error::ApiError;
use crate::projects::object_storage::{self, Listed};
use crate::projects::readers::{Root, Users};

/// A request with the objects that go with the stores and keys it deletes.
pub(super) struct Expanded<'a> {
    pub(super) request: Cow<'a, PlanRequest>,
    /// The change of the person's request that each change comes from.
    asked: Vec<usize>,
    /// The operator's objects, so the plan does not read again those it deletes.
    pub(super) objects: Vec<Fetched>,
    /// The services that lose the store or key, and what could not be read.
    pub(super) warnings: Vec<Warning>,
}

impl Expanded<'_> {
    /// `error`, at the change of the person's request.
    pub(super) fn at_asked(&self, mut error: ApiError) -> ApiError {
        if let Some(at) = &mut error.0.at
            && let Some(asked) = self.asked.get(at.change)
        {
            at.change = *asked;
        }
        error
    }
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
        asked: Vec::new(),
        objects: Vec::new(),
        warnings: Vec::new(),
    };
    if !request.changes.iter().any(|change| {
        matches!(change, Change::Delete { resource, owned: true, .. }
            if [&seaweeds, &credentials].contains(&resource))
    }) {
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
    unread.extend(listed.unlisted());

    let mut changes: Vec<(usize, Change)> = Vec::new();
    for (at, change) in request.changes.iter().enumerate() {
        let Change::Delete {
            resource,
            name,
            owned: true,
            ..
        } = change
        else {
            changes.push((at, change.clone()));
            continue;
        };
        let missing = unread.iter().cloned();
        if *resource == seaweeds
            && let Some((store, users)) = stores.iter().zip(&readers).find(|(s, _)| s.name == *name)
        {
            let objects = take(&mut changes, request, at, store.parts());
            changes.push((at, change.clone()));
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
        } else if *resource == credentials && listed.has(&seaweedfs::CREDENTIALS, name) {
            let key = stores
                .iter()
                .flat_map(|store| &store.keys)
                .find(|key| key.name == *name);
            let objects = revoked(key).map_err(|why| refused(at, name, &why))?;
            take(&mut changes, request, at, objects);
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
            changes.push((at, change.clone()));
        }
    }
    let (asked, changes) = changes.into_iter().unzip();
    out.asked = asked;
    out.request = Cow::Owned(PlanRequest { changes });
    out.objects = objects(&listed);
    Ok(out)
}

/// Adds a deletion of each of `parts`, for the change `at` of `request`, that `request` itself does
/// not have, and names those it adds.
fn take<'a>(
    changes: &mut Vec<(usize, Change)>,
    request: &PlanRequest,
    at: usize,
    parts: impl IntoIterator<Item = &'a ObjectReference>,
) -> Vec<ObjectName> {
    let mut added = Vec::new();
    for part in parts {
        let Some(read) = seaweedfs::MODULE.reads.iter().find(|r| r.kind == part.kind) else {
            continue;
        };
        let resource = plan_resource(read);
        let same = |change: &Change| {
            matches!(change, Change::Delete { resource: of, name, owned: false, .. }
                if *of == resource && *name == part.name)
        };
        if !request.changes.iter().any(same) && !changes.iter().any(|(_, change)| same(change)) {
            changes.push((at, Change::delete(resource, part.name.clone())));
            added.push(ObjectName {
                kind: part.kind.clone(),
                name: part.name.clone(),
            });
        }
    }
    added
}

fn objects(listed: &Listed) -> Vec<Fetched> {
    listed
        .objects()
        .filter_map(|(read, object)| fetched(read, &plan_resource(read), object.clone()))
        .collect()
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
fn revoked(key: Option<&AccessKey>) -> Result<&[ObjectReference], String> {
    match key.map(|key| &key.revocation) {
        Some(Revocation::Deletes { objects }) => Ok(objects),
        Some(Revocation::Retained) => {
            Err("its reclaimPolicy keeps the key in the store after the object is gone".to_owned())
        }
        Some(Revocation::Shared { by }) => Err(format!("S3Credentials {by} has the same key")),
        Some(Revocation::Unread) => {
            Err("some objects of the store could not be read, and may use the same key".to_owned())
        }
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

/// Refuses (`409`) an apply that would leave behind an object that was added to a deleted store
/// since the review: `fresh` deletes it and `reviewed` does not.
pub(super) fn refuse_added_parts(
    reviewed: &[ReviewedWrite],
    fresh: &[ReviewedWrite],
) -> Result<(), ApiError> {
    let added = fresh.iter().find(|f| {
        matches!(f.write, Write::Delete { .. })
            && f.target.api_version == seaweedfs::API_VERSION
            && !reviewed.iter().any(|r| r.target == f.target)
    });
    let Some(added) = added else {
        return Ok(());
    };
    Err(ApiError::from(Problem::new(
        Kind::Conflict,
        format!(
            "{} {} was added since you reviewed this deletion. Review the plan again.",
            added.target.kind, added.target.name
        ),
    )))
}

/// Refuses (`409`) a plan that creates a database or an access key whose operator then writes its
/// password or key into a Secret that something else already has. The operator would fail, or take
/// the values of that Secret.
pub(super) fn refuse_taken_secrets(
    plan: &Plan,
    snapshot: &Snapshot,
    project: &str,
) -> Result<(), ApiError> {
    let mut made: BTreeSet<String> = BTreeSet::new();
    for object in &plan.objects {
        let Write::Create { body } = &object.write else {
            continue;
        };
        let read = || serde_json::from_value(body.clone()).ok();
        let secret = match object.target.kind.as_str() {
            "S3Credentials" => read().and_then(|o| seaweedfs::made_secret(project, &o)),
            "Cluster" => read().and_then(|o| cloudnative_pg::made_secret(&o)),
            _ => None,
        };
        let Some(secret) = secret else { continue };
        let taken = snapshot.secret(&secret).is_some_and(|found| {
            let labels = found.metadata.labels.as_ref();
            controller_of(&found.metadata).map_or_else(
                || labels.is_some_and(|labels| LABELS.iter().any(|l| labels.contains_key(*l))),
                // What a plan that stopped part way made has its own Secret.
                |owner| owner.kind != object.target.kind || owner.name != object.target.name,
            )
        });
        if taken || !made.insert(secret.clone()) {
            return Err(already_exist(&format!("Secret {secret}"), project).into());
        }
    }
    Ok(())
}
