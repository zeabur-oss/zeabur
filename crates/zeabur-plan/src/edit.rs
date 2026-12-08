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

use crate::fields::Step;
use crate::json::{apply_patch, list_key, test};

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

/// One change of the patch, and the field it touches in `managedFields` terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditOperation {
    /// The change, after a `test` of the metadata field it is the first to change.
    pub operations: Vec<PatchOperation>,
    /// The field, for ownership.
    pub field: Vec<Step>,
    /// The field, dotted, for a person.
    pub shown: String,
}

/// The operations that turn `current`, the object as read, into `edited`, the object as the
/// person wrote it.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn edit_operations(current: &Value, edited: &Value) -> Vec<EditOperation> {
    let wanted = kept(current, edited);
    let Ok(Value::Array(diff)) = serde_json::to_value(json_patch::diff(current, &wanted)) else {
        return Vec::new();
    };
    let generation = current
        .pointer("/metadata/generation")
        .is_some_and(Value::is_number);
    let mut tested = BTreeSet::new();
    let mut state = current.clone();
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
        let at = located(&state, &path, operation.get("value"));
        if let Ok(next) = apply_patch(&state, std::slice::from_ref(&operation)) {
            state = next;
        }
        operations.push(operation);
        out.push(at.change(operations));
    }
    out
}

/// The metadata field `path` is in, as a pointer: `/metadata/labels` for
/// `/metadata/labels/app`.
fn metadata_field(path: &str) -> Option<String> {
    let field = path.strip_prefix("/metadata/")?.split('/').next()?;
    Some(format!("/metadata/{field}"))
}

#[derive(Debug, Clone, Default)]
struct Location {
    steps: Vec<Step>,
    shown: String,
}

impl Location {
    fn field(&self, name: &str) -> Self {
        Self {
            steps: [self.steps.clone(), vec![Step::field(name)]].concat(),
            shown: if self.shown.is_empty() {
                name.to_owned()
            } else {
                format!("{}.{name}", self.shown)
            },
        }
    }

    /// The entry of this keyed list whose `key` field is `id`.
    ///
    /// `managedFields` names an entry by every key field of its list, a container port by its
    /// number and its protocol, which defaults to `TCP` [k8s-core-types]; the number alone would
    /// match no owner.
    ///
    /// [k8s-core-types]: https://github.com/kubernetes/api/blob/master/core/v1/types.go
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn entry(&self, key: &str, id: &Value, item: &Value) -> Self {
        let mut map = Map::new();
        map.insert(key.to_owned(), id.clone());
        if key == "containerPort" {
            let protocol = item
                .get("protocol")
                .cloned()
                .unwrap_or_else(|| Value::from("TCP"));
            map.insert("protocol".to_owned(), protocol);
        }
        let shown_id = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
        Self {
            steps: [self.steps.clone(), vec![Step::Key(Value::Object(map))]].concat(),
            shown: format!("{}[{key}={shown_id}]", self.shown),
        }
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn change(&self, operations: Vec<Value>) -> EditOperation {
        EditOperation {
            operations,
            field: self.steps.clone(),
            shown: self.shown.clone(),
        }
    }
}

/// The field `pointer` names in `document`: an entry of a keyed list ([`list_key`]) by its key,
/// another list whole. `added` is the value an `add` puts at `pointer`.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn located(document: &Value, pointer: &str, added: Option<&Value>) -> Location {
    let tokens: Vec<String> = pointer
        .split('/')
        .skip(1)
        .map(|t| t.replace("~1", "/").replace("~0", "~"))
        .collect();
    let mut at = Location::default();
    let mut node = Some(document);
    let mut field: Option<&str> = None;
    for (i, token) in tokens.iter().enumerate() {
        if let Some(Value::Array(items)) = node {
            let Some(key) = field.and_then(list_key) else {
                return at;
            };
            let last = i + 1 == tokens.len();
            let item = token
                .parse::<usize>()
                .ok()
                .and_then(|index| items.get(index))
                .or(if last { added } else { None });
            let Some((item, id)) = item.and_then(|item| Some((item, item.get(key)?))) else {
                return at;
            };
            at = at.entry(key, id, item);
            // A change of the key replaces the entry, with every field another manager owns.
            if let Some([next]) = tokens.get(i + 1..)
                && (next == key || (key == "containerPort" && next == "protocol"))
            {
                return at;
            }
            node = Some(item);
            field = None;
        } else {
            at = at.field(token);
            node = node.and_then(|n| n.get(token));
            field = Some(token);
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn patched(current: &Value, edited: &Value) -> Value {
        let operations: Vec<Value> = edit_operations(current, edited)
            .into_iter()
            .flat_map(|o| o.operations)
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
                for (container, action) in containers.iter_mut().zip(&touch) {
                    match action {
                        1 => container["image"] = json!("edited:1"),
                        2 => container["env"] = json!([{"name": "E", "value": "edited"}]),
                        _ => untouched.push(container["name"].as_str().unwrap_or_default().to_owned()),
                    }
                }
            }
            let fields: Vec<String> = edit_operations(&current, &edited)
                .into_iter()
                .map(|o| o.shown)
                .collect();
            prop_assert!(!fields.iter().any(|f| f == "spec.template.spec.containers"), "replaced whole: {:?}", fields);
            for name in untouched {
                let shown = format!("spec.template.spec.containers[name={name}]");
                prop_assert!(!fields.iter().any(|f| f.starts_with(&shown)), "{} in {:?}", shown, fields);
            }
        }
    }

    #[test]
    fn a_port_is_named_by_its_number_and_protocol_as_managed_fields_name_it() {
        let current = json!({"ports": [{"containerPort": 80, "name": "web"},
                                       {"containerPort": 53, "protocol": "UDP"}]});
        let edited = json!({"ports": [{"containerPort": 80, "name": "http"},
                                      {"containerPort": 53, "protocol": "UDP", "name": "dns"}]});
        let fields: Vec<Vec<Step>> = edit_operations(&current, &edited)
            .into_iter()
            .map(|o| o.field)
            .collect();
        let port = |key: Value| vec![Step::field("ports"), Step::Key(key), Step::field("name")];
        assert_eq!(
            fields,
            [
                port(json!({"containerPort": 80, "protocol": "TCP"})),
                port(json!({"containerPort": 53, "protocol": "UDP"})),
            ]
        );
    }

    #[test]
    fn a_renamed_container_is_a_change_of_the_whole_entry() {
        let current = json!({"containers": [{"name": "app", "image": "web:1"}]});
        let edited = json!({"containers": [{"name": "api", "image": "web:1"}]});
        let fields: Vec<Vec<Step>> = edit_operations(&current, &edited)
            .into_iter()
            .map(|o| o.field)
            .collect();
        assert_eq!(
            fields,
            [vec![
                Step::field("containers"),
                Step::Key(json!({"name": "app"}))
            ]]
        );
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
                .flat_map(|o| o.operations)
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
