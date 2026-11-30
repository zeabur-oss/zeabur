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

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use k8s_openapi::jiff::Timestamp;
use zeabur_graph::Snapshot;
use zeabur_model::adapters::{api_group, controller_of};
use zeabur_model::readiness::Condition;
use zeabur_model::{Message, Origin};

/// The object that controls a Job, as far as a diagnosis reads it: its `status.conditions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// Its API group, empty for the core group.
    pub group: String,
    /// Its kind, as the Job's controller reference names it.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its `status.conditions`.
    pub conditions: Vec<Condition>,
}

/// The owners by API group, kind and name.
pub(super) type Owners<'a> = BTreeMap<(&'a str, &'a str, &'a str), &'a Owner>;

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
    condition: &'a Condition,
    message: &'a str,
}

/// A condition that reports a failure: a `True` one named for failing or stalling, or with a
/// reason that says so (K8up's `Completed` is `True` with reason `Failed`), or a `Ready` or
/// `Available` one that is `False`.
fn reports_failure(condition: &Condition) -> bool {
    let named = |word: &str| condition.type_.contains(word);
    let says = |word: &str| {
        condition
            .reason
            .as_deref()
            .is_some_and(|r| r.contains(word))
    };
    match condition.status.as_str() {
        "True" => ["Fail", "Stalled", "Degraded", "Error"]
            .iter()
            .any(|word| named(word) || says(word)),
        "False" => matches!(condition.type_.as_str(), "Ready" | "Available"),
        _ => false,
    }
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
        .filter(|owner| owner.kind != "CronJob")
        .collect();
    owners.sort_by_key(|o| (&o.api_version, &o.kind, &o.name));
    owners.dedup_by_key(|o| (&o.api_version, &o.kind, &o.name));
    owners
}

impl<'a> JobFailure<'a> {
    /// The failure of `job`, when its `Failed` condition is `True`.
    pub(super) fn of(job: &'a Job, owners: &Owners<'a>) -> Option<Self> {
        let failed = failed(job)?;
        let owner = controller_of(&job.metadata)
            .and_then(|r| {
                let group = api_group(&r.api_version);
                owners.get(&(group, r.kind.as_str(), r.name.as_str()))
            })
            .and_then(|owner| {
                let condition = owner.conditions.iter().find(|c| reports_failure(c))?;
                let message = condition.message.as_deref().filter(|m| !m.is_empty())?;
                Some(OwnerSays {
                    kind: &owner.kind,
                    name: &owner.name,
                    condition,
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
    pub(super) fn evidence(&self) -> Vec<Origin> {
        let mut evidence = vec![
            Origin::field("Job", self.job, "status.conditions[type=Failed]".to_owned())
                .with_value(self.reason),
        ];
        if let Some(owner) = &self.owner {
            evidence.push(
                Origin::field(
                    owner.kind,
                    owner.name,
                    format!("status.conditions[type={}]", owner.condition.type_),
                )
                .with_value(owner.condition.reason.as_deref().unwrap_or_default()),
            );
        }
        evidence
    }
}
