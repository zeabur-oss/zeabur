//! A YAML edit as a JSON Patch: the difference between the object as read and the object as the
//! person edited it (`json_patch::diff`) [rfc6902].
//!
//! Fields the server owns (`status`, `metadata.resourceVersion`, `uid`, `generation`,
//! `creationTimestamp`, `managedFields`, …) and the annotations controllers and tools keep for
//! themselves ([`MANAGED_ANNOTATIONS`]) are kept as read, whether the edit keeps, changes or drops
//! them: the YAML a person edits leaves them out. Lists are compared by position.
//!
//! The plan's precondition pins the object: its `metadata.generation`, or its `resourceVersion`
//! when it has no generation. The generation changes with the spec only
//! [k8s-conventions-metadata], so a patch of an object with a generation first tests each
//! metadata field it changes (labels, annotations, finalizers), as read.
//!
//! [rfc6902]: https://www.rfc-editor.org/rfc/rfc6902
//! [k8s-conventions-metadata]: https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md#metadata

use std::collections::BTreeSet;

use serde_json::{Map, Value};
pub use zeabur_graph::manifest::LAST_APPLIED;

use crate::json::test;

#[expect(clippy::disallowed_types, reason = "a JSON Patch operation is JSON")]
type PatchOperation = Value;

/// Annotations an edit never changes.
///
/// `kubectl apply`'s copy of the last applied object, and the revision the Deployment controller
/// numbers the current template with ([`crate::releases::REVISION`]). The controller writes the
/// revision after a template change, so an edit loaded before that write would otherwise set it
/// back.
pub const MANAGED_ANNOTATIONS: [&str; 2] = [LAST_APPLIED, crate::releases::REVISION];

/// Metadata fields an edit never changes besides those a manifest leaves out
/// ([`zeabur_graph::manifest::SERVER_METADATA`]): a deletion under way and the owners. The YAML a
/// person edits shows these, so an edit of them is ignored, not refused.
const EDIT_IGNORES: [&str; 3] = [
    "deletionTimestamp",
    "deletionGracePeriodSeconds",
    "ownerReferences",
];

/// `object` without what an edit never changes.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn editable(object: &Value) -> Value {
    let mut out = object.clone();
    if let Some(map) = out.as_object_mut() {
        map.remove("status");
    }
    if let Some(metadata) = out.get_mut("metadata").and_then(Value::as_object_mut) {
        for field in zeabur_graph::manifest::SERVER_METADATA
            .iter()
            .chain(&EDIT_IGNORES)
        {
            metadata.remove(*field);
        }
        if let Some(annotations) = metadata
            .get_mut("annotations")
            .and_then(Value::as_object_mut)
        {
            for annotation in MANAGED_ANNOTATIONS {
                annotations.remove(annotation);
            }
            if annotations.is_empty() {
                metadata.remove("annotations");
            }
        }
    }
    out
}

/// `edited` with what an edit never changes taken from `current`.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn kept(current: &Value, edited: &Value) -> Value {
    let mut wanted = editable(edited);
    let (Some(read), Some(out)) = (current.as_object(), wanted.as_object_mut()) else {
        return wanted;
    };
    if let Some(status) = read.get("status") {
        out.insert("status".to_owned(), status.clone());
    }
    let Some(read) = read.get("metadata").and_then(Value::as_object) else {
        return wanted;
    };
    let Some(metadata) = out
        .entry("metadata")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
    else {
        return wanted;
    };
    for field in zeabur_graph::manifest::SERVER_METADATA
        .iter()
        .chain(&EDIT_IGNORES)
    {
        if let Some(value) = read.get(*field) {
            metadata.insert((*field).to_owned(), value.clone());
        }
    }
    let managed: Map<String, Value> = read
        .get("annotations")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(name, _)| MANAGED_ANNOTATIONS.contains(&name.as_str()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    if !managed.is_empty()
        && let Some(annotations) = metadata
            .entry("annotations")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
    {
        annotations.extend(managed);
    }
    wanted
}

/// `edited`, which a person made from `base`, with what changed between `base` and `current`.
///
/// # Errors
///
/// The path of a field that both changed, each to another value. A list is one field.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn rebased(base: &Value, edited: &Value, current: &Value) -> Result<Value, String> {
    let merged = merged(
        Some(&editable(base)),
        Some(&editable(edited)),
        Some(&editable(current)),
        "",
    )?;
    Ok(merged.unwrap_or_default())
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn merged(
    base: Option<&Value>,
    edited: Option<&Value>,
    current: Option<&Value>,
    path: &str,
) -> Result<Option<Value>, String> {
    if edited == current || base == current {
        return Ok(edited.cloned());
    }
    if base == edited {
        return Ok(current.cloned());
    }
    let (Some(Value::Object(ours)), Some(Value::Object(theirs))) = (edited, current) else {
        return Err(path.to_owned());
    };
    let before = base.and_then(Value::as_object);
    let mut out = Map::new();
    for key in ours.keys().chain(theirs.keys()) {
        if out.contains_key(key) {
            continue;
        }
        let inner = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let value = merged(
            before.and_then(|fields| fields.get(key)),
            ours.get(key),
            theirs.get(key),
            &inner,
        )?;
        if let Some(value) = value {
            out.insert(key.clone(), value);
        }
    }
    Ok(Some(Value::Object(out)))
}

/// The operations that turn `current`, the object as read, into `edited`, the object as the
/// person wrote it: one group per change, after a `test` of the metadata field it is the first
/// to change.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn edit_operations(current: &Value, edited: &Value) -> Vec<Vec<PatchOperation>> {
    let wanted = kept(current, edited);
    let Ok(Value::Array(diff)) = serde_json::to_value(json_patch::diff(current, &wanted)) else {
        return Vec::new();
    };
    let generation = current
        .pointer("/metadata/generation")
        .is_some_and(Value::is_number);
    let mut tested = BTreeSet::new();
    let mut out = Vec::new();
    for operation in diff {
        let path = operation
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut operations = Vec::new();
        if generation
            && let Some(field) = metadata_field(&path)
            && tested.insert(field.clone())
            && let Some(value) = current.pointer(&field)
        {
            operations.push(test(&field, value.clone()));
        }
        operations.push(operation);
        out.push(operations);
    }
    out
}

/// The JSON Patch that turns `current` into `edited`, refused when the object changed since it was
/// read; `None` when they are the same.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn guarded_edit(current: &Value, edited: &Value) -> Option<Vec<PatchOperation>> {
    let mut operations: Vec<_> = edit_operations(current, edited)
        .into_iter()
        .flatten()
        .collect();
    (!operations.is_empty()).then(|| {
        if let Some(test) = crate::plan::precondition(Some(current), &operations) {
            operations.insert(0, test);
        }
        operations
    })
}

/// The metadata field `path` is in, as a pointer: `/metadata/labels` for
/// `/metadata/labels/app`.
fn metadata_field(path: &str) -> Option<String> {
    let field = path.strip_prefix("/metadata/")?.split('/').next()?;
    Some(format!("/metadata/{field}"))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::json::apply_patch;

    fn patched(current: &Value, edited: &Value) -> Value {
        let operations: Vec<Value> = edit_operations(current, edited)
            .into_iter()
            .flatten()
            .collect();
        apply_patch(current, &operations).unwrap()
    }

    /// A small Deployment-like object: keyed containers with keyed env, and an unkeyed list.
    /// The alphabets are small so a current and an edited object share most entries.
    fn object() -> impl Strategy<Value = Value> {
        let env = prop::collection::vec(
            (prop::sample::select(vec!["A", "B", "C", "D"]), 0..3_u8),
            0..4,
        );
        let container = (
            prop::sample::select(vec!["app", "side", "init"]),
            1..3_u8,
            env,
        );
        (
            1..3_u8,
            prop::collection::vec(container, 0..4),
            prop::collection::vec(prop::sample::select(vec!["x", "y", "z"]), 0..3),
        )
            .prop_map(|(replicas, containers, args)| {
                let mut seen = Vec::new();
                let containers: Vec<Value> = containers
                    .into_iter()
                    .filter(|(name, ..)| {
                        let fresh = !seen.contains(name);
                        seen.push(*name);
                        fresh
                    })
                    .map(|(name, image, env)| {
                        let mut names = Vec::new();
                        let env: Vec<Value> = env
                            .into_iter()
                            .filter(|(n, _)| {
                                let fresh = !names.contains(n);
                                names.push(*n);
                                fresh
                            })
                            .map(|(n, v)| json!({"name": n, "value": v.to_string()}))
                            .collect();
                        json!({"name": name, "image": format!("{name}:{image}"), "env": env})
                    })
                    .collect();
                json!({"spec": {"replicas": replicas, "template": {"spec": {
                    "containers": containers, "args": args}}}})
            })
    }

    proptest! {
        /// The patch reproduces the edit exactly, whatever was added, removed, reordered or
        /// changed, so the plan a person approves writes what they typed.
        #[test]
        fn the_patch_turns_the_object_into_the_edit(current in object(), edited in object()) {
            prop_assert_eq!(patched(&current, &edited), edited);
        }

        /// Editing some containers of a list never touches the others: an untouched one gets
        /// no operation.
        #[test]
        fn an_untouched_container_gets_no_operation(
            current in object(),
            touch in prop::collection::vec(0..3_u8, 4),
        ) {
            let mut edited = current.clone();
            let mut untouched = Vec::new();
            if let Some(containers) = edited.pointer_mut("/spec/template/spec/containers").and_then(Value::as_array_mut) {
                for (at, (container, action)) in containers.iter_mut().zip(&touch).enumerate() {
                    match action {
                        1 => container["image"] = json!("edited:1"),
                        2 => container["env"] = json!([{"name": "E", "value": "edited"}]),
                        _ => untouched.push(at),
                    }
                }
            }
            let paths: Vec<String> = edit_operations(&current, &edited)
                .into_iter()
                .flatten()
                .filter_map(|o| o["path"].as_str().map(str::to_owned))
                .collect();
            let containers = "/spec/template/spec/containers";
            prop_assert!(!paths.iter().any(|p| p == containers), "replaced whole: {:?}", paths);
            for at in untouched {
                let entry = format!("{containers}/{at}");
                prop_assert!(!paths.iter().any(|p| p == &entry || p.starts_with(&format!("{entry}/"))), "{} in {:?}", entry, paths);
            }
        }
    }

    #[test]
    fn an_edit_keeps_what_changed_since_it_began() {
        let base = json!({"spec": {"replicas": 2, "paused": false}, "metadata": {"name": "api"}});
        let edited = json!({"spec": {"replicas": 2, "paused": true}, "metadata": {"name": "api"}});
        let current = json!({"spec": {"replicas": 5, "paused": false, "strategy": {"type": "Recreate"}},
            "metadata": {"name": "api", "labels": {"tier": "web"}}});

        assert_eq!(
            rebased(&base, &edited, &current),
            Ok(
                json!({"spec": {"replicas": 5, "paused": true, "strategy": {"type": "Recreate"}},
                "metadata": {"name": "api", "labels": {"tier": "web"}}})
            )
        );
    }

    #[test]
    fn an_edit_of_a_field_that_changed_since_is_refused() {
        let of = |replicas: u8| json!({"spec": {"replicas": replicas}});

        assert_eq!(
            rebased(&of(2), &of(3), &of(5)),
            Err("spec.replicas".to_owned())
        );
        assert_eq!(rebased(&of(2), &of(5), &of(5)), Ok(of(5)));
    }

    #[test]
    fn server_fields_are_not_editable() {
        let object = json!({"metadata": {"name": "x", "resourceVersion": "4", "uid": "u",
            "annotations": {LAST_APPLIED: "{}", crate::releases::REVISION: "3", "team": "a"}},
            "status": {"ready": true}});
        assert_eq!(
            editable(&object),
            json!({"metadata": {"name": "x", "annotations": {"team": "a"}}})
        );
    }

    /// An edit that leaves out the server's fields and the annotations an edit never changes
    /// keeps them, also when it adds the first annotation of its own.
    #[test]
    fn an_edit_keeps_what_it_never_changes() {
        let current = json!({"metadata": {"name": "x", "generation": 2, "resourceVersion": "4",
            "annotations": {crate::releases::REVISION: "3"}},
            "spec": {"replicas": 1}, "status": {"ready": true}});
        let edited = json!({"metadata": {"name": "x", "annotations": {"team": "a"}},
            "spec": {"replicas": 1}});
        let mut expected = current.clone();
        expected["metadata"]["annotations"]["team"] = json!("a");
        assert_eq!(patched(&current, &edited), expected);
    }

    /// The generation of an object does not change with its labels, so a label change first
    /// tests the labels as read; an object without a generation is pinned by its
    /// `resourceVersion` and gets no such test.
    #[test]
    fn a_label_change_tests_the_labels_as_read_when_the_generation_pins_the_object() {
        let edited = json!({"metadata": {"name": "x", "labels": {"tier": "web", "team": "b"}}});
        let operations = |current: &Value| -> Vec<Value> {
            edit_operations(current, &edited)
                .into_iter()
                .flatten()
                .collect()
        };
        let labels = json!({"tier": "web", "team": "a"});
        let versioned = json!({"metadata": {"name": "x", "generation": 1, "labels": labels}});
        assert_eq!(
            operations(&versioned),
            [
                test("/metadata/labels", labels.clone()),
                json!({"op": "replace", "path": "/metadata/labels/team", "value": "b"}),
            ]
        );
        let unversioned =
            json!({"metadata": {"name": "x", "resourceVersion": "4", "labels": labels}});
        assert_eq!(
            operations(&unversioned),
            [json!({"op": "replace", "path": "/metadata/labels/team", "value": "b"})]
        );
    }
}
