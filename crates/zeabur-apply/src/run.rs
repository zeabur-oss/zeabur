//! The one executor of plans, and what it answers.
//!
//! A plan is a list of [`Step`]s in the order they are sent. The planner decides the order.
//! The review tries each step with a dry run ([`review()`] does it for a cluster plan), and
//! [`run`] sends the same steps, one after the other. A step cannot be tried while it needs what
//! an earlier step makes ([`waits`]):
//!
//! - an earlier step makes its Namespace, or relabels it for Pod Security admission;
//! - it names as its owner an object an earlier step makes, whose `uid` only the answer has;
//! - it is the second write of one object, such as a binding deleted and made again.
//!
//! Only the real MongoDB restore waits for the operator to see the new database. Its controllers
//! share a cache, and [`updateStatus`] writes `observedGeneration` after the first reconciliation.
//!
//! [`review()`]: crate::review()
//! [`updateStatus`]: https://github.com/percona/percona-server-mongodb-operator/blob/v1.24.0/pkg/controller/perconaservermongodb/status.go#L309
//!
//! An apply is not one transaction: kube-apiserver has none across objects. A refusal that is new
//! since the review can come after the first writes. [`run`] answers the effects kube-apiserver
//! confirmed, in order, and when it stops, the step it stopped at and whether that write may have
//! been made. It takes nothing back and repeats nothing. [`run_after()`] goes on from there with
//! the same steps: what the finished ones made is known from their effects. [`run_to_end()`] does
//! the steps in a task of its own, so a browser that closes stops no apply halfway.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use json_patch::PatchOperation;
use kube::api::ObjectMeta;
use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_core::problem::{AppliedObject, FailedWrite, Kind, Problem, ProblemAt};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt as _, ObjectTarget, ResourceRef, WriteBody, WriteRequest,
    Written,
};
use zeabur_model::PodSecurityLevel;
use zeabur_model::kernel::object::owned_by_kind;

use super::redact::SecretValues;
use super::refusals::{self, refused};

/// Where a write that names its owner has the owner's `uid`.
const OWNER: &str = "/metadata/ownerReferences/0";

/// One write of a plan, ready to send.
#[derive(Debug, Clone)]
pub struct Step {
    /// The write. Whether it is a dry run is the executor's to say.
    pub request: WriteRequest,
    /// The object as a problem names it.
    pub shown: String,
    /// The change of the request that asked for it, when a problem can point at one.
    pub change: Option<usize>,
    /// The `uid` of the owner the write names is that of an object an earlier step makes.
    pub owned: bool,
}

/// Where an apply stopped, and what it had done.
#[derive(Debug)]
pub struct Stopped {
    /// The effects kube-apiserver confirmed, in order.
    pub applied: Vec<AppliedObject>,
    /// The step, by its place in the plan.
    pub step: usize,
    /// Whether it was the step's dry run.
    pub dry_run: bool,
    /// Why.
    pub error: ClusterError,
}

impl Stopped {
    /// Whether the write may have been made: it was sent, and its answer was lost, or is that of
    /// a gateway, or of kube-apiserver when it stopped waiting for the write.
    #[must_use]
    pub fn uncertain(&self) -> bool {
        !self.dry_run
            && (self.error.is_lost()
                || self
                    .error
                    .code()
                    .is_some_and(|code| [502, 504].contains(&code)))
    }
}

/// Does `writes` in a task of its own, which goes on when the caller is dropped, as a request is
/// whose browser closes.
///
/// # Errors
///
/// Those of `writes`; `500` when the task did not end.
pub async fn to_end<T, E>(
    writes: impl Future<Output = Result<T, E>> + Send + 'static,
) -> Result<T, E>
where
    T: Send + 'static,
    E: From<Box<Problem>> + Send + 'static,
{
    tokio::spawn(writes).await.unwrap_or_else(|error| {
        Err(E::from(Box::new(Problem::new(
            Kind::Internal,
            format!("Zeabur stopped during the writes, so some may be made: {error}."),
        ))))
    })
}

/// [`run()`] as [`to_end`] does it.
///
/// # Errors
///
/// As [`run()`] and [`to_end`].
pub async fn run_to_end(
    cluster: &Arc<dyn Cluster>,
    steps: Vec<Step>,
) -> Result<Vec<AppliedObject>, Box<Problem>> {
    let cluster = Arc::clone(cluster);
    to_end(async move { run(cluster.as_ref(), &steps).await }).await
}

/// Carries out `steps` in order and returns what kube-apiserver confirmed.
///
/// # Errors
///
/// `400` for a step whose owner no earlier step makes; else the step it stopped at, with the
/// effects before it ([`problem`]).
pub async fn run(
    cluster: &dyn Cluster,
    steps: &[Step],
) -> Result<Vec<AppliedObject>, Box<Problem>> {
    run_after(cluster, steps, Vec::new()).await
}

/// [`run()`] of `steps` whose first ones an earlier run did, with the effects `done`. It returns
/// the effects of all.
///
/// # Errors
///
/// As [`run()`]; `400` when `done` is not of the first steps.
pub async fn run_after(
    cluster: &dyn Cluster,
    steps: &[Step],
    done: Vec<AppliedObject>,
) -> Result<Vec<AppliedObject>, Box<Problem>> {
    let owners = owners(steps)?;
    all_name_uids(steps)?;
    refuse_others(steps, &done)?;
    refuse_another_namespace(cluster, steps, &done).await?;
    match execute(cluster, steps, &owners, done).await {
        Ok(applied) => Ok(applied),
        Err(stopped) => Err(Box::new(problem(cluster, steps, *stopped).await)),
    }
}

/// Refuses `done` that is not of the first of `steps`.
pub(crate) fn refuse_others(steps: &[Step], done: &[AppliedObject]) -> Result<(), Box<Problem>> {
    let of = |made: &AppliedObject, target: &ObjectTarget| {
        made.api_version == target.resource.api_version()
            && made.kind == target.resource.kind
            && made.name == target.name
    };
    let first = steps.iter().map(|step| &step.request.target);
    if done.len() <= steps.len()
        && done
            .iter()
            .zip(first)
            .all(|(made, target)| of(made, target))
    {
        return Ok(());
    }
    Err(Box::new(Problem::new(
        Kind::BadRequest,
        "The finished writes are not the first writes of the plan.",
    )))
}

/// Refuses the rest of a plan whose Namespace somebody deleted and made again: a creation has no
/// precondition on the namespace it goes in.
async fn refuse_another_namespace(
    cluster: &dyn Cluster,
    steps: &[Step],
    done: &[AppliedObject],
) -> Result<(), Box<Problem>> {
    let made = steps.iter().zip(done).find(|(step, _)| {
        step.request.target.resource.kind == "Namespace"
            && !matches!(step.request.body, WriteBody::Delete(_))
    });
    let Some((step, made)) = made else {
        return Ok(());
    };
    let target = &step.request.target;
    let now = cluster
        .find_object(&target.resource, None, &target.name)
        .await
        .map_err(|error| Box::new(error.into_problem(&step.shown)))?;
    if now.is_some_and(|now| now.metadata.uid == made.uid) {
        return Ok(());
    }
    Err(Box::new(Problem::new(
        Kind::Conflict,
        format!("{} is not the one this plan made.", step.shown),
    )))
}

async fn execute(
    cluster: &dyn Cluster,
    steps: &[Step],
    owners: &[Option<usize>],
    mut applied: Vec<AppliedObject>,
) -> Result<Vec<AppliedObject>, Box<Stopped>> {
    let left = steps.iter().zip(owners).enumerate().skip(applied.len());
    for (index, (step, owner)) in left {
        match send(cluster, step, *owner, &applied).await {
            Ok(made) => applied.push(made),
            Err(error) => {
                return Err(Box::new(Stopped {
                    applied,
                    step: index,
                    dry_run: false,
                    error,
                }));
            }
        }
    }
    Ok(applied)
}

/// Sends `step` with the `uid`s that the steps before it, `applied`, gave.
async fn send(
    cluster: &dyn Cluster,
    step: &Step,
    owner: Option<usize>,
    applied: &[AppliedObject],
) -> Result<AppliedObject, ClusterError> {
    let mut request = step.request.clone();
    if let Some(owner) = owner {
        let uid = applied.get(owner).and_then(|made| made.uid.as_deref());
        if !own(&mut request.body, uid) {
            return Err(ClusterError::Decode(format!(
                "kube-apiserver gave the owner of {} no uid",
                step.shown
            )));
        }
    }
    if let Some(uid) = made(applied, &request.target) {
        name_uid(&mut request.body, uid);
    }
    if request.target.resource.kind == "PerconaServerMongoDBRestore" {
        wait_for_mongodb(cluster, &request, applied).await?;
    }
    let written = match cluster.write(&request).await {
        // The garbage collector or somebody else was first.
        Err(error) if error.is_not_found() && matches!(request.body, WriteBody::Delete(_)) => None,
        answer => Some(answer?),
    };
    Ok(effect(&request, written))
}

/// The uid of the object an earlier step of the apply made at `target`.
fn made<'a>(applied: &'a [AppliedObject], target: &ObjectTarget) -> Option<&'a str> {
    applied
        .iter()
        .rev()
        .find(|made| {
            made.api_version == target.resource.api_version()
                && made.kind == target.resource.kind
                && made.namespace.as_deref() == target.namespace()
                && made.name == target.name
        })?
        .uid
        .as_deref()
}

/// Makes a merge patch or an apply that names no uid one of the object with `uid`.
fn name_uid(body: &mut WriteBody, uid: &str) {
    if crate::uid_in(body).is_none()
        && let WriteBody::MergePatch(object)
        | WriteBody::Apply(object)
        | WriteBody::ApplyAs { object, .. } = body
    {
        *object = crate::with_uid(object, Some(uid));
    }
}

/// Refuses a merge patch or an apply that names no uid, unless an earlier step makes its object
/// or Kubernetes itself does: it puts a ServiceAccount [`zeabur_plan::DEFAULT_ACCOUNT`] in each new
/// namespace, before or after the step.
fn all_name_uids(steps: &[Step]) -> Result<(), Box<Problem>> {
    let mut before = BTreeSet::new();
    for step in steps {
        let named = !matches!(
            step.request.body,
            WriteBody::MergePatch(_) | WriteBody::Apply(_) | WriteBody::ApplyAs { .. }
        ) || crate::uid_in(&step.request.body).is_some();
        let target = &step.request.target;
        let kubernetes =
            target.resource.kind == "ServiceAccount" && target.name == zeabur_plan::DEFAULT_ACCOUNT;
        if !named && !kubernetes && !before.contains(&target.key()) {
            return Err(Box::new(Problem::new(
                Kind::BadRequest,
                format!(
                    "The write of {} names no uid, and no earlier write makes it.",
                    step.shown
                ),
            )));
        }
        before.insert(target.key());
    }
    Ok(())
}

/// The step that makes the owner each step names, for those whose `uid` the executor fills in.
fn owners(steps: &[Step]) -> Result<Vec<Option<usize>>, Box<Problem>> {
    steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            if !step.owned {
                return Ok(None);
            }
            let made = owner(&step.request.body).and_then(|owner| {
                steps.iter().take(index).position(|earlier| {
                    let target = &earlier.request.target;
                    matches!(
                        earlier.request.body,
                        WriteBody::Create(_) | WriteBody::CreateAs { .. }
                    ) && owned_by_kind(&owner, &target.resource.group, &target.resource.kind)
                        && target.name == owner.name
                        && (target.namespace.is_empty()
                            || target.namespace == step.request.target.namespace)
                })
            });
            made.map(Some).ok_or_else(|| {
                Box::new(Problem::new(
                    Kind::BadRequest,
                    format!(
                        "The write of {} waits for an owner that no earlier write makes.",
                        step.shown
                    ),
                ))
            })
        })
        .collect()
}

/// The object the write `body` names as its first owner.
fn owner(body: &WriteBody) -> Option<OwnerReference> {
    let meta = metadata(object(body)?)?;
    zeabur_graph::OwnerGraph::references(&meta).first().cloned()
}

/// Fills `uid` in as that of the owner `body` names; `false` when there is none to fill in.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn own(body: &mut WriteBody, uid: Option<&str>) -> bool {
    let (WriteBody::Create(object)
    | WriteBody::CreateAs { object, .. }
    | WriteBody::MergePatch(object)) = body
    else {
        return false;
    };
    let Some((owner, uid)) = object
        .pointer_mut(OWNER)
        .and_then(Value::as_object_mut)
        .zip(uid)
    else {
        return false;
    };
    owner.insert("uid".to_owned(), Value::from(uid));
    true
}

/// The object a create or a merge patch holds.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
const fn object(body: &WriteBody) -> Option<&Value> {
    match body {
        WriteBody::Create(object)
        | WriteBody::CreateAs { object, .. }
        | WriteBody::MergePatch(object) => Some(object),
        WriteBody::JsonPatch(_)
        | WriteBody::Apply(_)
        | WriteBody::ApplyAs { .. }
        | WriteBody::EphemeralContainers(_)
        | WriteBody::Delete(_) => None,
    }
}

/// The metadata of `object`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn metadata(object: &Value) -> Option<ObjectMeta> {
    #[derive(Deserialize)]
    struct Object {
        metadata: ObjectMeta,
    }
    Object::deserialize(object).ok().map(|o| o.metadata)
}

/// Whether each of `steps` needs an earlier one made first, so that a dry run of it now would be
/// refused or would answer something else.
///
/// # Errors
///
/// `400` for a step whose owner no earlier step makes.
pub fn waits(steps: &[Step]) -> Result<Vec<bool>, Box<Problem>> {
    let owners = owners(steps)?;
    let mut before: Vec<&WriteRequest> = Vec::new();
    Ok(steps
        .iter()
        .zip(owners)
        .map(|(Step { request, .. }, owner)| {
            let waits = owner.is_some()
                || before.iter().any(|earlier| {
                    earlier.target.key() == request.target.key()
                        || opens(earlier, &request.target.namespace)
                });
            before.push(request);
            waits
        })
        .collect())
}

/// Whether `request` makes `namespace`, or changes the Pod Security level its pods are admitted
/// at. kube-apiserver refuses a dry run in a namespace that does not exist, and that of a pod the
/// level does not allow.
fn opens(request: &WriteRequest, namespace: &str) -> bool {
    let target = &request.target;
    if target.resource.kind != "Namespace"
        || target.resource.api_version() != "v1"
        || namespace.is_empty()
        || target.name != namespace
    {
        return false;
    }
    match &request.body {
        WriteBody::Create(_)
        | WriteBody::CreateAs { .. }
        | WriteBody::MergePatch(_)
        | WriteBody::Apply(_)
        | WriteBody::ApplyAs { .. } => true,
        WriteBody::JsonPatch(operations) => {
            let enforce = format!(
                "/metadata/labels/{}",
                PodSecurityLevel::ENFORCE.replace('/', "~1")
            );
            operations.iter().any(|op| {
                !matches!(op, PatchOperation::Test(_))
                    && ["/metadata/labels", enforce.as_str()].contains(&op.path().as_str())
            })
        }
        WriteBody::EphemeralContainers(_) | WriteBody::Delete(_) => false,
    }
}

/// Give Percona's cache a head start. A late operator will pick up both objects on startup.
async fn wait_for_mongodb(
    cluster: &dyn Cluster,
    request: &WriteRequest,
    applied: &[AppliedObject],
) -> Result<(), ClusterError> {
    #[derive(Deserialize)]
    struct Restore {
        spec: Spec,
    }
    #[derive(Deserialize)]
    struct Spec {
        #[serde(rename = "clusterName")]
        cluster_name: String,
    }
    #[derive(Deserialize)]
    struct Database {
        status: zeabur_model::readiness::GenericStatus,
    }

    let WriteBody::Create(body) = &request.body else {
        return Ok(());
    };
    if request.target.resource.api_version() != "psmdb.percona.com/v1" {
        return Ok(());
    }
    let Ok(restore) = Restore::deserialize(body) else {
        return Ok(());
    };
    let resource = ResourceRef::new(
        "psmdb.percona.com",
        "v1",
        "perconaservermongodbs",
        "PerconaServerMongoDB",
    );
    let target = resource.target(&request.target.namespace, &restore.spec.cluster_name);
    let Some(uid) = made(applied, &target) else {
        return Ok(());
    };

    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Ok(found) = cluster
                .find_object(&resource, target.namespace(), &target.name)
                .await
            {
                let Some(db) = found.filter(|db| db.metadata.uid.as_deref() == Some(uid)) else {
                    return Err(ClusterError::Status(zeabur_core::problem::Status::new(
                        409,
                        "Conflict",
                        "the object has been modified",
                    )));
                };
                if Database::deserialize(db.data)
                    .is_ok_and(|db| db.status.observed_generation.is_some())
                {
                    return Ok(());
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await
    .unwrap_or(Ok(()))
}

/// The object `request` writes, with what `written` answers. An object kube-apiserver named, one
/// whose body has only a `metadata.generateName`, has that name.
#[must_use]
pub fn effect(request: &WriteRequest, written: Option<Written>) -> AppliedObject {
    let target = &request.target;
    let written = written.unwrap_or_default();
    let named = written
        .object
        .as_ref()
        .and_then(metadata)
        .and_then(|m| m.name);
    AppliedObject {
        verb: refusals::verb(&request.body).to_owned(),
        api_version: target.resource.api_version(),
        kind: target.resource.kind.clone(),
        namespace: target.namespace().map(str::to_owned),
        name: named.unwrap_or_else(|| target.name.clone()),
        resource_version: written.resource_version,
        uid: written.uid,
        generation: written.generation,
    }
}

/// The one problem for an apply of `steps` that `stopped`: why kube-apiserver refused the step,
/// the effects before it, and the write that may have been made. It holds no value a Secret of
/// `steps` holds.
pub async fn problem(cluster: &dyn Cluster, steps: &[Step], stopped: Stopped) -> Problem {
    let uncertain = stopped.uncertain();
    let Stopped {
        applied,
        step: index,
        dry_run,
        error,
    } = stopped;
    let Some(step) = steps.get(index) else {
        return error.into_problem("a write");
    };
    let mut values = SecretValues::default();
    for WriteRequest { target, body, .. } in steps.iter().map(|step| &step.request) {
        values.add_written(&target.resource.api_version(), &target.resource.kind, body);
    }
    let sent = &step.request;
    let mut problem = refused(cluster, &step.shown, sent, error, &values).await;
    problem.at = step.change.map(|change| ProblemAt {
        change,
        line: None,
        field: refusals::refused_field(&problem),
    });
    let object = effect(sent, None);
    if uncertain {
        problem.detail = format!(
            "The answer to the write of {} was lost, so it may or may not be written. {}",
            step.shown, problem.detail
        );
        problem.unknown = Some(object.clone());
    }
    problem.failed = Some(FailedWrite {
        step: index,
        dry_run,
        object,
    });
    if !applied.is_empty() {
        let done: Vec<&str> = steps
            .iter()
            .take(applied.len())
            .map(|step| step.shown.as_str())
            .collect();
        problem.detail = format!("{} Already written: {}.", problem.detail, done.join(", "));
    }
    problem.applied = applied;
    problem
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_core::problem::Status;
    use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, Secret, ServiceAccount};
    use zeabur_kube::memory::MemoryCluster;
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{Preconditions, ServedResource};
    use zeabur_plan::json::add;
    use zeabur_plan::{FieldConflict, FieldManager, Write};

    use super::*;

    fn step(request: WriteRequest) -> Step {
        Step {
            shown: format!("{} {}", request.target.resource.kind, request.target.name),
            request,
            change: None,
            owned: false,
        }
    }

    fn create(resource: &ResourceRef, namespace: &str, name: &str) -> Step {
        step(WriteRequest {
            target: resource.target(namespace, name),
            body: WriteBody::Create(json!({"apiVersion": "v1", "kind": resource.kind,
                "metadata": {"namespace": namespace, "name": name}})),
            dry_run: false,
        })
    }

    fn secret(namespace: &str, name: &str) -> Step {
        create(&ResourceRef::of::<Secret>(), namespace, name)
    }

    fn written(cluster: &MemoryCluster) -> Vec<String> {
        cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .map(|w| format!("{}/{}", w.target.namespace, w.target.name))
                    .collect()
            })
            .unwrap()
    }

    fn mongo_restore() -> (MemoryCluster, [Step; 2]) {
        let cluster = MemoryCluster::default();
        let make = |plural, kind, name, spec: Value| {
            let resource = ServedResource::readable("psmdb.percona.com", "v1", plural, kind, true);
            let target = resource.as_ref().target("shop", name);
            cluster.update(|s| s.served.push(resource));
            step(WriteRequest {
                target,
                body: WriteBody::Create(json!({"apiVersion":"psmdb.percona.com/v1", "kind":kind,
                    "metadata":{"name":name,"namespace":"shop"}, "spec":spec})),
                dry_run: false,
            })
        };
        let db = make(
            "perconaservermongodbs",
            "PerconaServerMongoDB",
            "copy",
            json!({}),
        );
        let restore = make(
            "perconaservermongodbrestores",
            "PerconaServerMongoDBRestore",
            "restore",
            json!({"clusterName":"copy"}),
        );
        (cluster, [db, restore])
    }

    #[tokio::test(start_paused = true)]
    async fn mongo_restore_waits_for_the_operators_first_look() {
        let (cluster, steps) = mongo_restore();
        let start = tokio::time::Instant::now();
        let (result, ()) = tokio::join!(run(&cluster, &steps), async {
            tokio::time::sleep(Duration::from_millis(750)).await;
            assert_eq!(written(&cluster), ["shop/copy"]);
            cluster.update(|s| s.dynamic[0].data["status"] = json!({"observedGeneration":1}));
        });
        result.unwrap();
        assert_eq!(written(&cluster), ["shop/copy", "shop/restore"]);
        assert_eq!(start.elapsed(), Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn mongo_restore_goes_ahead_after_fifteen_seconds() {
        for unreadable in [false, true] {
            let (cluster, steps) = mongo_restore();
            if unreadable {
                cluster.update(|s| {
                    s.broken
                        .insert("get perconaservermongodbs.psmdb.percona.com".to_owned());
                });
            }
            let start = tokio::time::Instant::now();
            run(&cluster, &steps).await.unwrap();
            assert_eq!(start.elapsed(), Duration::from_secs(15));
            assert_eq!(written(&cluster), ["shop/copy", "shop/restore"]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn mongo_restore_retry_does_not_wait_for_an_existing_database() {
        let (cluster, [db, restore]) = mongo_restore();
        run(&cluster, &[db]).await.unwrap();
        let start = tokio::time::Instant::now();
        run(&cluster, &[restore]).await.unwrap();
        assert!(start.elapsed().is_zero());
        assert_eq!(cluster.inspect(|s| s.object_reads).unwrap(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn mongo_restore_stops_if_the_database_was_replaced_or_deleted() {
        for replaced in [true, false] {
            let (cluster, steps) = mongo_restore();
            let (result, ()) = tokio::join!(run(&cluster, &steps), async {
                tokio::time::sleep(Duration::from_millis(250)).await;
                cluster.update(|s| {
                    if replaced {
                        s.dynamic[0].metadata.uid = Some("another".to_owned());
                        s.dynamic[0].data["status"] = json!({"observedGeneration":1});
                    } else {
                        s.dynamic.clear();
                    }
                });
            });
            assert_eq!(result.unwrap_err().kind, Kind::Changed);
            assert_eq!(written(&cluster), ["shop/copy"]);
        }
    }

    #[tokio::test]
    async fn a_replacement_waits_for_the_delete_and_the_same_name_elsewhere_is_another_object() {
        let cluster = MemoryCluster::default();
        let existing = run(&cluster, &[secret("first", "shared")]).await.unwrap();
        let delete = step(WriteRequest {
            target: ResourceRef::of::<Secret>().target("first", "shared"),
            body: WriteBody::Delete(Preconditions {
                uid: existing[0].uid.clone(),
                ..Preconditions::default()
            }),
            dry_run: false,
        });
        let steps = [
            delete,
            secret("first", "shared"),
            secret("second", "shared"),
        ];
        assert_eq!(waits(&steps).unwrap(), [false, true, false]);
        let applied = run(&cluster, &steps).await.unwrap();
        let effects: Vec<(&str, Option<&str>)> = applied
            .iter()
            .map(|a| (a.verb.as_str(), a.namespace.as_deref()))
            .collect();
        assert_eq!(
            effects,
            [
                ("delete", Some("first")),
                ("create", Some("first")),
                ("create", Some("second"))
            ]
        );
        assert_ne!(applied[1].uid, existing[0].uid);
    }

    /// The object was deleted and made again under its name after the review.
    #[tokio::test]
    async fn no_write_reaches_another_object_of_the_same_name() {
        let labels = json!({"apiVersion": "v1", "kind": "ConfigMap",
            "metadata": {"namespace": "shop", "name": "web", "labels": {"a": "b"}}});
        let uid = Some("reviewed".to_owned());
        let patch = add("/metadata/labels", json!({"a": "b"}));
        let taken = FieldConflict {
            field: ".metadata.labels.a".to_owned(),
            manager: "kubectl".to_owned(),
            now: None,
            zeabur: None,
            controller: false,
        };
        for write in [
            Write::patch(uid.as_deref(), vec![patch]),
            Write::MergePatch {
                uid: uid.clone(),
                body: json!({"metadata": {"labels": {"a": "b"}}}),
            },
            Write::Apply {
                uid: uid.clone(),
                body: labels,
                field_manager: FieldManager::Catalog,
                take: vec![taken],
            },
            Write::Delete {
                uid,
                resource_version: None,
            },
        ] {
            let cluster = MemoryCluster::default();
            let object = create(&ResourceRef::of::<ConfigMap>(), "shop", "web");
            let target = object.request.target.clone();
            run(&cluster, &[object]).await.unwrap();
            let refused = run(&cluster, &[step(crate::request(&target, &write))])
                .await
                .unwrap_err();
            assert_eq!(refused.kind, Kind::Changed, "{write:?}: {refused:?}");
            assert_eq!(refused.summary.key, "problem.summary.replaced", "{write:?}");
            assert_eq!(written(&cluster), ["shop/web"], "{write:?}");
        }
    }

    #[tokio::test]
    async fn an_object_gets_the_uid_of_the_owner_made_before_it() {
        let cluster = MemoryCluster::default();
        let mut owned = secret("shop", "owned");
        owned.owned = true;
        if let WriteBody::Create(object) = &mut owned.request.body {
            object["metadata"]["ownerReferences"] = json!([{"apiVersion": "v1",
                "kind": "ConfigMap", "name": "owner", "uid": "(filled in at apply)"}]);
        }
        let first = create(&ResourceRef::of::<ConfigMap>(), "shop", "owner");
        let applied = run(&cluster, &[first, owned.clone()]).await.unwrap();
        let sent = cluster
            .inspect(|s| s.writes.last().map(|w| w.body.clone()))
            .flatten();
        let Some(WriteBody::Create(object)) = sent else {
            panic!("the owned object is created");
        };
        assert_eq!(
            object["metadata"]["ownerReferences"][0]["uid"].as_str(),
            applied[0].uid.as_deref()
        );
        let refused = run(&cluster, &[owned]).await.unwrap_err();
        assert_eq!(refused.kind, Kind::BadRequest);
    }

    #[tokio::test]
    async fn an_apply_stops_at_a_refused_write_and_names_what_is_written() {
        let cluster = MemoryCluster::default();
        cluster.update(|s| {
            s.write_refusals.insert(
                "Secret/web".to_owned(),
                Status::new(500, "InternalError", "etcd is slow"),
            );
        });
        let steps = [
            create(&ResourceRef::of::<Namespace>(), "", "shop"),
            secret("shop", "web"),
            secret("shop", "never"),
        ];
        assert_eq!(waits(&steps).unwrap(), [false, true, true]);
        let problem = run(&cluster, &steps).await.unwrap_err();
        assert_eq!(written(&cluster), ["/shop"]);
        let failed = problem.failed.unwrap();
        assert_eq!((failed.step, failed.dry_run), (1, false));
        assert_eq!(failed.object.name, "web");
        assert_eq!(problem.applied.len(), 1);
        assert_eq!(problem.unknown, None);
        assert!(problem.detail.contains("Already written: Namespace shop."));
    }

    #[tokio::test]
    async fn a_write_whose_answer_is_lost_is_unknown_and_not_applied() {
        let memory = MemoryCluster::default();
        let cluster = Recording::new(memory.clone()).losing_answers_to("web");
        let steps = [
            secret("shop", "env"),
            secret("shop", "web"),
            secret("shop", "never"),
        ];
        let problem = run(&cluster, &steps).await.unwrap_err();
        assert_eq!(written(&memory), ["shop/env", "shop/web"]);
        assert_eq!(problem.applied.len(), 1);
        assert_eq!(problem.applied[0].name, "env");
        assert_eq!(problem.unknown.unwrap().name, "web");
    }

    /// Only a write that was sent, and whose answer did not arrive or did not read, may have been
    /// made. The answer to a dry run says nothing about a write.
    #[tokio::test]
    async fn only_a_sent_write_without_a_readable_answer_is_unknown() {
        let cluster = MemoryCluster::default();
        let steps = [secret("shop", "web")];
        for (error, dry_run, unknown) in [
            (ClusterError::Transport("reset".to_owned()), false, true),
            (ClusterError::Decode("not JSON".to_owned()), false, true),
            (
                ClusterError::Status(Status::new(502, "", "Bad Gateway")),
                false,
                true,
            ),
            (
                ClusterError::Status(Status::new(504, "Timeout", "no answer in time")),
                false,
                true,
            ),
            (ClusterError::Transport("reset".to_owned()), true, false),
            (ClusterError::Decode("not JSON".to_owned()), true, false),
            (
                ClusterError::Status(Status::new(403, "Forbidden", "no")),
                false,
                false,
            ),
            (
                ClusterError::Status(Status::new(502, "", "Bad Gateway")),
                false,
                true,
            ),
            (
                ClusterError::Status(Status::new(504, "Timeout", "no answer in time")),
                false,
                true,
            ),
        ] {
            let stopped = Stopped {
                applied: Vec::new(),
                step: 0,
                dry_run,
                error,
            };
            let problem = problem(&cluster, &steps, stopped).await;
            assert_eq!(problem.unknown.is_some(), unknown, "{problem:?}");
            assert_eq!(problem.failed.unwrap().dry_run, dry_run);
        }
    }

    /// Kubernetes makes it in each new namespace, before or after this write.
    #[tokio::test]
    async fn the_default_account_is_applied_whether_or_not_it_is_there() {
        let cluster = MemoryCluster::default();
        let account = |name: &str| {
            let target = ResourceRef::of::<ServiceAccount>().target("shop", name);
            let write = Write::Apply {
                uid: None,
                body: json!({"apiVersion": "v1", "kind": "ServiceAccount",
                    "metadata": {"namespace": "shop", "name": name}}),
                field_manager: FieldManager::Zeabur,
                take: Vec::new(),
            };
            [step(crate::request(&target, &write))]
        };
        let steps = account(zeabur_plan::DEFAULT_ACCOUNT);
        let made = run(&cluster, &steps).await.unwrap();
        let again = run(&cluster, &steps).await.unwrap();
        assert_eq!(again[0].uid, made[0].uid);
        let refused = run(&cluster, &account("other")).await.unwrap_err();
        assert_eq!(refused.kind, Kind::BadRequest);
    }

    #[test]
    fn a_patch_waits_for_the_owner_it_names_at_any_version() {
        let made = ResourceRef::new("serving.knative.dev", "v1", "services", "Service");
        for (api_version, waiting) in [
            ("serving.knative.dev/v1", Some(vec![false, true])),
            ("serving.knative.dev/v1beta1", Some(vec![false, true])),
            ("v1", None),
        ] {
            let mut patch = step(WriteRequest {
                target: ResourceRef::of::<Secret>().target("shop", "rules"),
                body: WriteBody::MergePatch(json!({"metadata": {"ownerReferences": [{
                    "apiVersion": api_version, "kind": "Service", "name": "owner", "uid": ""}]}})),
                dry_run: false,
            });
            patch.owned = true;
            let found = waits(&[create(&made, "shop", "owner"), patch]);
            assert_eq!(found.ok(), waiting, "{api_version}");
        }
    }
}
