//! The writes of an object that a plan reads first, such as a ConfigMap or a Secret. Like
//! `CreateOrPatch` of controller-runtime, [`put`] compares the object before and after; unlike it,
//! the write is refused when the object changed since it was read.

use json_patch::PatchOperation;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::{Metadata, Resource};
use zeabur_kube::{Cluster, ClusterExt as _, ObjectTarget, ResourceRef};
use zeabur_plan::Write;
use zeabur_plan::json::test;

use super::ClusterWrite;
use crate::error::{ApiError, read_problem, to_json};

/// The object `name`; `None` only when it does not exist. A Secret has its keys with empty values.
///
/// # Errors
///
/// When it could not be read; a `403` names the missing right.
pub(crate) async fn read<K: Resource + DeserializeOwned>(
    cluster: &dyn Cluster,
    namespace: Option<&str>,
    name: &str,
) -> Result<Option<K>, ApiError> {
    read_as(cluster, namespace, name, &format!("{} {name}", K::KIND)).await
}

/// [`read`] of the object that problems call `what`.
///
/// # Errors
///
/// See [`read`].
pub(crate) async fn read_as<K: Resource + DeserializeOwned>(
    cluster: &dyn Cluster,
    namespace: Option<&str>,
    name: &str,
    what: &str,
) -> Result<Option<K>, ApiError> {
    cluster
        .find(namespace, name)
        .await
        .map_err(|e| read_problem(e, what, ResourceRef::of::<K>().got(namespace, name)))
}

/// The write that turns `before`, the object as read, into `after`: a creation when there was
/// none, and `None` when they are the same.
///
/// # Errors
///
/// `500` when an object does not write as JSON.
pub(crate) fn put<K>(before: Option<&K>, after: &K) -> Result<Option<ClusterWrite>, ApiError>
where
    K: Resource + Metadata<Ty = ObjectMeta> + Serialize,
{
    let target = target(after);
    let Some(before) = before else {
        return Ok(Some(ClusterWrite::create(target, to_json(after)?)));
    };
    let json_patch::Patch(changes) = json_patch::diff(&to_json(before)?, &to_json(after)?);
    Ok((!changes.is_empty()).then(|| patch(target, before.metadata(), changes)))
}

/// The deletion of `before`, the object as read.
pub(crate) fn delete<K>(before: &K) -> ClusterWrite
where
    K: Resource + Metadata<Ty = ObjectMeta>,
{
    delete_read(target(before), before.metadata())
}

fn target<K: Resource + Metadata<Ty = ObjectMeta>>(object: &K) -> ObjectTarget {
    let meta = object.metadata();
    ResourceRef::of::<K>().target(
        meta.namespace.as_deref().unwrap_or_default(),
        meta.name.as_deref().unwrap_or_default(),
    )
}

/// `changes` of `target`, made only when it is still as read with `meta`. For a custom resource,
/// whose type may leave out fields; [`put`] works the changes of a built-in kind out.
pub(crate) fn patch(
    target: ObjectTarget,
    meta: &ObjectMeta,
    mut changes: Vec<PatchOperation>,
) -> ClusterWrite {
    let version = meta.resource_version.as_deref().unwrap_or_default();
    changes.insert(0, test("/metadata/resourceVersion", json!(version)));
    ClusterWrite::new(target, Write::patch(meta.uid.as_deref(), changes))
}

/// The deletion of `target`, made only when it is still as read with `meta`.
pub(crate) fn delete_read(target: ObjectTarget, meta: &ObjectMeta) -> ClusterWrite {
    // Kubernetes takes an absent precondition as none, and no object has an empty one.
    let write = Write::Delete {
        uid: Some(meta.uid.clone().unwrap_or_default()),
        resource_version: Some(meta.resource_version.clone().unwrap_or_default()),
    };
    ClusterWrite::new(target, write)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use zeabur_core::problem::Kind;
    use zeabur_kube::k8s_openapi::api::core::v1::ConfigMap;
    use zeabur_kube::memory::{MemoryCluster, State};

    use super::*;
    use crate::writes::carry_out;

    fn holding(value: &str) -> ConfigMap {
        ConfigMap {
            metadata: ObjectMeta {
                name: Some("settings".to_owned()),
                namespace: Some("shop".to_owned()),
                ..ObjectMeta::default()
            },
            data: Some(BTreeMap::from([("key".to_owned(), value.to_owned())])),
            ..ConfigMap::default()
        }
    }

    async fn stored(cluster: &dyn Cluster) -> Option<String> {
        let found: Option<ConfigMap> = cluster.find(Some("shop"), "settings").await.unwrap();
        found.and_then(|c| c.data?.remove("key"))
    }

    async fn send(cluster: &Arc<dyn Cluster>, write: Option<ClusterWrite>) -> Result<(), Kind> {
        let writes: Vec<_> = write.into_iter().collect();
        carry_out(cluster, &writes)
            .await
            .map(drop)
            .map_err(|problem| problem.kind)
    }

    #[derive(Clone, Copy, PartialEq)]
    enum After {
        Same,
        Changed,
        MadeAgain,
    }

    #[tokio::test]
    async fn a_write_reaches_only_the_object_that_was_read() {
        // What was there, what happens after the read, what is put or `None` for a deletion, and
        // what is there then.
        for (before, after, put_value, wanted) in [
            (None, After::Same, Some("new"), Ok(Some("new"))),
            (None, After::Changed, Some("new"), Err(Some("theirs"))),
            (Some("old"), After::Same, Some("new"), Ok(Some("new"))),
            (
                Some("old"),
                After::Changed,
                Some("new"),
                Err(Some("theirs")),
            ),
            (Some("old"), After::MadeAgain, Some("new"), Err(Some("old"))),
            (Some("old"), After::Changed, Some("old"), Ok(Some("theirs"))),
            (Some("old"), After::Same, None, Ok(None)),
            (Some("old"), After::Changed, None, Err(Some("theirs"))),
            (Some("old"), After::MadeAgain, None, Err(Some("old"))),
        ] {
            let case = format!("{before:?}, then put {put_value:?}");
            let cluster: Arc<dyn Cluster> = Arc::new(MemoryCluster::new(State::default()));
            if let Some(value) = before {
                send(&cluster, put(None, &holding(value)).unwrap())
                    .await
                    .unwrap();
            }
            let found: Option<ConfigMap> = read(cluster.as_ref(), Some("shop"), "settings")
                .await
                .unwrap();
            let changed = |value: &str| ConfigMap {
                data: holding(value).data,
                ..found.clone().unwrap_or_else(|| holding(value))
            };
            let write = put_value.map_or_else(
                || found.as_ref().map(delete),
                |value| put(found.as_ref(), &changed(value)).unwrap(),
            );
            if after == After::Changed {
                let theirs = put(found.as_ref(), &changed("theirs")).unwrap();
                send(&cluster, theirs).await.unwrap();
            } else if after == After::MadeAgain {
                send(&cluster, found.as_ref().map(delete)).await.unwrap();
                send(&cluster, put(None, &holding("old")).unwrap())
                    .await
                    .unwrap();
            }
            let sent = send(&cluster, write).await;
            let (Ok(left) | Err(left)) = wanted;
            assert_eq!(sent.is_ok(), wanted.is_ok(), "{case}: {sent:?}");
            assert_eq!(stored(cluster.as_ref()).await.as_deref(), left, "{case}");
        }
    }

    #[tokio::test]
    async fn an_object_that_cannot_be_read_is_not_absent() {
        let cluster = MemoryCluster::new(State::default());
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("configmaps".to_owned());
        });
        let error = read::<ConfigMap>(&cluster, Some("shop"), "settings")
            .await
            .unwrap_err();
        let denied = ResourceRef::of::<ConfigMap>().got(Some("shop"), "settings");
        assert_eq!(error.0.denied, Some(denied));
    }
}
