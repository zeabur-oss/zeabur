//! Field paths in `managedFields` [k8s-ssa-fields].
//!
//! Each entry names a manager and, in `fieldsV1`, a trie of the fields it owns: `f:<name>` is a
//! field, `k:<json>` the entry of a keyed list whose key fields equal that JSON object,
//! `v:<json>` the entry of a set equal to that value, `i:<n>` an entry by position, and `.` the
//! node itself [smd-fieldpath]. [`Fields`] is the one reader of that trie.
//!
//! [k8s-ssa-fields]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
//! [smd-fieldpath]: https://github.com/kubernetes-sigs/structured-merge-diff/blob/master/fieldpath/serialize-pe.go

use std::collections::BTreeMap;
use std::fmt;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ManagedFieldsEntry;
use serde::Deserialize;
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

    /// Edge: a `k:` token holds free-form JSON, which [`Fields`] checked when it read it.
    fn matches(&self, token: &str) -> bool {
        match self {
            Self::Field(name) => token.strip_prefix("f:") == Some(name.as_str()),
            Self::Key(key) => token
                .strip_prefix("k:")
                .and_then(|json| serde_json::from_str::<KeyJson>(json).ok())
                .is_some_and(|parsed| &parsed == key),
        }
    }
}

/// A `fieldsV1` trie that does not read: not a trie, or a token in it that does not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldsError {
    /// The token, or why the trie does not read.
    pub token: String,
}

impl fmt::Display for FieldsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a managedFields trie does not read at {}", self.token)
    }
}

impl std::error::Error for FieldsError {}

/// A `fieldsV1` trie whose every token parses: each token leads to the fields under it, and a
/// leaf is `{}`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fields(BTreeMap<String, Self>);

impl Fields {
    /// The trie of `entry`; empty when it has none.
    ///
    /// # Errors
    ///
    /// When it is not a trie, or a token in it does not parse.
    pub fn of(entry: &ManagedFieldsEntry) -> Result<Self, FieldsError> {
        entry
            .fields_v1
            .as_ref()
            .map_or_else(|| Ok(Self::default()), |f| Self::read(&f.0))
    }

    /// `fields` as a trie.
    ///
    /// Edge: `fields` is a `fieldsV1` value, which Kubernetes defines as free-form JSON.
    ///
    /// # Errors
    ///
    /// When it is not a trie, or a token in it does not parse.
    #[expect(
        clippy::disallowed_types,
        reason = "`fields` is a `fieldsV1` value, which Kubernetes defines as free-form JSON"
    )]
    pub fn read(fields: &Value) -> Result<Self, FieldsError> {
        #[derive(Deserialize)]
        struct Raw(BTreeMap<String, Self>);
        fn checked(raw: Raw) -> Result<Fields, FieldsError> {
            let mut out = BTreeMap::new();
            for (token, child) in raw.0 {
                if !parses(&token) {
                    return Err(FieldsError { token });
                }
                out.insert(token, checked(child)?);
            }
            Ok(Fields(out))
        }
        let raw = Raw::deserialize(fields).map_err(|e| FieldsError {
            token: e.to_string(),
        })?;
        checked(raw)
    }

    /// Whether the trie contains `path`.
    #[must_use]
    pub fn reaches(&self, path: &[Step]) -> bool {
        let Some((step, rest)) = path.split_first() else {
            return true;
        };
        self.0
            .iter()
            .any(|(token, child)| step.matches(token) && child.reaches(rest))
    }

    /// The node at `step`.
    #[must_use]
    pub fn get(&self, step: &Step) -> Option<&Self> {
        self.0
            .iter()
            .find_map(|(token, child)| step.matches(token).then_some(child))
    }

    /// The node at `token`, as the trie writes it.
    #[must_use]
    pub fn child(&self, token: &str) -> Option<&Self> {
        self.0.get(token)
    }

    /// Each token under this node, with the node it leads to.
    pub fn children(&self) -> impl Iterator<Item = (&str, &Self)> {
        self.0.iter().map(|(token, child)| (token.as_str(), child))
    }

    /// The names of the fields (`f:`) under this node.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().filter_map(|token| token.strip_prefix("f:"))
    }

    /// Whether nothing is under this node: a field owned whole.
    #[must_use]
    pub fn is_leaf(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds the fields of `other`.
    pub fn merge(&mut self, other: Self) {
        for (token, child) in other.0 {
            self.0.entry(token).or_default().merge(child);
        }
    }
}

/// Whether the manager of `entry` may own `path`: its fields reach it, or do not read, so it may.
#[must_use]
pub fn may_own(entry: &ManagedFieldsEntry, path: &[Step]) -> bool {
    Fields::of(entry).map_or(true, |fields| fields.reaches(path))
}

/// Whether `token` is a token of a `fieldsV1` trie [smd-fieldpath].
///
/// [smd-fieldpath]: https://github.com/kubernetes-sigs/structured-merge-diff/blob/master/fieldpath/serialize-pe.go
fn parses(token: &str) -> bool {
    if token == "." {
        return true;
    }
    match token.split_once(':') {
        Some(("f", _)) => true,
        Some(("k", json)) => serde_json::from_str::<KeyJson>(json).is_ok_and(|k| k.is_object()),
        Some(("v", json)) => serde_json::from_str::<KeyJson>(json).is_ok(),
        Some(("i", index)) => index.parse::<usize>().is_ok(),
        _ => false,
    }
}

/// `at` and then `token`, dotted: `spec.template`, `containers[name=web]`.
#[must_use]
pub fn shown(at: &str, token: &str) -> String {
    let step = match token.split_once(':') {
        Some(("f", name)) if at.is_empty() => return name.to_owned(),
        Some(("f", name)) => return format!("{at}.{name}"),
        Some(("k", key)) => serde_json::from_str::<BTreeMap<String, KeyJson>>(key).map_or_else(
            |_| key.to_owned(),
            |fields| {
                fields
                    .iter()
                    .map(|(name, value)| {
                        let value = value
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_owned);
                        format!("{name}={value}")
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            },
        ),
        Some(("v" | "i", value)) => value.to_owned(),
        _ => return at.to_owned(),
    };
    format!("{at}[{step}]")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_key_of_several_fields_matches_whatever_their_order() {
        let fields = Fields::read(
            &json!({"f:ports": {"k:{\"protocol\":\"TCP\",\"containerPort\":80}": {}}}),
        )
        .unwrap();
        let port = Step::Key(json!({"containerPort": 80, "protocol": "TCP"}));
        assert!(fields.reaches(&[Step::field("ports"), port]));
    }

    #[test]
    fn a_token_that_does_not_parse_is_an_error_not_a_miss() {
        for token in ["k:{\"name\":", "k:[1]", "i:first", "v:{", "x:y", ""] {
            let error = Fields::read(&json!({"f:spec": {(token): {}}})).unwrap_err();
            assert_eq!(error.token, token);
        }
        assert!(Fields::read(&json!({"f:spec": ["f:replicas"]})).is_err());
        let fields = Fields::read(&json!({"f:spec": {
            ".": {}, "v:\"a\"": {}, "i:0": {}, "k:{\"name\":\"web\"}": {"f:image": {}}
        }}))
        .unwrap();
        assert!(fields.reaches(&[
            Step::field("spec"),
            Step::named("web"),
            Step::field("image")
        ]));
    }
}
