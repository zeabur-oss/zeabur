//! The apply's check that no field a reviewed patch writes was taken by Helm, Argo CD or Flux
//! after the plan. The generation pin of a patch does not see it: a change of `managedFields`
//! alone leaves `metadata.generation` as it was. Zeabur's patches are not server-side apply, so
//! kube-apiserver does not refuse them for a field another manager owns; the tool would undo the
//! write at its next sync.

use std::collections::BTreeMap;

use serde_json::Value;
use zeabur_core::problem::{Kind, Problem};
use zeabur_graph::fields::owners_at;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ObjectTarget};
use zeabur_plan::Write;
use zeabur_plan::fields::reapplying_tool;

use super::{ReviewedWrite, write_request};
use crate::error::{ApiError, get_read, list_read, read_problem};

/// Refuses the first patch of `writes` that writes a field a reapplying tool owns now.
pub(super) async fn refuse_taken(
    cluster: &dyn Cluster,
    project: &str,
    writes: &[ReviewedWrite],
) -> Result<(), ApiError> {
    let mut listed: BTreeMap<String, Option<Vec<Value>>> = BTreeMap::new();
    for reviewed in writes {
        let paths = patched(&reviewed.write);
        if paths.is_empty() {
            continue;
        }
        let target = write_request(project, &reviewed.target, &reviewed.write).target;
        let what = format!("{} {}", target.kind, target.name);
        let Some(object) = current(cluster, &target, &mut listed).await? else {
            continue;
        };
        for (pointer, added) in &paths {
            let owners = owners_at(&object, pointer, *added);
            if let Some((manager, tool)) = owners
                .iter()
                .find_map(|m| reapplying_tool(m).map(|tool| (m, tool)))
            {
                return Err(ApiError::from(Problem {
                    managed_by: Some(tool),
                    ..Problem::new(
                        Kind::Managed,
                        format!(
                            "{pointer} of {what} has been managed by {manager} since the plan, \
                             which would restore it; change it there instead, or plan again."
                        ),
                    )
                }));
            }
        }
    }
    Ok(())
}

/// The object `target` names as it is now; `None` when it is gone. A namespaced object is found
/// in one list of its resource, kept in `listed`, so a person who may list but not get (Secrets)
/// is served; when the list is refused (`None` in `listed`), or for the Namespace, the object is
/// read by name, as a YAML edit reads it.
async fn current(
    cluster: &dyn Cluster,
    target: &ObjectTarget,
    listed: &mut BTreeMap<String, Option<Vec<Value>>>,
) -> Result<Option<Value>, ApiError> {
    let resource = target.resource();
    let what = format!("{} {}", target.kind, target.name);
    let decode = |e: serde_json::Error| {
        ApiError::from(ClusterError::Decode(e.to_string()).into_problem(&what))
    };
    if let Some(namespace) = target.namespace() {
        let key = format!("{}/{}", target.api_version, target.plural);
        if !listed.contains_key(&key) {
            let objects = match cluster.list_objects(&resource, Some(namespace)).await {
                Ok(objects) => Some(
                    objects
                        .unwrap_or_default()
                        .into_iter()
                        .map(serde_json::to_value)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(decode)?,
                ),
                Err(e) if e.is_refused() => None,
                Err(e) => {
                    let right = list_read(&resource.group, &resource.resource, Some(namespace));
                    return Err(read_problem(e, &what, right));
                }
            };
            listed.insert(key.clone(), objects);
        }
        if let Some(Some(objects)) = listed.get(&key) {
            return Ok(objects
                .iter()
                .find(|o| o.pointer("/metadata/name").and_then(Value::as_str) == Some(&target.name))
                .cloned());
        }
    }
    let object = cluster
        .find_object(&resource, target.namespace(), &target.name)
        .await
        .map_err(|e| {
            let right = get_read(
                &resource.group,
                &resource.resource,
                target.namespace(),
                &target.name,
            );
            read_problem(e, &what, right)
        })?;
    object.map(serde_json::to_value).transpose().map_err(decode)
}

/// The JSON Pointers a patch writes, each with the value an `add` puts there.
fn patched(write: &Write) -> Vec<(String, Option<&Value>)> {
    match write {
        Write::Patch { operations } => operations
            .iter()
            .filter(|op| op.get("op").and_then(Value::as_str) != Some("test"))
            .filter_map(|op| {
                let path = op.get("path").and_then(Value::as_str)?;
                let added = (op.get("op").and_then(Value::as_str) == Some("add"))
                    .then(|| op.get("value"))
                    .flatten();
                Some((path.to_owned(), added))
            })
            .collect(),
        Write::MergePatch { body } => {
            let mut out = Vec::new();
            leaves(body, String::new(), &mut out);
            out.into_iter().map(|p| (p, None)).collect()
        }
        Write::Create { .. } | Write::Delete { .. } | Write::EphemeralContainers { .. } => {
            Vec::new()
        }
    }
}

/// The pointers of the leaves of the merge patch `body` under `at`. `stringData` is written to
/// `data`, which is where kube-apiserver keeps it.
fn leaves(body: &Value, at: String, out: &mut Vec<String>) {
    let Some(map) = body.as_object() else {
        out.push(at);
        return;
    };
    for (key, value) in map {
        let key = if at.is_empty() && key == "stringData" {
            "data"
        } else {
            key.as_str()
        };
        let escaped = key.replace('~', "~0").replace('/', "~1");
        leaves(value, format!("{at}/{escaped}"), out);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_merge_patch_writes_its_leaves_and_string_data_lands_in_data() {
        let write = Write::MergePatch {
            body: json!({
                "data": {"a": null},
                "stringData": {"b": "x"},
                "metadata": {"labels": {"app.kubernetes.io/name": "y"}}
            }),
        };
        let mut paths: Vec<String> = patched(&write).into_iter().map(|(p, _)| p).collect();
        paths.sort();
        assert_eq!(
            paths,
            [
                "/data/a",
                "/data/b",
                "/metadata/labels/app.kubernetes.io~1name"
            ]
        );
    }
}
