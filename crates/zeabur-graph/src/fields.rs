//! Field ownership from `managedFields` [k8s-ssa-fields].
//!
//! Each entry names a manager and, in `fieldsV1`, a trie of the fields it owns: `f:<name>` is a
//! field, `k:<json>` the entry of a keyed list whose key fields equal that JSON object,
//! `v:<json>` the entry of a set equal to that value, `i:<n>` an entry by position, and `.` the
//! node itself.
//!
//! [k8s-ssa-fields]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management

use serde_json::Value;

/// One step of a field path, in `managedFields` terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A field (`f:<name>`).
    Field(String),
    /// The entry of a keyed list whose fields equal these (`k:{…}`), as the JSON object the
    /// `fieldsV1` key holds: an edge.
    Key(Value),
}

impl Step {
    /// `f:<name>`.
    #[must_use]
    pub fn field(name: &str) -> Self {
        Self::Field(name.to_owned())
    }

    /// `k:{"name": <name>}`.
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self::Key(serde_json::json!({ "name": name }))
    }

    fn matches(&self, token: &str) -> bool {
        match self {
            Self::Field(name) => token.strip_prefix("f:") == Some(name.as_str()),
            Self::Key(key) => token
                .strip_prefix("k:")
                .and_then(|json| serde_json::from_str::<Value>(json).ok())
                .is_some_and(|parsed| &parsed == key),
        }
    }
}

/// The managers that own `path` or anything under it, sorted and without duplicates. `object`
/// is the plan's working object, an edge that stays JSON.
#[must_use]
pub fn owners(object: &Value, path: &[Step]) -> Vec<String> {
    let mut managers: Vec<String> = object
        .pointer("/metadata/managedFields")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| {
            entry
                .get("fieldsV1")
                .is_some_and(|fields| reaches(fields, path))
        })
        .filter_map(|entry| entry.get("manager").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    managers.sort();
    managers.dedup();
    managers
}

/// Whether the trie `fields` contains `path`. `fields` is a `fieldsV1` value, which Kubernetes
/// defines as free-form JSON: an edge.
#[must_use]
pub fn reaches(fields: &Value, path: &[Step]) -> bool {
    let Some((step, rest)) = path.split_first() else {
        return true;
    };
    fields.as_object().is_some_and(|map| {
        map.iter()
            .any(|(token, child)| step.matches(token) && reaches(child, rest))
    })
}

/// The managers that own the field the JSON Pointer `pointer` [rfc6901] names in `object`, or
/// anything under it, sorted and without duplicates.
///
/// A list entry is matched by its key fields (`k:`), its value (`v:`) or its position (`i:`).
/// `added`, the value an RFC 6902 `add` puts at `pointer`, stands for a list entry that `pointer`
/// names by `-` or by a position it inserts at.
///
/// [rfc6901]: https://www.rfc-editor.org/rfc/rfc6901
#[must_use]
pub fn owners_at(object: &Value, pointer: &str, added: Option<&Value>) -> Vec<String> {
    let tokens: Vec<String> = pointer
        .split('/')
        .skip(1)
        .map(|t| t.replace("~1", "/").replace("~0", "~"))
        .collect();
    let mut managers: Vec<String> = object
        .pointer("/metadata/managedFields")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| {
            entry
                .get("fieldsV1")
                .is_some_and(|fields| owns(fields, object, &tokens, added))
        })
        .filter_map(|entry| entry.get("manager").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    managers.sort();
    managers.dedup();
    managers
}

/// Whether the trie `fields` reaches `tokens`, walked down `node` to match list entries.
fn owns(fields: &Value, node: &Value, tokens: &[String], added: Option<&Value>) -> bool {
    let Some((token, rest)) = tokens.split_first() else {
        return true;
    };
    let Some(children) = fields.as_object() else {
        return false;
    };
    if let Value::Array(items) = node {
        let index = token.parse::<usize>().ok();
        let item = match added {
            Some(value) if rest.is_empty() => Some(value),
            _ => index.and_then(|i| items.get(i)),
        };
        let Some(item) = item else {
            return false;
        };
        return children
            .iter()
            .any(|(t, child)| entry_matches(t, item, index) && owns(child, item, rest, added));
    }
    let next = node.get(token).unwrap_or(&Value::Null);
    children
        .get(&format!("f:{token}"))
        .is_some_and(|child| owns(child, next, rest, added))
}

/// Whether the `managedFields` token `token` names the list entry `item` at `index`.
fn entry_matches(token: &str, item: &Value, index: Option<usize>) -> bool {
    let parsed = |json: &str| serde_json::from_str::<Value>(json).ok();
    if let Some(key) = token.strip_prefix("k:").and_then(parsed) {
        return key
            .as_object()
            .is_some_and(|key| key.iter().all(|(k, v)| item.get(k) == Some(v)));
    }
    if let Some(value) = token.strip_prefix("v:").and_then(parsed) {
        return &value == item;
    }
    token
        .strip_prefix("i:")
        .and_then(|i| i.parse::<usize>().ok())
        .is_some_and(|i| Some(i) == index)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn owners_are_found_by_field_and_key() {
        let object = json!({"metadata": {"managedFields": [
            {"manager": "helm", "fieldsV1": {"f:spec": {"f:template": {"f:spec": {"f:containers": {
                "k:{\"name\":\"app\"}": {".": {}, "f:image": {}, "f:env": {"k:{\"name\":\"A\"}": {".": {}}}}}}}}}},
            {"manager": "kubectl", "fieldsV1": {"f:spec": {"f:replicas": {}}}}
        ]}});
        let env_a = [
            Step::field("spec"),
            Step::field("template"),
            Step::field("spec"),
            Step::field("containers"),
            Step::named("app"),
            Step::field("env"),
            Step::named("A"),
        ];
        assert_eq!(owners(&object, &env_a), ["helm"]);
        let mut env_b = env_a.to_vec();
        env_b.pop();
        env_b.push(Step::named("B"));
        assert_eq!(owners(&object, &env_b), Vec::<String>::new());
        assert_eq!(
            owners(&object, &[Step::field("spec"), Step::field("replicas")]),
            ["kubectl"]
        );
    }

    #[test]
    fn a_key_of_several_fields_matches_whatever_their_order() {
        let fields = json!({"f:ports": {"k:{\"protocol\":\"TCP\",\"containerPort\":80}": {}}});
        let port = Step::Key(json!({"containerPort": 80, "protocol": "TCP"}));
        assert!(reaches(&fields, &[Step::field("ports"), port]));
    }
    #[test]
    fn a_pointer_reaches_a_list_entry_by_its_key_fields() {
        let object = json!({
            "metadata": {"managedFields": [
                {"manager": "argocd-controller", "fieldsV1": {"f:spec": {"f:containers": {
                    "k:{\"name\":\"app\"}": {"f:image": {}}}}}}
            ]},
            "spec": {"containers": [{"name": "side", "image": "b"}, {"name": "app", "image": "a"}]}
        });
        assert_eq!(
            owners_at(&object, "/spec/containers/1/image", None),
            ["argocd-controller"]
        );
        assert_eq!(
            owners_at(&object, "/spec/containers/0/image", None),
            Vec::<String>::new()
        );
        let added = json!({"name": "app", "image": "c"});
        assert_eq!(
            owners_at(&object, "/spec/containers/-", Some(&added)),
            ["argocd-controller"]
        );
    }

    #[test]
    fn a_pointer_unescapes_its_tokens() {
        let object = json!({"metadata": {
            "labels": {"app.kubernetes.io/name": "x"},
            "managedFields": [{"manager": "helm", "fieldsV1": {"f:metadata": {"f:labels": {
                "f:app.kubernetes.io/name": {}}}}}]
        }});
        assert_eq!(
            owners_at(&object, "/metadata/labels/app.kubernetes.io~1name", None),
            ["helm"]
        );
    }
}
