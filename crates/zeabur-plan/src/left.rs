//! What uses the objects that the rest of a stopped apply still deletes.
//!
//! The first plan finds what only a service uses from the service. Once that is gone, a
//! Deployment that no longer exists selects no Service, so the question is asked of each object
//! that is left: whether something that stays uses it.

use std::collections::BTreeSet;

use zeabur_graph::{Controller, controller_of};
use zeabur_model::kernel::object::api_group;
use zeabur_model::{HttpRouteExt as _, LocalObjectRef, RelationKind};

use crate::change::{Target, Write};
use crate::checks::ResourceRef;
use crate::json::meta_of;
use crate::plan::{ErrorKind, Input, PlanError, Planner};

/// The first deletion of `left`, by its place, whose object something else uses now. `done` holds
/// the writes the apply made before it stopped.
///
/// An object that is gone, or that was made again under the same name, is passed over: the
/// precondition of its deletion decides.
///
/// # Errors
///
/// As [`crate::plan()`] of the deletions: when a controller or a tool owns one of the objects, or
/// the routes could not be read.
pub fn used_since(
    input: Input<'_>,
    done: &[(&Target, &Write)],
    left: &[(&Target, &Write)],
) -> Result<Option<usize>, PlanError> {
    let mut planner = Planner::new(input, &crate::Conventions::ZEABUR);
    let mut deleting = Vec::new();
    let mut gone = done.to_vec();
    for (index, (target, write)) in left.iter().enumerate() {
        let Write::Delete { uid, .. } = write else {
            continue;
        };
        let resource = target.resource();
        if planner.uid_now(&resource, &target.name)? == *uid {
            // The deletion of a database or a store has its disks with it.
            if !planner.deletes(&target.kind, &target.name) {
                planner.delete(&resource, &target.name, None)?;
            }
            deleting.push((index, *target));
        }
        gone.push((target, write));
    }
    Ok(deleting
        .into_iter()
        .find(|(_, target)| planner.stays_in_use(target, &gone))
        .map(|(index, _)| index))
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    /// The `uid` of the object as it is now; `None` when there is none.
    fn uid_now(&self, resource: &ResourceRef, name: &str) -> Result<Option<String>, PlanError> {
        match self.deletable_object(resource, name) {
            Ok(object) => Ok(meta_of(&object)?.uid),
            Err(e) if e.kind == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn stays_in_use(&self, target: &Target, done: &[(&Target, &Write)]) -> bool {
        self.routes_elsewhere(target, done)
            || self.serves_an_ingress(target, done)
            || self.has_other_users(target, done)
    }

    /// Whether `target` is a route that also sends to a Service that stays.
    fn routes_elsewhere(&self, target: &Target, done: &[(&Target, &Write)]) -> bool {
        let services = &self.input.snapshot.services;
        let goes = |name: &str| {
            let now = services
                .iter()
                .find(|s| s.metadata.name.as_deref() == Some(name));
            let uid = now.and_then(|s| s.metadata.uid.as_deref());
            self.deletes("Service", name)
                || deletions(done).any(|(o, deleted)| {
                    o.kind == "Service"
                        && o.api_version == "v1"
                        && o.name == name
                        && (now.is_none() || uid == Some(deleted))
                })
        };
        match target.kind.as_str() {
            "HTTPRoute" => self
                .input
                .http_routes
                .iter()
                .find(|r| r.route_name() == target.name)
                .is_some_and(|r| !r.spec_reads() || !r.routes_only_to(goes)),
            "Ingress" => self
                .input
                .snapshot
                .ingresses
                .iter()
                .find(|r| r.metadata.name.as_ref() == Some(&target.name))
                .is_some_and(|r| !zeabur_graph::ingress_routes_only_to(r, goes)),
            _ => false,
        }
    }

    /// Whether an Ingress that stays has the Secret `target` as its certificate. It can lead to no
    /// workload, so [`Planner::has_other_users`] does not tell.
    fn serves_an_ingress(&self, target: &Target, done: &[(&Target, &Write)]) -> bool {
        target.kind == "Secret"
            && self.input.snapshot.ingresses.iter().any(|ingress| {
                let mut tls = ingress.spec.iter().flat_map(|s| s.tls.iter().flatten());
                let meta = &ingress.metadata;
                let goes = self.deletes("Ingress", meta.name.as_deref().unwrap_or_default())
                    || is_deleted(done, meta.uid.as_deref());
                !goes && tls.any(|tls| tls.secret_name.as_ref() == Some(&target.name))
            })
    }

    /// Whether a workload or a pod that stays uses `target`. A workload of a deleted object goes
    /// too, once the garbage collector reaches it. So does a pod of a workload the apply changed.
    fn has_other_users(&self, target: &Target, done: &[(&Target, &Write)]) -> bool {
        let object =
            LocalObjectRef::new(api_group(&target.api_version), &target.kind, &target.name);
        let mut workloads: BTreeSet<_> = self
            .evidence
            .relations_to(&object)
            .filter(|r| !matches!(r.kind, RelationKind::Owner | RelationKind::ThroughOwner))
            .map(|r| r.workload.clone())
            .collect();
        // An HTTPRoute is no part of the snapshot: it is used by what its Services select.
        for route in self.input.http_routes {
            if target.kind != "HTTPRoute" || route.metadata.name.as_ref() != Some(&target.name) {
                continue;
            }
            for service in route.local_services() {
                let service = LocalObjectRef::new("", "Service", service);
                let selected = self.evidence.relations_to(&service);
                workloads.extend(selected.map(|r| r.workload.clone()));
            }
        }
        let mut other_pod = false;
        for used in self.evidence.pods_using(&object) {
            match &used.controller {
                Controller::Workload(workload) => {
                    let changed = done
                        .iter()
                        .any(|(o, _)| o.kind == workload.kind.as_str() && o.name == workload.name);
                    if !changed {
                        workloads.insert(workload.clone());
                    }
                }
                // A pod of what is gone, until the garbage collector deletes it.
                Controller::Absent(uid) if is_deleted(done, Some(uid)) => {}
                Controller::NoWorkload | Controller::Absent(_) | Controller::Unresolved => {
                    other_pod = true;
                }
            }
        }
        workloads.retain(|workload| {
            !self.deletes(workload.kind.as_str(), &workload.name)
                && !self.workload(workload).is_ok_and(|w| {
                    let owner = controller_of(w.meta()).map(|owner| owner.uid.as_str());
                    is_deleted(done, w.meta().uid.as_deref()) || is_deleted(done, owner)
                })
        });
        other_pod || !workloads.is_empty()
    }
}

/// The objects that `done` deleted, each with the `uid` it had.
fn deletions<'a>(
    done: &'a [(&'a Target, &'a Write)],
) -> impl Iterator<Item = (&'a Target, &'a str)> {
    done.iter().filter_map(|(target, write)| {
        let Write::Delete { uid, .. } = write else {
            return None;
        };
        Some((*target, uid.as_deref()?))
    })
}

fn is_deleted(done: &[(&Target, &Write)], uid: Option<&str>) -> bool {
    uid.is_some_and(|uid| deletions(done).any(|(_, deleted)| deleted == uid))
}
