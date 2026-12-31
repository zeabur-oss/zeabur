//! The review of a cluster plan: each write tried as the person, and the object before and after
//! it as kube-apiserver answers.
//!
//! [`run`](crate::run()) sends the writes that were tried here. `kubectl diff` shows a change the
//! same way: the live object next to the answer to a server-side dry run [kubectl-diff].
//!
//! [kubectl-diff]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/kubectl/pkg/cmd/diff/diff.go

use std::collections::BTreeMap;

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_core::problem::Problem;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, WriteBody, WriteRequest};

use crate::run::key;
use crate::{ClusterWrite, Stopped, problem, steps, trial, waits, yaml};

/// Dry-runs each of `writes` as the person, in order, and gives it the object before and after.
/// A write that needs an earlier one made first is not tried ([`waits`]).
///
/// The object before is left out for a Secret, whose values are hidden on both sides, and for one
/// the person may not read.
///
/// # Errors
///
/// The refusal of the first write that kube-apiserver would refuse; `400` for a write whose owner
/// no earlier write makes; what the read of an object answers when it fails.
pub async fn review(
    cluster: &dyn Cluster,
    writes: &mut [ClusterWrite],
) -> Result<(), Box<Problem>> {
    let steps = steps(writes);
    let waits = waits(&steps)?;
    let mut now = BTreeMap::new();
    for (index, ((write, step), waits)) in writes.iter_mut().zip(&steps).zip(waits).enumerate() {
        let request = &step.request;
        let before = match now.remove(&key(&request.target)) {
            Some(made) => made,
            None => live(cluster, request)
                .await
                .map_err(|e| Box::new(e.into_problem(&step.shown)))?,
        };
        let after = if waits {
            Ok(sent(before.as_ref(), &request.body))
        } else {
            cluster
                .write(&trial(request))
                .await
                .map(|written| written.object)
        };
        let after = match after {
            Ok(after) => after.filter(|_| !matches!(request.body, WriteBody::Delete(_))),
            Err(error) => {
                let stopped = Stopped {
                    applied: Vec::new(),
                    step: index,
                    dry_run: true,
                    error,
                };
                return Err(Box::new(problem(cluster, &steps, stopped).await));
            }
        };
        write.before_yaml = before
            .filter(|_| !request.target.resource().is_secret())
            .and_then(|before| yaml(&before));
        write.after_yaml = after.as_ref().and_then(yaml);
        now.insert(key(&request.target), after);
    }
    Ok(())
}

/// The object `request` is about to change; none for a creation.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
async fn live(
    cluster: &dyn Cluster,
    request: &WriteRequest,
) -> Result<Option<Value>, ClusterError> {
    let target = &request.target;
    let resource = target.resource();
    if resource.is_secret()
        || matches!(
            request.body,
            WriteBody::Create(_) | WriteBody::CreateAs { .. }
        )
    {
        return Ok(None);
    }
    match cluster
        .find_object(&resource, target.namespace(), &target.name)
        .await
    {
        Ok(found) => found
            .map(serde_json::to_value)
            .transpose()
            .map_err(|e| ClusterError::Decode(e.to_string())),
        Err(error) if error.is_refused() => Ok(None),
        Err(error) => Err(error),
    }
}

/// The object `body` asks for, for a write that is not tried: what it sends, over `before`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn sent(before: Option<&Value>, body: &WriteBody) -> Option<Value> {
    match body {
        WriteBody::Create(object)
        | WriteBody::CreateAs { object, .. }
        | WriteBody::Apply(object)
        | WriteBody::ApplyAs { object, .. } => Some(object.clone()),
        WriteBody::MergePatch(patch) => {
            let mut after = before?.clone();
            json_patch::merge(&mut after, patch);
            Some(after)
        }
        WriteBody::JsonPatch(_) | WriteBody::EphemeralContainers(_) | WriteBody::Delete(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_kube::ResourceRef;
    use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, Secret};
    use zeabur_kube::memory::MemoryCluster;
    use zeabur_plan::Write;
    use zeabur_plan::json::{replace, test};

    use super::*;
    use crate::WriteTarget;

    fn create(resource: &ResourceRef, namespace: &str, name: &str, rest: &Value) -> ClusterWrite {
        let mut body = json!({"apiVersion": "v1", "kind": resource.kind,
            "metadata": {"name": name, "namespace": namespace}});
        json_patch::merge(&mut body, rest);
        ClusterWrite::create(WriteTarget::of(resource, namespace, name), body)
    }

    fn config(name: &str, value: &str) -> ClusterWrite {
        let data = json!({"data": {"a": value}});
        create(&ResourceRef::of::<ConfigMap>(), "shop", name, &data)
    }

    #[tokio::test]
    async fn a_review_shows_the_object_before_and_after_and_no_value_of_a_secret() {
        let cluster = MemoryCluster::default();
        let made = crate::run(&cluster, &steps(&[config("web", "old")])).await;
        let uid = made.unwrap()[0].uid.clone();
        let key = json!({"stringData": {"key": "hunter2"}});
        let mut writes = [
            ClusterWrite::new(
                WriteTarget::of(&ResourceRef::of::<ConfigMap>(), "shop", "web"),
                Write::patch(uid.as_deref(), vec![replace("/data/a", json!("new"))]),
            ),
            create(&ResourceRef::of::<Secret>(), "shop", "keys", &key),
            create(&ResourceRef::of::<Namespace>(), "", "other", &json!({})),
            create(
                &ResourceRef::of::<ConfigMap>(),
                "other",
                "later",
                &json!({}),
            ),
        ];
        review(&cluster, &mut writes).await.unwrap();
        let [edit, secret, _, later] = &writes;
        assert!(edit.before_yaml.as_ref().unwrap().contains("a: old"));
        assert!(edit.after_yaml.as_ref().unwrap().contains("a: new"));
        let shown = secret.after_yaml.as_ref().unwrap();
        assert!(
            shown.contains("key:") && !shown.contains("hunter2"),
            "{shown}"
        );
        let tried = cluster.inspect(|s| s.tried.iter().any(|t| t.target.name == "later"));
        assert_eq!(tried, Some(false), "it waits for its Namespace");
        assert!(later.after_yaml.as_ref().unwrap().contains("name: later"));
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(1));
    }

    /// Given a patch for one version of its object, when a controller writes the status while the
    /// review is made, then the review shows the change, and only the apply is refused.
    #[tokio::test]
    async fn a_status_written_during_a_review_does_not_refuse_it() {
        let cluster = MemoryCluster::default();
        let made = crate::run(&cluster, &steps(&[config("web", "old")])).await;
        let made = made.unwrap();
        cluster.update(|s| {
            s.status_writers.insert("ConfigMap/web".to_owned());
        });
        let version = json!(made[0].resource_version);
        let patch = vec![
            test("/metadata/resourceVersion", version),
            replace("/data/a", json!("new")),
        ];
        let mut writes = [ClusterWrite::new(
            WriteTarget::of(&ResourceRef::of::<ConfigMap>(), "shop", "web"),
            Write::patch(made[0].uid.as_deref(), patch),
        )];
        review(&cluster, &mut writes).await.unwrap();
        assert!(writes[0].after_yaml.as_ref().unwrap().contains("a: new"));
        assert!(crate::run(&cluster, &steps(&writes)).await.is_err());
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(1));
    }

    #[tokio::test]
    async fn a_review_is_refused_where_kubernetes_refuses_a_write() {
        let cluster = MemoryCluster::default();
        cluster.update(|s| {
            s.forbidden_writes.insert("ConfigMap/second".to_owned());
        });
        let mut writes = [config("first", ""), config("second", "")];
        let problem = review(&cluster, &mut writes).await.unwrap_err();
        let failed = problem.failed.unwrap();
        assert_eq!((failed.step, failed.dry_run), (1, true));
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }
}
