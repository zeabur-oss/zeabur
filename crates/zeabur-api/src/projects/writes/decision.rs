//! Whether a plan is applied at once or asks first, and how to take it back.
//!
//! The server answers once for each plan, and every client follows the answer: the web interface
//! shows a dialog, an agent asks its person. A plan asks when a service stops, when data goes, when
//! somebody gains or loses access, or when the plan does more than was asked for. Everything else
//! is applied at once [nng-confirmation].
//!
//! The reasons come from what the plan writes ([`PlannedObject`]) and does ([`Preview`]), so a
//! form, an edited YAML and an agent get the same answer for the same change. Only what the objects
//! do not show comes from the change itself. A form that already says a reason, such as "Make
//! public", does not ask again; the plan still gives the reason.
//!
//! A name is typed only when a disk, a database, a bucket, an object storage or a project goes.
//!
//! [nng-confirmation]: https://www.nngroup.com/articles/confirmation-dialog/

mod data;
mod undo;

use std::collections::BTreeSet;

pub(super) use data::facts;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
pub(super) use undo::undo;
use utoipa::ToSchema;
use zeabur_graph::{Snapshot, Workload, workloads};
use zeabur_kube::k8s_openapi::api::networking::v1::NetworkPolicy;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::adapters::selector::matches;
use zeabur_model::kernel::isolation::{PROJECT_POLICY, allow_name};
use zeabur_model::{WorkloadKind, WorkloadRef};
use zeabur_modules::databases::DatabaseProvider;
use zeabur_modules::percona_mongodb::crd::PerconaServerMongoDBRestore;
use zeabur_modules::{k8up, percona_mongodb, seaweedfs};
use zeabur_plan::json::{ReadError, read, read_at};
use zeabur_plan::{Change, ObjectName, Plan, PlannedObject, Target, Warning, Write};

use super::preview::{DataLossKind, Preview, RolloutAction, hosts, strategy, workload_of};

/// What to do with a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    /// Apply it at once.
    Apply,
    /// Show the person its reasons and wait for a yes.
    Ask,
}

/// Why a plan asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AskReason {
    /// It deletes an object or a project.
    Deletes,
    /// Data goes that is more than scratch space, or a backup is restored over it.
    LosesData,
    /// It removes ConfigMap or Secret keys.
    DeletesKeys,
    /// The workloads stop until they are scaled up.
    Stops,
    /// The workloads, or a database, are down for a moment.
    Interrupts,
    /// It changes what an operator runs, and only the operator knows what restarts.
    ChangesDatabase,
    /// It moves or removes a mount, so the service no longer finds its files there.
    Storage,
    /// A hostname stops working.
    RemovesDomain,
    /// A public port closes.
    ClosesPort,
    /// Fewer visitors reach the service: a password, allowed addresses, a redirect or maintenance.
    LimitsAccess,
    /// A NetworkPolicy or egress limit shuts pods off.
    Isolates,
    /// The project's own NetworkPolicy keeps other projects out.
    IsolatesProject,
    /// A hostname opens the service to everyone.
    MakesPublic,
    /// A port opens to the internet.
    OpensPort,
    /// A password, an address limit or a NetworkPolicy goes, so more can connect.
    OpensAccess,
    /// YAML that a person typed.
    YamlEdit,
    /// A newer revision of a template.
    UpgradesTemplate,
    /// Another tool or person holds a field it writes.
    OtherOwner,
    /// A warning of the plan, or of Kubernetes, that the person must read first.
    Warning,
}

/// One reason, with the workloads it names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AskCause {
    /// The reason.
    pub reason: AskReason,
    /// For `interrupts` and `stops`, the workloads; empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workloads: Vec<WorkloadRef>,
}

/// What is known of the newest backup of some data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LastBackup {
    /// It can be restored to this time.
    Restorable {
        /// When.
        #[schema(value_type = String, format = DateTime)]
        at: Timestamp,
    },
    /// A backup finished then, but no restore point of it is known.
    Finished {
        /// When.
        #[schema(value_type = String, format = DateTime)]
        at: Timestamp,
    },
    /// Everything that could show a backup was read, and there is none.
    None,
    /// Something did not read, so there may be one.
    Unread,
}

/// A disk or a database that a deletion takes or offers to take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DataFacts {
    /// The object.
    pub object: ObjectName,
    /// How large the disk is, a Kubernetes quantity; absent for a database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    /// Its newest backup; absent for a disk of a database, which is backed up with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_backup: Option<LastBackup>,
}

/// What a deletion takes with it that the plan's objects do not say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeletionFacts {
    /// The services that connect to what goes, as the project shows its connections; absent when
    /// that did not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affected: Option<Vec<WorkloadRef>>,
    /// The disks and databases.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<DataFacts>,
}

/// The answer to a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    /// Apply it at once, or ask.
    pub answer: Answer,
    /// Why it asks, each reason once; empty when it does not.
    pub reasons: Vec<AskCause>,
    /// The name the person types before it is applied; absent when no name is needed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// The changes that take it back, planned like any other; absent when it cannot be taken back.
    /// The deletion of an object that the plan creates gets its `uid` from the apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<Vec<Change>>,
    /// For a deletion, what else a person needs to know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletion: Option<DeletionFacts>,
}

/// Each reason once, in the order found.
#[derive(Default)]
struct Causes(Vec<AskCause>);

impl Causes {
    fn has(&self, reason: AskReason) -> bool {
        self.0.iter().any(|c| c.reason == reason)
    }

    fn when(&mut self, is: bool, reason: AskReason) {
        if is {
            self.add(reason, None);
        }
    }

    fn add(&mut self, reason: AskReason, workload: Option<&WorkloadRef>) {
        let at = self
            .0
            .iter()
            .position(|c| c.reason == reason)
            .unwrap_or_else(|| {
                self.0.push(AskCause {
                    reason,
                    workloads: Vec::new(),
                });
                self.0.len() - 1
            });
        if let (Some(cause), Some(workload)) = (self.0.get_mut(at), workload)
            && !cause.workloads.contains(workload)
        {
            cause.workloads.push(workload.clone());
        }
    }
}

/// The answer to `plan`, made from `changes`, without its deletion facts.
///
/// # Errors
///
/// When the hosts of a route do not read.
pub(super) fn decide(
    project: &str,
    changes: &[Change],
    plan: &Plan,
    preview: &Preview,
    snapshot: Option<&Snapshot>,
) -> Result<Decision, ReadError> {
    let mut causes = Causes::default();
    for change in changes {
        of_change(change, plan, &mut causes);
    }
    for object in &plan.objects {
        of_object(object, &mut causes);
        causes.when(shuts_off(object, snapshot), AskReason::Isolates);
        causes.when(overwrites(object, &plan.objects)?, AskReason::LosesData);
    }
    // Nobody reaches a project that is not there yet.
    if changes
        .iter()
        .any(|c| matches!(c, Change::CreateProject { .. }))
    {
        causes.0.retain(|c| c.reason != AskReason::IsolatesProject);
    }
    of_hosts(plan, preview, &mut causes)?;
    of_preview(preview, &mut causes);
    for warning in &plan.warnings {
        of_warning(warning, snapshot, &mut causes)?;
    }
    let reasons = causes.0;
    Ok(Decision {
        answer: if reasons.is_empty() {
            Answer::Apply
        } else {
            Answer::Ask
        },
        reasons,
        type_name: type_name(project, changes, &plan.objects, preview),
        undo: undo(changes, &plan.objects),
        deletion: None,
    })
}

/// The reasons that only the change says. A new change must say here whether it has one.
fn of_change(change: &Change, plan: &Plan, causes: &mut Causes) {
    use AskReason as R;
    match change {
        Change::Delete { resource, name, .. } => {
            let is =
                |group: &str, plural: &str| resource.group == group && resource.resource == plural;
            // The project's settings write a rule of who reaches it again.
            let rule = is("networking.k8s.io", "networkpolicies");
            if rule && name == PROJECT_POLICY {
                causes.add(R::OpensAccess, None);
            } else if rule && name.starts_with(&allow_name("")) {
                causes.add(R::LimitsAccess, None);
            } else {
                causes.when(!(is("", "pods") && comes_back(plan, name)), R::Deletes);
            }
        }
        Change::RemoveBuild { .. } | Change::DeleteProject | Change::ForceDeleteProject => {
            causes.add(R::Deletes, None);
        }
        Change::EditMount { .. } | Change::SwapClaim { .. } | Change::RemoveVolume { .. } => {
            causes.add(R::Storage, None);
        }
        Change::RestartRoot { .. } => causes.add(R::Interrupts, None),
        Change::PublicPort(port) => {
            causes.add(
                if port.remove {
                    R::ClosesPort
                } else {
                    R::OpensPort
                },
                None,
            );
        }
        Change::BasicAuth(auth) => causes.add(limit(auth.user.is_some()), None),
        Change::IpAllow(allow) => causes.add(limit(allow.enabled), None),
        Change::Redirect(redirect) => causes.when(redirect.to.is_some(), R::LimitsAccess),
        Change::Maintenance(page) => causes.when(page.enabled, R::LimitsAccess),
        Change::EgressLimit(limit) => causes.when(limit.enabled, R::Isolates),
        Change::Edit {
            spec_only,
            generated,
            ..
        } => causes.when(!spec_only && !generated, R::YamlEdit),
        Change::UpgradeTemplate(_) => causes.add(R::UpgradesTemplate, None),
        Change::Env { .. }
        | Change::Data { .. }
        | Change::KeepFile { .. }
        | Change::StopKeepingFile { .. }
        | Change::AddDomain(_)
        | Change::RenameDomain { .. }
        | Change::RemoveDomain { .. }
        | Change::ErrorPageHtml(_)
        | Change::PageServer(_)
        | Change::Template(_)
        | Change::ErrorPages(_)
        | Change::Certificate(_)
        | Change::EnvImport(_)
        | Change::Restart { .. }
        | Change::Rollback { .. }
        | Change::ExpandVolume { .. }
        | Change::LabelVolume(_)
        | Change::AddVolume { .. }
        | Change::Probe { .. }
        | Change::StartCommand { .. }
        | Change::Port { .. }
        | Change::SetServiceDisplayName { .. }
        | Change::SetRootDisplayName { .. }
        | Change::ConfigReload { .. }
        | Change::Image { .. }
        | Change::Rebuild { .. }
        | Change::Upload { .. }
        | Change::BuildOptions(_)
        | Change::AutoUpdate { .. }
        | Change::Group { .. }
        | Change::Scale { .. }
        | Change::Resources { .. }
        | Change::Servers(_)
        | Change::SecurityProfile { .. }
        | Change::Create { .. }
        | Change::CreateBuiltService(_)
        | Change::SetBuild(_)
        | Change::ChooseBuild { .. }
        | Change::CreateImageService(_)
        | Change::Compose(_)
        | Change::CreateObjectStorage(_)
        | Change::CopyS3Keys(_)
        | Change::Adopt
        | Change::Unadopt
        | Change::CreateProject { .. }
        | Change::Details { .. }
        | Change::BuildLimits { .. }
        | Change::WarnRestricted
        | Change::SkipSuggestion { .. }
        | Change::ScheduleTask { .. }
        | Change::RunTask { .. }
        | Change::EditTask { .. }
        | Change::DebugContainer { .. }
        | Change::ClusterTools => {}
    }
}

/// Whether a controller that keeps a number of pods makes `pod` again. A Job that is done does not,
/// and a pod of no controller is gone.
fn comes_back(plan: &Plan, pod: &str) -> bool {
    plan.warnings.iter().any(|warning| {
        matches!(warning, Warning::PodReplaced { pod: of, owner } if of == pod
        && matches!(
            owner.kind.as_str(),
            "ReplicaSet" | "StatefulSet" | "DaemonSet" | "ReplicationController"
        ))
    })
}

const fn limit(on: bool) -> AskReason {
    if on {
        AskReason::LimitsAccess
    } else {
        AskReason::OpensAccess
    }
}

fn of_object(object: &PlannedObject, causes: &mut Causes) {
    use AskReason as R;
    let (before, after) = (object.before.as_ref(), object.after.as_ref());
    // A task that replaces its run ends the one that is going.
    causes.when(
        matches!(object.write, Write::Delete { .. }) && object.target.kind == "Job",
        R::Deletes,
    );
    causes.when(
        before.is_none()
            && object.target.kind == "NetworkPolicy"
            && object.target.name.starts_with(&allow_name("")),
        R::OpensAccess,
    );
    causes.when(
        before.is_none() && after.is_some_and(isolates_project),
        R::IsolatesProject,
    );
    // `deletes` stands for the keys that go with a deleted object, not for those of another one.
    causes.when(
        removes_keys(object) && (after.is_some() || !causes.has(R::Deletes)),
        R::DeletesKeys,
    );
    causes.when(
        operated(&object.target)
            && before.is_some()
            && after.is_some()
            && object.changes.iter().any(|c| c.path.starts_with("spec")),
        R::ChangesDatabase,
    );
    causes.when(
        !object.owners.is_empty() || !object.conflicts.is_empty(),
        R::OtherOwner,
    );
    causes.when(!object.warnings.is_empty(), R::Warning);
}

/// Whether `object` is a NetworkPolicy that shuts off pods that are there already and that it let
/// alone before. Nobody reaches the pods of a new service yet. What does not read counts.
///
/// The creation of the project's own policies has reasons of its own.
fn shuts_off(object: &PlannedObject, snapshot: Option<&Snapshot>) -> bool {
    let name = object.target.name.as_str();
    let own = name == PROJECT_POLICY || name.starts_with(&allow_name(""));
    let Some(after) = object.after.as_ref().filter(|after| isolates(after)) else {
        return false;
    };
    if own && object.before.is_none() {
        return false;
    }
    let (Some(snapshot), Ok(now)) = (snapshot, selected(after)) else {
        return true;
    };
    let before = object.before.as_ref().filter(|before| isolates(before));
    let was = before.and_then(|before| selected(before).ok());
    let templates = workloads(snapshot)
        .into_iter()
        .filter_map(Workload::pod_template)
        .filter_map(|template| template.metadata.as_ref());
    let pods = snapshot.pods.iter().map(|pod| &pod.metadata);
    templates.chain(pods).any(|meta| {
        let labels = meta.labels.clone().unwrap_or_default();
        matches(&now, &labels) && !was.as_ref().is_some_and(|was| matches(was, &labels))
    })
}

/// The pods that `policy` selects: all of them without a selector.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn selected(policy: &Value) -> Result<LabelSelector, ReadError> {
    Ok(read_at(policy, "/spec/podSelector")?.unwrap_or_default())
}

/// Whether `object` restores a backup over a disk or a database that the plan does not make.
fn overwrites(object: &PlannedObject, all: &[PlannedObject]) -> Result<bool, ReadError> {
    let (None, Some(after)) = (&object.before, &object.after) else {
        return Ok(false);
    };
    let is = |read: &zeabur_modules::Read| {
        object.target.kind == read.kind
            && object.target.api_version == read.resource().api_version()
    };
    let over = if is(&k8up::RESTORES) {
        let restore: k8up::crd::Restore = read(after)?;
        let folder = restore.spec.restore_method.and_then(|m| m.folder);
        folder.map(|f| ("PersistentVolumeClaim", f.claim_name))
    } else if is(&percona_mongodb::RESTORES) {
        let restore: PerconaServerMongoDBRestore = read(after)?;
        let cluster = restore.spec.cluster_name;
        cluster.map(|name| ("PerconaServerMongoDB", name))
    } else {
        None
    };
    Ok(over.is_some_and(|(kind, name)| {
        !all.iter()
            .any(|o| o.before.is_none() && o.target.kind == kind && o.target.name == name)
    }))
}

/// The hostnames that the plan's routes serve before and after, as a whole: one that moves to
/// another route neither opens nor stops.
fn of_hosts(plan: &Plan, preview: &Preview, causes: &mut Causes) -> Result<(), ReadError> {
    let mut was = BTreeSet::new();
    let mut will = BTreeSet::new();
    let mut edited = BTreeSet::new();
    for object in &plan.objects {
        let kind = &object.target.kind;
        if let Some(before) = &object.before {
            was.extend(hosts(kind, before)?);
        }
        if let Some(after) = &object.after {
            let after = hosts(kind, after)?;
            if object.before.is_some() {
                edited.extend(after.iter().cloned());
            }
            will.extend(after);
        }
    }
    causes.when(
        was.iter().any(|host| !will.contains(host)),
        AskReason::RemovesDomain,
    );
    causes.when(
        !preview.domains.is_empty() || edited.iter().any(|host| !was.contains(host)),
        AskReason::MakesPublic,
    );
    Ok(())
}

fn of_preview(preview: &Preview, causes: &mut Causes) {
    for rollout in &preview.rollouts {
        let does = |action| rollout.actions.contains(&action);
        if does(RolloutAction::Scale)
            && rollout.replicas == Some(0)
            && rollout.from_replicas != Some(0)
        {
            causes.add(AskReason::Stops, Some(&rollout.workload));
        } else if does(RolloutAction::Roll) && rollout.downtime {
            causes.add(AskReason::Interrupts, Some(&rollout.workload));
        }
    }
    // New replicas always start without scratch space, so it is not lost data.
    causes.when(
        preview
            .data_loss
            .iter()
            .any(|loss| loss.kind != DataLossKind::EmptyDir),
        AskReason::LosesData,
    );
}

/// Whether a person must read `warning` before the plan is applied. The others say what the plan
/// does, or what a reason already says.
///
/// # Errors
///
/// When the strategy of a workload does not read.
fn of_warning(
    warning: &Warning,
    snapshot: Option<&Snapshot>,
    causes: &mut Causes,
) -> Result<(), ReadError> {
    match warning {
        Warning::PodReplaced { pod, .. } => {
            let alone = !snapshot.is_some_and(|s| another_is_ready(s, pod));
            causes.when(alone, AskReason::Interrupts);
        }
        Warning::NetworkPolicyRemoved { .. } => causes.add(AskReason::OpensAccess, None),
        Warning::SomeNodes { selected, .. } => causes.when(!selected, AskReason::Warning),
        Warning::ReloaderRestarts { workloads, .. } => {
            for workload in workloads {
                if restart_interrupts(snapshot, workload)? {
                    causes.add(AskReason::Interrupts, Some(workload));
                }
            }
        }
        Warning::IssuerShared { .. }
        | Warning::NodeCapacityUnknown
        | Warning::GatewaysUnknown
        | Warning::BuildsUnknown
        | Warning::NetworkPolicyUnknown
        | Warning::BuilderRoleUnknown
        | Warning::BuildsPermissionDenied
        | Warning::ReadWriteOnceShared { .. }
        | Warning::ReadWriteOncePodShared { .. }
        | Warning::MadeUnlisted { .. }
        | Warning::ClaimsUnlisted { .. }
        | Warning::StillUsed { .. }
        | Warning::UsersUnread { .. }
        | Warning::RightsMissing { .. }
        | Warning::ToolsPod { .. }
        | Warning::PermanentRedirect { .. }
        | Warning::RemovesCapabilities { .. }
        | Warning::PublicPortBlocked { .. }
        | Warning::PasswordOverHttp { .. }
        | Warning::CommandUnproven { .. }
        | Warning::RemovesFinalizers { .. }
        | Warning::Recreated { .. } => causes.add(AskReason::Warning, None),
        // `makesPublic` and `opensPort` stand for these two.
        Warning::HttpOnly { .. }
        | Warning::PublicPort { .. }
        | Warning::RestartNeeded { .. }
        | Warning::TlsHostChanged { .. }
        | Warning::HttpsCertificate { .. }
        | Warning::OwnCertificate { .. }
        | Warning::ConfigNotRolledBack { .. }
        | Warning::StorageClassUnknown { .. }
        | Warning::DeletesDependents { .. }
        | Warning::ClaimDataMayBeLost { .. }
        | Warning::DeletesOwned { .. }
        | Warning::Stays { .. }
        | Warning::DebugContainerStays { .. }
        | Warning::DebugContainerReused { .. }
        | Warning::ToolsPodReused { .. }
        | Warning::DomainMoved { .. }
        | Warning::RouteDeleted { .. }
        | Warning::TaskImageCopied { .. }
        | Warning::DeletesProject(_) => {}
    }
    Ok(())
}

/// Whether new pods for `of` leave a moment without one; also when it was not read.
fn restart_interrupts(snapshot: Option<&Snapshot>, of: &WorkloadRef) -> Result<bool, ReadError> {
    let found = snapshot.and_then(|s| {
        workloads(s)
            .into_iter()
            .find(|w| w.kind() == of.kind && w.name() == of.name)
    });
    let object = match found {
        None => return Ok(true),
        Some(Workload::CronJob(_) | Workload::Job(_)) => return Ok(false),
        Some(Workload::DaemonSet(o)) => serde_json::to_value(o),
        Some(Workload::Deployment(o)) => serde_json::to_value(o),
        Some(Workload::StatefulSet(o)) => serde_json::to_value(o),
    };
    Ok(strategy(of.kind, &object.unwrap_or_default())?.1)
}

/// Whether another pod of the same controller as `pod` is ready.
fn another_is_ready(snapshot: &Snapshot, pod: &str) -> bool {
    let controller = |meta: &ObjectMeta| zeabur_graph::controller_of(meta).map(|o| o.uid.clone());
    let Some(owner) = snapshot
        .pods
        .iter()
        .find(|p| p.metadata.name.as_deref() == Some(pod))
        .and_then(|p| controller(&p.metadata))
    else {
        return false;
    };
    snapshot.pods.iter().any(|other| {
        other.metadata.name.as_deref() != Some(pod)
            && controller(&other.metadata).as_ref() == Some(&owner)
            && zeabur_graph::pod_ready(other)
    })
}

/// Whether an operator runs `target` as a database or an object storage.
fn operated(target: &Target) -> bool {
    DatabaseProvider::of(&target.api_version, &target.kind).is_some() || is_store(target)
}

fn is_store(target: &Target) -> bool {
    target.kind == seaweedfs::SEAWEEDS.kind && in_seaweed(target)
}

fn is_bucket(target: &Target) -> bool {
    target.kind == seaweedfs::BUCKETS.kind && in_seaweed(target)
}

fn in_seaweed(target: &Target) -> bool {
    target.resource().group == seaweedfs::SEAWEEDS.group
}

/// The name to type: the project, the database, the bucket or the object storage that goes, or the
/// disk. A service that takes several disks asks for its own name.
fn type_name(
    project: &str,
    changes: &[Change],
    objects: &[PlannedObject],
    preview: &Preview,
) -> Option<String> {
    if changes
        .iter()
        .any(|c| matches!(c, Change::DeleteProject | Change::ForceDeleteProject))
    {
        return Some(project.to_owned());
    }
    let gone = || {
        objects
            .iter()
            .filter(|o| matches!(o.write, Write::Delete { .. }))
            .map(|o| &o.target)
    };
    // The store before the buckets that go with it.
    let root = gone()
        .find(|t| operated(t))
        .or_else(|| gone().find(|t| is_bucket(t)));
    if let Some(root) = root {
        return Some(root.name.clone());
    }
    let of_sets = preview
        .data_loss
        .iter()
        .find(|loss| loss.kind == DataLossKind::ClaimsOfStatefulSet)
        .and_then(|loss| loss.workload.as_ref());
    if let Some(set) = of_sets {
        return Some(set.name.clone());
    }
    let mut disks = gone().filter(|t| t.kind == "PersistentVolumeClaim");
    let disk = disks.next()?;
    let service = gone().find(|t| WorkloadKind::parse(&t.kind).is_some());
    match (disks.next(), service) {
        (Some(_), Some(service)) => Some(service.name.clone()),
        _ => Some(disk.name.clone()),
    }
}

fn removes_keys(object: &PlannedObject) -> bool {
    if !matches!(object.target.kind.as_str(), "ConfigMap" | "Secret") {
        return false;
    }
    matches!(object.write, Write::Delete { .. })
        || object.changes.iter().any(|change| {
            let map = change.path.split('.').next();
            change.after.is_none() && matches!(map, Some("data" | "binaryData" | "stringData"))
        })
}

/// Whether `object` is a NetworkPolicy that shuts its pods off: it limits what they send
/// (`Egress`), or it covers ingress and lets nothing in. A policy that only admits more is not:
/// Kubernetes adds the rules of every policy that selects a pod [k8s-network-policies]. An object
/// whose kind, or whose NetworkPolicy, does not read may shut pods off, so it counts.
///
/// [k8s-network-policies]: https://kubernetes.io/docs/concepts/services-networking/network-policies/
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn isolates(object: &Value) -> bool {
    match read_at::<String>(object, "/kind") {
        Ok(Some(kind)) if kind == "NetworkPolicy" => {}
        Ok(_) => return false,
        Err(_) => return true,
    }
    let Ok(policy) = read::<NetworkPolicy>(object) else {
        return true;
    };
    let spec = policy.spec.unwrap_or_default();
    let types = spec.policy_types.as_deref();
    // Without policyTypes a policy covers ingress, and egress when it has egress rules.
    let egress = types.map_or_else(
        || spec.egress.is_some(),
        |t| t.iter().any(|t| t == "Egress"),
    );
    let ingress = types.is_none_or(|t| t.iter().any(|t| t == "Ingress"));
    // A policy that selects a pod lets in only what its rules name.
    let all = spec
        .ingress
        .unwrap_or_default()
        .iter()
        .any(|rule| rule.from.as_ref().is_none_or(Vec::is_empty) && rule.ports.is_none());
    egress || (ingress && !all)
}

/// Whether `object` is the project's own policy: it lets some pods in, but none of another project.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn isolates_project(object: &Value) -> bool {
    let is = |pointer: &str, value: &str| {
        read_at::<String>(object, pointer).is_ok_and(|found| found.as_deref() == Some(value))
    };
    is("/kind", "NetworkPolicy") && is("/metadata/name", PROJECT_POLICY)
}
