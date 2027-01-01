//! Why a Job failed, from the objects' own status, which outlives the Events: kube-apiserver
//! deletes an Event after `--event-ttl` (one hour by default) [k8s-event-ttl].
//!
//! A Job that stopped says so in its `Failed` condition (`reason` and `message`)
//! [k8s-job-conditions]. The object that controls the Job (a K8up `Prune`, an operator's backup)
//! records the cause in its own `status.conditions`, often in more words than the Job has.
//!
//! [k8s-event-ttl]: https://kubernetes.io/docs/reference/command-line-tools-reference/kube-apiserver/
//! [k8s-job-conditions]: https://kubernetes.io/docs/concepts/workloads/controllers/job/#terminal-job-conditions

use std::collections::BTreeMap;

use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use k8s_openapi::jiff::Timestamp;
use zeabur_graph::{Snapshot, controller_of};
use zeabur_model::kernel::object::{api_group, owned_by};
use zeabur_model::readiness::{self, Cause, GenericStatus, Status};
use zeabur_model::{Evidence, Message, ObjectReference};

/// The object that controls a Job, as far as a diagnosis reads it: its `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// Its API group, empty for the core group.
    pub group: String,
    /// Its kind, as the Job's controller reference names it.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its UID.
    pub uid: String,
    /// Its `status`, as [`readiness::generic`] reads it.
    pub status: GenericStatus,
}

/// The owners by API group, kind, name and UID.
pub(super) type Owners<'a> = BTreeMap<(&'a str, &'a str, &'a str, &'a str), &'a Owner>;

/// What a failed Job and its owner say about the failure.
pub(super) struct JobFailure<'a> {
    job: &'a str,
    reason: &'a str,
    message: Option<&'a str>,
    since: Option<Timestamp>,
    owner: Option<OwnerSays<'a>>,
}

struct OwnerSays<'a> {
    kind: &'a str,
    name: &'a str,
    cause: Cause<'a>,
    message: &'a str,
}

/// A Job's `Failed` condition, when it is `True`.
fn failed(job: &Job) -> Option<&k8s_openapi::api::batch::v1::JobCondition> {
    job.status
        .as_ref()?
        .conditions
        .iter()
        .flatten()
        .find(|c| c.type_ == "Failed" && c.status == "True")
}

/// The controllers of the snapshot's failed Jobs, once each, for the caller to read and pass to
/// [`super::Namespace::owners`]. A CronJob is left out: the snapshot holds it.
#[must_use]
pub fn failed_job_owners(snapshot: &Snapshot) -> Vec<&OwnerReference> {
    let mut owners: Vec<&OwnerReference> = snapshot
        .jobs
        .iter()
        .filter(|job| failed(job).is_some())
        .filter_map(|job| controller_of(&job.metadata))
        .filter(|owner| !owned_by::<CronJob>(owner))
        .collect();
    owners.sort_by_key(|o| (&o.api_version, &o.kind, &o.name, &o.uid));
    owners.dedup_by_key(|o| (&o.api_version, &o.kind, &o.name, &o.uid));
    owners
}

impl<'a> JobFailure<'a> {
    /// The failure of `job`, when its `Failed` condition is `True`.
    pub(super) fn of(job: &'a Job, owners: &Owners<'a>) -> Option<Self> {
        let failed = failed(job)?;
        let owner = controller_of(&job.metadata)
            .and_then(|r| {
                let group = api_group(&r.api_version);
                owners.get(&(group, r.kind.as_str(), r.name.as_str(), r.uid.as_str()))
            })
            .and_then(|owner| {
                let explained = readiness::generic(&ObjectMeta::default(), &owner.status);
                let cause = explained
                    .cause
                    .filter(|_| explained.readiness.status == Status::Failed)?;
                let message = cause.message.filter(|m| !m.is_empty())?;
                Some(OwnerSays {
                    kind: &owner.kind,
                    name: &owner.name,
                    cause,
                    message,
                })
            });
        Some(Self {
            job: job.metadata.name.as_deref().unwrap_or_default(),
            reason: failed.reason.as_deref().unwrap_or("Failed"),
            message: failed.message.as_deref().filter(|m| !m.is_empty()),
            since: failed.last_transition_time.as_ref().map(|t| t.0),
            owner,
        })
    }

    /// When the Job stopped.
    pub(super) const fn since(&self) -> Option<Timestamp> {
        self.since
    }

    /// `why` with the Job's reason and message, and the owner's message when it has one.
    pub(super) fn why(&self, key: &str) -> Message {
        let mut why = Message::new(key).with("reason", self.reason);
        if let Some(message) = self.message {
            why = why.with("message", super::truncate(message));
        }
        self.says(why)
    }

    /// `why` with the owner's message, when it has one.
    pub(super) fn says(&self, mut why: Message) -> Message {
        if let Some(owner) = &self.owner {
            why = why
                .with("ownerKind", owner.kind)
                .with("ownerMessage", super::truncate(owner.message));
        }
        why
    }

    /// The fields the sentences rest on.
    pub(super) fn evidence(&self) -> Vec<Evidence> {
        let mut evidence = vec![
            ObjectReference::field("Job", self.job, "status.conditions[type=Failed]".to_owned())
                .with_value(self.reason),
        ];
        if let Some(owner) = &self.owner {
            evidence.push(
                ObjectReference::field(
                    owner.kind,
                    owner.name,
                    format!("status.conditions[type={}]", owner.cause.condition),
                )
                .with_value(owner.cause.reason.unwrap_or_default()),
            );
        }
        evidence
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_the_cron_job_of_kubernetes_is_in_the_snapshot() {
        let job = |name: &str, api_version: &str| {
            serde_json::from_value(json!({
                "metadata": {"name": name, "ownerReferences": [{"apiVersion": api_version,
                    "kind": "CronJob", "name": name, "uid": name, "controller": true}]},
                "status": {"conditions": [{"type": "Failed", "status": "True"}]}
            }))
            .unwrap()
        };
        let snapshot = Snapshot {
            jobs: vec![job("nightly", "batch/v1"), job("other", "example.com/v1")],
            ..Snapshot::default()
        };
        let owners = failed_job_owners(&snapshot);
        let names: Vec<&str> = owners.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["other"]);
    }
}
