//! What is left of a plan whose apply stopped part way.
//!
//! Kubernetes has no transaction across objects, so an apply can stop after some of its writes.
//! The next plan is of the same changes, with the objects of the plan that stopped
//! ([`ResumedObject`]) and which of them are done.
//!
//! - **Done.** A write kube-apiserver confirmed is not planned again. The object is told by its
//!   `uid`, so one made again under the same name does not count as done.
//! - **A deletion whose object is gone.** What went with it can no longer be found from it: a
//!   Deployment that is gone selects no Service. The plan then deletes the other objects that the
//!   stopped plan was to delete, each only while it has the same `uid` and nothing else uses it.
//! - **A change that cannot be planned twice.** One refused because the object already is as it
//!   asks is done ([`as_asked`]). A hostname that is renamed is no longer there to rename: such a
//!   change counts as done when every other object of the stopped plan is planned ([`made_before`],
//!   [`all_planned`]). Otherwise its refusal stands.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use zeabur_graph::{Controller, controller_of};
use zeabur_model::status::group_of;
use zeabur_model::{HttpRouteExt as _, LocalObjectRef, RelationKind, WorkloadRef};

use crate::change::{Change, KeptReason, ObjectName, Plan, Target, Warning, Write};
use crate::checks::ResourceRef;
use crate::json::meta_of;
use crate::plan::{ErrorKind, PlanError, Planner};
use crate::tasks::manual_name;

/// An object of a plan whose apply stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ResumedObject {
    /// The object, as the plan names it.
    pub target: Target,
    /// Its `uid`: of the object the plan read, or, once written, of the object kube-apiserver
    /// answered. Without it, a creation that is done counts for any object of that name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// The plan deletes it.
    #[serde(default)]
    pub deletes: bool,
    /// Its write is done, and is not planned again.
    #[serde(default)]
    pub done: bool,
}

impl ResumedObject {
    /// The resource it is of.
    #[must_use]
    pub fn resource(&self) -> ResourceRef {
        let (group, version) = self
            .target
            .api_version
            .rsplit_once('/')
            .unwrap_or(("", &self.target.api_version));
        ResourceRef {
            group: group.to_owned(),
            version: version.to_owned(),
            resource: self.target.plural.clone(),
        }
    }

    /// Whether the stopped apply already asked for the deletion of `target`, now `uid`. The object
    /// can stay until its finalizers are done.
    pub(crate) fn deletion_done(&self, target: &Target, uid: Option<&str>) -> bool {
        self.deletes && self.done && self.target == *target && self.uid.as_deref() == uid
    }

    fn is(&self, resource: &ResourceRef, name: &str) -> bool {
        self.target.name == name && self.resource() == *resource
    }
}

/// The deletions of `resume` that are still to do.
pub fn left_deletions(resume: &[ResumedObject]) -> impl Iterator<Item = &ResumedObject> {
    resume.iter().filter(|o| o.deletes && !o.done)
}

/// Whether `refusal` says that the object already is as its change asks.
pub(crate) fn as_asked(resume: &[ResumedObject], refusal: &PlanError) -> bool {
    !resume.is_empty()
        && matches!(
            refusal.code.as_str(),
            "unchanged" | "no_changes" | "same_pages" | "already_current"
        )
}

/// Whether `refusal` of `change` can mean that the stopped apply already made it. A refused
/// deletion never does: its checks are what protects the object. Nor does a change of a workload
/// whose write is still to do.
pub(crate) fn made_before(resume: &[ResumedObject], change: &Change, refusal: &PlanError) -> bool {
    let pending = |workload: &WorkloadRef| {
        resume.iter().any(|o| {
            !o.done && o.target.kind == workload.kind.as_str() && o.target.name == workload.name
        })
    };
    matches!(refusal.kind, ErrorKind::Conflict | ErrorKind::NotFound)
        && !change.workload().is_some_and(pending)
        && !matches!(
            change,
            Change::Delete { .. } | Change::DeleteProject | Change::ForceDeleteProject
        )
        && resume.iter().any(|o| o.done && !o.deletes)
}

/// Whether `plan` has every creation and change of `resume` that is still to do.
pub(crate) fn all_planned(plan: &Plan, resume: &[ResumedObject]) -> bool {
    resume
        .iter()
        .filter(|o| !o.deletes && !o.done)
        .all(|o| plan.objects.iter().any(|p| p.target == o.target))
}

/// Takes the deletions `resume` says are done out of `plan`, with what its warnings say of them.
pub(crate) fn leave_out_deleted(plan: &mut Plan, resume: &[ResumedObject]) {
    let mut done = Vec::new();
    plan.objects.retain(|object| {
        let deleted = matches!(object.write, Write::Delete { .. })
            && resume
                .iter()
                .any(|o| o.deletion_done(&object.target, object.uid.as_deref()));
        if deleted {
            done.push(ObjectName::of(&object.target.kind, &object.target.name));
        }
        !deleted
    });
    if done.is_empty() {
        return;
    }
    plan.warnings.retain_mut(|warning| {
        if let Warning::DeletesOwned { objects, .. } = warning {
            objects.retain(|o| !done.contains(o));
            return !objects.is_empty();
        }
        if let Warning::DeletesDependents { target, .. } | Warning::StillUsed { target, .. } =
            warning
        {
            return !done.contains(target);
        }
        if let Warning::ClaimDataMayBeLost { claim, .. } = warning {
            return !done.contains(&ObjectName::of("PersistentVolumeClaim", claim));
        }
        true
    });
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

    /// The name of the run of `of`, a `kind`, that a person starts: the one the stopped apply's
    /// plan gave it, so that what is left does not start a second run, else a new one.
    pub(crate) fn run_name(&self, kind: &str, of: &str) -> String {
        let new = manual_name(of, self.input.now);
        let before_stamp = |name: &str| name.rsplit_once('-').map(|(base, _)| base.to_owned());
        let base = before_stamp(&new);
        self.resume
            .iter()
            .filter(|o| !o.deletes && o.target.kind == kind)
            .find(|o| before_stamp(&o.target.name) == base)
            .map_or(new, |o| o.target.name.clone())
    }

    /// The `uid` of the object `change` deletes, when the stopped apply's plan had it and it is
    /// gone: another object of that name is not the one the person reviewed.
    pub(crate) fn deleted_before(&self, change: &Change) -> Result<Option<String>, PlanError> {
        let Change::Delete { resource, name, .. } = change else {
            return Ok(None);
        };
        let resumed = self.resume.iter();
        let Some(uid) = resumed
            .filter(|o| o.deletes && o.is(resource, name))
            .find_map(|o| o.uid.clone())
        else {
            return Ok(None);
        };
        let now = self.uid_now(resource, name)?;
        Ok((now.as_ref() != Some(&uid)).then_some(uid))
    }

    /// Deletes what the stopped apply was still to delete with the objects of `gone`, by `uid`.
    pub(crate) fn delete_left(&mut self, gone: &[String]) -> Result<(), PlanError> {
        let deleting_service = self.resume.iter().any(|o| {
            o.deletes
                && o.uid.as_ref().is_some_and(|uid| gone.contains(uid))
                && crate::workload_of(&o.resource(), &o.target.name).is_some()
        });
        for left in left_deletions(self.resume) {
            let (resource, name) = (left.resource(), left.target.name.as_str());
            if self.objects.iter().any(|w| w.target == left.target)
                || left.uid.is_none()
                || self.uid_now(&resource, name)? != left.uid
            {
                continue;
            }
            if deleting_service && self.routes_elsewhere(&left.target, gone) {
                self.warnings.push(
                    crate::owned::Stay::new(&left.target.kind, name)
                        .because(KeptReason::RoutesElsewhere),
                );
                continue;
            }
            let (workloads, pods) = self.other_users(&left.target, gone);
            let route = self.route_served_by(&left.target);
            if workloads.is_empty() && pods.is_empty() && route.is_none() {
                self.delete(&resource, name, None)?;
            } else {
                self.warnings.push(Warning::Stays {
                    object: ObjectName::of(&left.target.kind, name),
                    reason: if route.is_some() {
                        KeptReason::UsedByRoute
                    } else {
                        KeptReason::Shared
                    },
                    workloads,
                    pods,
                    owner: route,
                    tool: None,
                    database: None,
                });
            }
        }
        Ok(())
    }

    fn routes_elsewhere(&self, target: &Target, gone: &[String]) -> bool {
        let goes = |name: &str| {
            self.deletes("Service", name)
                || self.resume.iter().any(|o| {
                    o.deletes
                        && o.target.api_version == "v1"
                        && o.target.kind == "Service"
                        && o.target.name == name
                        && o.uid.is_some()
                        && self
                            .input
                            .snapshot
                            .services
                            .iter()
                            .find(|s| s.metadata.name.as_deref() == Some(name))
                            .is_none_or(|s| {
                                s.metadata.uid == o.uid
                                    && (o.done || {
                                        let (workloads, pods) = self.other_users(&o.target, gone);
                                        workloads.is_empty() && pods.is_empty()
                                    })
                            })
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

    /// The Ingress that stays and has the Secret `target` as its certificate. It can lead to no
    /// workload, so [`Planner::other_users`] does not tell.
    fn route_served_by(&self, target: &Target) -> Option<ObjectName> {
        if target.kind != "Secret" {
            return None;
        }
        let ingresses = self.input.snapshot.ingresses.iter();
        ingresses
            .filter(|ingress| {
                ingress
                    .spec
                    .iter()
                    .flat_map(|s| s.tls.iter().flatten())
                    .any(|tls| tls.secret_name.as_ref() == Some(&target.name))
            })
            .filter(|ingress| {
                !self.resume.iter().any(|o| {
                    o.target.kind == "Ingress"
                        && o.deletion_done(&o.target, ingress.metadata.uid.as_deref())
                })
            })
            .filter_map(|ingress| ingress.metadata.name.as_deref())
            .find(|name| !self.deletes("Ingress", name))
            .map(|name| ObjectName::of("Ingress", name))
    }

    /// What uses `target` and does not go: the workloads, but those of an object of `gone`,
    /// which its garbage collection has not reached yet, and the pods of no workload or of one
    /// that cannot be told.
    fn other_users(&self, target: &Target, gone: &[String]) -> (Vec<WorkloadRef>, Vec<String>) {
        let object = LocalObjectRef::new(group_of(&target.api_version), &target.kind, &target.name);
        let goes = |workload: &WorkloadRef| {
            self.deletes(workload.kind.as_str(), &workload.name)
                || self.workload(workload).is_ok_and(|w| {
                    controller_of(w.meta()).is_some_and(|owner| gone.contains(&owner.uid))
                })
        };
        let by_template = self
            .evidence
            .relations_to(&object)
            .filter(|r| !matches!(r.kind, RelationKind::Owner | RelationKind::ThroughOwner))
            .map(|r| &r.workload);
        let mut workloads: BTreeSet<WorkloadRef> = by_template.cloned().collect();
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
        let mut pods = BTreeSet::new();
        for used in self.evidence.pods_using(&object) {
            match &used.controller {
                Controller::Workload(workload) => {
                    workloads.insert(workload.clone());
                }
                // A pod of what is gone, until the garbage collector deletes it.
                Controller::Absent(uid) if gone.contains(uid) => {}
                Controller::NoWorkload | Controller::Absent(_) | Controller::Unresolved => {
                    pods.insert(used.pod.clone());
                }
            }
        }
        workloads.retain(|w| !goes(w));
        (workloads.into_iter().collect(), pods.into_iter().collect())
    }
}
