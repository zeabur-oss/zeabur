//! What a deletion takes that its objects do not say: who connects to it, and how large and how
//! well backed up its disks are.

use std::collections::BTreeSet;

use zeabur_graph::Snapshot;
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::api::core::v1::PersistentVolumeClaim;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::WorkloadRef;
use zeabur_modules::backups::{Coverage, Outcome, TargetKind};
use zeabur_modules::database_standing::BackupState;
use zeabur_modules::databases::DatabaseProvider;
use zeabur_plan::{KeptReason, ObjectName, Plan, Warning, Write};

use super::{DataFacts, DeletionFacts, LastBackup};
use crate::cluster::catalog;
use crate::projects::backups::{self, ProjectBackups};
use crate::projects::databases::{self, DatabaseList};
use crate::projects::readers::{Root, Users};

const CLAIM: &str = "PersistentVolumeClaim";

/// The facts of what `plan` deletes, or offers to delete; `None` when that is neither a service nor
/// data. The backups are read only when data is in question.
pub(in super::super) async fn facts(
    cluster: &dyn Cluster,
    catalog: &catalog::Current,
    snapshot: &Snapshot,
    plan: &Plan,
    now: Timestamp,
) -> Option<DeletionFacts> {
    let gone = plan
        .objects
        .iter()
        .filter(|o| matches!(o.write, Write::Delete { .. }));
    let mut workloads = BTreeSet::new();
    let mut data: BTreeSet<(TargetKind, ObjectName)> = offered_disks(plan);
    for object in gone {
        let target = &object.target;
        let name = ObjectName {
            kind: target.kind.clone(),
            name: target.name.clone(),
        };
        if target.kind == CLAIM {
            data.insert((TargetKind::Volume, name));
        } else if DatabaseProvider::of(&target.api_version, &target.kind).is_some() {
            data.insert((TargetKind::Database, name));
        } else {
            workloads.extend(super::workload_of(object));
        }
    }
    if workloads.is_empty() && data.is_empty() {
        return None;
    }
    let backups = if data.is_empty() {
        None
    } else {
        backups::of_snapshot(cluster, &catalog.components, snapshot, now, None)
            .await
            .ok()
    };
    let affected = database_users(cluster, catalog, snapshot, &data)
        .await
        .map(|mut users| {
            users.append(&mut callers(snapshot, &workloads));
            users.into_iter().collect()
        });
    Some(DeletionFacts {
        affected,
        data: data
            .into_iter()
            .map(|(kind, object)| DataFacts {
                size: size(snapshot, &object),
                last_backup: last_backup(backups.as_ref(), kind, &object.name),
                object,
            })
            .collect(),
    })
}

/// The disks the person may choose to delete with the service.
fn offered_disks(plan: &Plan) -> BTreeSet<(TargetKind, ObjectName)> {
    plan.warnings
        .iter()
        .filter_map(|warning| {
            let Warning::Stays {
                object,
                reason: KeptReason::NotSelected,
                ..
            } = warning
            else {
                return None;
            };
            (object.kind == CLAIM).then(|| (TargetKind::Volume, object.clone()))
        })
        .collect()
}

/// The services that connect to one of `gone` and stay.
fn callers(snapshot: &Snapshot, gone: &BTreeSet<WorkloadRef>) -> BTreeSet<WorkloadRef> {
    if gone.is_empty() {
        return BTreeSet::new();
    }
    zeabur_graph::project(snapshot)
        .connections
        .into_iter()
        .filter(|c| gone.contains(&c.to) && !gone.contains(&c.from))
        .map(|c| c.from)
        .collect()
}

/// The services that use a database in `data`; `None` when the databases do not read.
async fn database_users(
    cluster: &dyn Cluster,
    catalog: &catalog::Current,
    snapshot: &Snapshot,
    data: &BTreeSet<(TargetKind, ObjectName)>,
) -> Option<BTreeSet<WorkloadRef>> {
    let gone: BTreeSet<&str> = data
        .iter()
        .filter(|(kind, _)| *kind == TargetKind::Database)
        .map(|(_, object)| object.name.as_str())
        .collect();
    if gone.is_empty() {
        return Some(BTreeSet::new());
    }
    let components = &catalog.components;
    let found = databases::read_found(cluster, components, &snapshot.namespace, |_| true)
        .await
        .ok()?;
    let read = DatabaseList::new(found, snapshot);
    let services = zeabur_graph::project(snapshot).services;
    let roots: Vec<Root<'_>> = read.items.iter().map(Root::from).collect();
    let listed = |name: &&str| read.items.iter().any(|d| d.id.name == **name);
    if !gone.iter().all(listed) {
        return None;
    }
    let users = read
        .items
        .iter()
        .zip(Users::new(snapshot, &services).of_each(&roots))
        .filter(|(database, _)| gone.contains(database.id.name.as_str()))
        .flat_map(|(_, readers)| readers)
        .map(|reader| reader.workload)
        .collect();
    Some(users)
}

fn size(snapshot: &Snapshot, object: &ObjectName) -> Option<String> {
    let claim = snapshot
        .persistent_volume_claims
        .iter()
        .find(|c| object.kind == CLAIM && c.metadata.name.as_ref() == Some(&object.name))?;
    capacity(claim)
}

/// What the volume has, else what the claim asks for.
fn capacity(claim: &PersistentVolumeClaim) -> Option<String> {
    let has = claim.status.as_ref().and_then(|s| s.capacity.as_ref());
    let asks = claim
        .spec
        .as_ref()
        .and_then(|s| s.resources.as_ref()?.requests.as_ref());
    [has, asks]
        .into_iter()
        .flatten()
        .find_map(|sizes| sizes.get("storage"))
        .map(|size| size.0.clone())
}

/// The newest backup: a stored one, else a run that succeeded. There is none only when everything
/// that could show one was read. `None` for a disk of a database, which is backed up with it.
fn last_backup(
    backups: Option<&ProjectBackups>,
    kind: TargetKind,
    name: &str,
) -> Option<LastBackup> {
    let Some(all) = backups else {
        return Some(LastBackup::Unread);
    };
    let is = |c: &&Coverage| c.target.kind == kind && c.target.name == name;
    all.coverage
        .iter()
        .find(is)
        .map(|found| newest(all, found, kind))
}

fn newest(all: &ProjectBackups, found: &Coverage, kind: TargetKind) -> LastBackup {
    let standing = found.standing.as_ref().and_then(|s| s.restorable_to);
    if let Some(at) = found.restorable_to.or(standing) {
        return LastBackup::Restorable { at };
    }
    let finished = found
        .points
        .iter()
        .filter(|run| run.outcome == Outcome::Succeeded)
        .find_map(|run| run.finished_at);
    if let Some(at) = finished {
        return LastBackup::Finished { at };
    }
    let hidden = all.errors.iter().any(|error| match kind {
        TargetKind::Volume => error
            .details
            .as_ref()
            .is_none_or(|d| matches!(d.group.as_str(), "" | "k8up.io" | "velero.io")),
        TargetKind::Database | TargetKind::Namespace => false,
    });
    if found.state == BackupState::Unknown || !found.errors.is_empty() || found.backed_up || hidden
    {
        LastBackup::Unread
    } else {
        LastBackup::None
    }
}
