//! Field paths in `managedFields` [k8s-ssa-fields].
//!
//! Each entry names a manager and, in `fieldsV1`, a trie of the fields it owns: `f:<name>` is a
//! field, `k:<json>` the entry of a keyed list whose key fields equal that JSON object,
//! `v:<json>` the entry of a set equal to that value, `i:<n>` an entry by position, and `.` the
//! node itself.
//!
//! [k8s-ssa-fields]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management

#[expect(
    clippy::disallowed_types,
    reason = "the graph reads objects of any kind as on the wire"
)]
use serde_json::Value;

#[expect(
    clippy::disallowed_types,
    reason = "the JSON object the free-form `fieldsV1` key holds"
)]
type KeyJson = Value;

/// One step of a field path, in `managedFields` terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A field (`f:<name>`).
    Field(String),
    /// The entry of a keyed list whose fields equal these (`k:{…}`).
    ///
    /// Edge: the JSON object the free-form `fieldsV1` key holds.
    Key(KeyJson),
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

    /// Edge: a `k:` token holds free-form JSON.
    #[expect(clippy::disallowed_types, reason = "a `k:` token holds free-form JSON")]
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

/// Whether the trie `fields` contains `path`.
///
/// Edge: `fields` is a `fieldsV1` value, which Kubernetes defines as free-form JSON.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "`fields` is a `fieldsV1` value, which Kubernetes defines as free-form JSON"
)]
pub fn reaches(fields: &Value, path: &[Step]) -> bool {
    let Some((step, rest)) = path.split_first() else {
        return true;
    };
    fields.as_object().is_some_and(|map| {
        map.iter()
            .any(|(token, child)| step.matches(token) && reaches(child, rest))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_key_of_several_fields_matches_whatever_their_order() {
        let fields = json!({"f:ports": {"k:{\"protocol\":\"TCP\",\"containerPort\":80}": {}}});
        let port = Step::Key(json!({"containerPort": 80, "protocol": "TCP"}));
        assert!(reaches(&fields, &[Step::field("ports"), port]));
    }
}
