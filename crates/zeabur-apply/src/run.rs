//! The one executor of plans, and what it answers.
//!
//! A plan is a list of [`Step`]s in the order they are sent. The planner decides the order; the
//! executor only decides how far ahead it can try. It dry-runs every step it can before it sends
//! the first one, so a refusal stops the apply before it changes anything. A step that needs
//! something an earlier step makes cannot be tried before that is real: it starts a new group,
//! dry-run once the group before it is sent. Two things make a dry run wait:
//!
//! - an earlier step makes its Namespace, or relabels it for Pod Security admission;
//! - it names as its owner an object an earlier step makes, whose `uid` only the answer has.
//!
//! Only the real MongoDB restore waits for the operator to see the new database. Its controllers
//! share a cache, and [`updateStatus`] writes `observedGeneration` after the first reconciliation.
//!
//! [`updateStatus`]: https://github.com/percona/percona-server-mongodb-operator/blob/v1.24.0/pkg/controller/perconaservermongodb/status.go#L309
//!
//! The second write of one object in a group, such as a binding deleted and made again, is not
//! tried.
//!
//! An apply is not one transaction: kube-apiserver has none across objects. [`run`] answers the
//! effects kube-apiserver confirmed, in order, and when it stops, the step it stopped at and
//! whether that write may have been made. It takes nothing back and repeats nothing.
//! [`run_to_end()`] does so in a task of its own, so a browser that closes stops no apply halfway.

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
use zeabur_model::id::ObjectKey;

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
    /// What was sent, which can differ from the step's: see the `default` ServiceAccount.
    pub sent: WriteBody,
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
    let owners = owners(steps)?;
    all_name_uids(steps)?;
    match execute(cluster, steps, &owners).await {
        Ok(applied) => Ok(applied),
        Err(stopped) => Err(Box::new(problem(cluster, steps, *stopped).await)),
    }
}

async fn execute(
    cluster: &dyn Cluster,
    steps: &[Step],
    owners: &[Option<usize>],
) -> Result<Vec<AppliedObject>, Box<Stopped>> {
    let mut applied: Vec<AppliedObject> = Vec::new();
    let mut start = 0;
    while start < steps.len() {
        let end = (start + 1..steps.len())
            .find(|&later| waits(steps, owners, start..later, later))
            .unwrap_or(steps.len());
        let mut tried = BTreeSet::new();
        let mut requests = Vec::new();
        for (index, (step, owner)) in steps.iter().zip(owners).enumerate().take(end).skip(start) {
            let mut request = step.request.clone();
            if let Some(owner) = owner {
                let uid = applied.get(*owner).and_then(|made| made.uid.as_deref());
                if !own(&mut request.body, uid) {
                    return Err(Box::new(Stopped {
                        applied,
                        step: index,
                        dry_run: true,
                        sent: request.body,
                        error: ClusterError::Decode(format!(
                            "kube-apiserver gave the owner of {} no uid",
                            step.shown
                        )),
                    }));
                }
            }
            requests.push((index, request, tried.insert(key(&step.request.target))));
        }
        for dry_run in [true, false] {
            for (index, request, first) in &mut requests {
                if dry_run && !*first {
                    continue;
                }
                if let Some(uid) = made(&applied, &request.target) {
                    name_uid(&mut request.body, uid);
                }
                let result = async {
                    if !dry_run && request.target.kind == "PerconaServerMongoDBRestore" {
                        wait_for_mongodb(cluster, request, &applied).await?;
                    }
                    write_once(cluster, request, dry_run).await
                }
                .await;
                match result {
                    Ok(_) if dry_run => {}
                    Ok(written) => applied.push(effect(request, Some(written))),
                    Err(error) => {
                        return Err(Box::new(Stopped {
                            applied,
                            step: *index,
                            dry_run,
                            sent: request.body.clone(),
                            error,
                        }));
                    }
                }
            }
        }
        start = end;
    }
    Ok(applied)
}

/// The uid of the object an earlier step of the apply made at `target`.
fn made<'a>(applied: &'a [AppliedObject], target: &ObjectTarget) -> Option<&'a str> {
    applied
        .iter()
        .rev()
        .find(|made| {
            made.api_version == target.api_version
                && made.kind == target.kind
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

/// Refuses a merge patch or an apply that names no uid, unless an earlier step makes its object.
fn all_name_uids(steps: &[Step]) -> Result<(), Box<Problem>> {
    let mut before = BTreeSet::new();
    for step in steps {
        let named = !matches!(
            step.request.body,
            WriteBody::MergePatch(_) | WriteBody::Apply(_) | WriteBody::ApplyAs { .. }
        ) || crate::uid_in(&step.request.body).is_some();
        if !named && !before.contains(&key(&step.request.target)) {
            return Err(Box::new(Problem::new(
                Kind::BadRequest,
                format!(
                    "The write of {} names no uid, and no earlier write makes it.",
                    step.shown
                ),
            )));
        }
        before.insert(key(&step.request.target));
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
                    ) && target.api_version == owner.api_version
                        && target.kind == owner.kind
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

/// Whether the step `later` cannot be tried until the steps `earlier` are sent.
fn waits(
    steps: &[Step],
    owners: &[Option<usize>],
    earlier: std::ops::Range<usize>,
    later: usize,
) -> bool {
    let owned = owners
        .get(later)
        .copied()
        .flatten()
        .is_some_and(|owner| earlier.contains(&owner));
    owned
        || steps.get(later).is_some_and(|step| {
            steps
                .get(earlier)
                .into_iter()
                .flatten()
                .any(|before| opens(&before.request, &step.request.target.namespace))
        })
}

/// Whether `request` makes `namespace`, or changes the Pod Security level its pods are admitted
/// at. kube-apiserver refuses a dry run in a namespace that does not exist, and that of a pod the
/// level does not allow.
fn opens(request: &WriteRequest, namespace: &str) -> bool {
    let target = &request.target;
    if target.kind != "Namespace"
        || target.api_version != "v1"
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
            // A patch that does not read is refused in the dry run.
            json_patch::Patch::deserialize(operations).is_ok_and(|patch| {
                patch.iter().any(|op| {
                    !matches!(op, PatchOperation::Test(_))
                        && ["/metadata/labels", enforce.as_str()].contains(&op.path().as_str())
                })
            })
        }
        WriteBody::EphemeralContainers(_) | WriteBody::Delete(_) => false,
    }
}

fn key(target: &ObjectTarget) -> ObjectKey<'_> {
    ObjectKey::new(
        &target.api_version,
        &target.plural,
        &target.namespace,
        &target.name,
    )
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
    if request.target.api_version != "psmdb.percona.com/v1" {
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

/// Sends `request`. kube-apiserver makes the `default` ServiceAccount of a new namespace on its
/// own, and may be first; a creation of it that meets one becomes the patch that switches its token
/// off.
async fn write_once(
    cluster: &dyn Cluster,
    request: &mut WriteRequest,
    dry_run: bool,
) -> Result<Written, ClusterError> {
    request.dry_run = dry_run;
    let result = cluster.write(request).await;
    let taken = matches!(&result, Err(e) if e.code() == Some(409));
    if taken
        && request.target.kind == "ServiceAccount"
        && request.target.name == zeabur_plan::DEFAULT_ACCOUNT
        && matches!(request.body, WriteBody::Create(_))
    {
        request.body = WriteBody::JsonPatch(serde_json::json!([
            {"op": "add", "path": "/automountServiceAccountToken", "value": false}
        ]));
        return cluster.write(request).await;
    }
    result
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
        api_version: target.api_version.clone(),
        kind: target.kind.clone(),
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
        sent,
        error,
    } = stopped;
    let Some(step) = steps.get(index) else {
        return error.into_problem("a write");
    };
    let mut values = SecretValues::default();
    for WriteRequest { target, body, .. } in steps.iter().map(|step| &step.request) {
        values.add_written(&target.api_version, &target.kind, body);
    }
    let sent = WriteRequest {
        target: step.request.target.clone(),
        body: sent,
        dry_run,
    };
    let mut problem = refused(cluster, &step.shown, &sent, error, &values).await;
    problem.at = step.change.map(|change| ProblemAt {
        change,
        line: None,
        field: refusals::refused_field(&problem),
    });
    let object = effect(&sent, None);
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
    use zeabur_plan::{FieldConflict, FieldManager, Write};

    use super::*;

    fn step(request: WriteRequest) -> Step {
        Step {
            shown: format!("{} {}", request.target.kind, request.target.name),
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
            assert_eq!(cluster.inspect(|s| s.dry_runs).unwrap(), 2);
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
    async fn a_replacement_only_tries_the_delete_and_the_same_name_elsewhere_is_another_object() {
        let cluster = MemoryCluster::default();
        let existing = run(&cluster, &[secret("first", "shared")]).await.unwrap();
        let before = cluster.inspect(|s| s.dry_runs).unwrap();
        let delete = step(WriteRequest {
            target: ResourceRef::of::<Secret>().target("first", "shared"),
            body: WriteBody::Delete(Preconditions {
                uid: existing[0].uid.clone(),
                ..Preconditions::default()
            }),
            dry_run: false,
        });
        let applied = run(
            &cluster,
            &[
                delete,
                secret("first", "shared"),
                secret("second", "shared"),
            ],
        )
        .await
        .unwrap();
        assert_eq!(cluster.inspect(|s| s.dry_runs), Some(before + 2));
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
        let patch = json!({"op": "add", "path": "/metadata/labels", "value": {"a": "b"}});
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
    async fn a_refused_dry_run_writes_nothing() {
        let cluster = MemoryCluster::default();
        cluster.update(|s| {
            s.forbidden_writes.insert("Secret/second".to_owned());
        });
        let problem = run(
            &cluster,
            &[secret("shop", "first"), secret("shop", "second")],
        )
        .await
        .unwrap_err();
        assert_eq!(written(&cluster), Vec::<String>::new());
        let failed = problem.failed.unwrap();
        assert_eq!((failed.step, failed.dry_run), (1, true));
        assert_eq!((problem.applied, problem.unknown), (Vec::new(), None));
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
                sent: steps[0].request.body.clone(),
                error,
            };
            let problem = problem(&cluster, &steps, stopped).await;
            assert_eq!(problem.unknown.is_some(), unknown, "{problem:?}");
            assert_eq!(problem.failed.unwrap().dry_run, dry_run);
        }
    }

    #[tokio::test]
    async fn an_account_kubernetes_made_first_is_patched_and_reported_as_patched() {
        let cluster = MemoryCluster::default();
        let account = || {
            create(
                &ResourceRef::of::<ServiceAccount>(),
                "shop",
                zeabur_plan::DEFAULT_ACCOUNT,
            )
        };
        run(&cluster, &[account()]).await.unwrap();
        let applied = run(&cluster, &[account()]).await.unwrap();
        assert_eq!(applied[0].verb, "patch");
    }

    #[tokio::test]
    async fn a_patch_that_waits_for_its_owner_is_tried_before_it_is_sent() {
        let cluster = MemoryCluster::default();
        let mut patch = step(WriteRequest {
            target: ResourceRef::of::<Secret>().target("shop", "rules"),
            body: WriteBody::MergePatch(json!({"metadata": {"ownerReferences": [{
                "apiVersion": "v1", "kind": "ConfigMap", "name": "owner", "uid": ""}]}})),
            dry_run: false,
        });
        patch.owned = true;
        let first = create(&ResourceRef::of::<ConfigMap>(), "shop", "owner");
        let steps = [secret("shop", "rules"), first, patch];
        run(&cluster, &steps).await.unwrap();
        assert_eq!(cluster.inspect(|s| s.dry_runs), Some(3));
    }
}
