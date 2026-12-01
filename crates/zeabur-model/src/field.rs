//! A field of a tolerant view of a third-party object.
//!
//! A view is a small `serde` struct of the fields Zeabur reads from an object another tool owns.
//! The cluster may run another version of that tool than the one Zeabur was written against, so a
//! view allows unknown fields, reads enums as strings and makes every field optional. A field of an
//! unexpected shape is [`Field::Unread`]: only the conclusion that needs it is unknown, and the
//! rest of the object still reads.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

/// A field of a view: not set, read, or set to a value of another shape than the view expects.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Field<T> {
    /// Missing or `null`.
    #[default]
    Absent,
    /// Read as `T`.
    Read(T),
    /// Set, but not as `T`; why, in serde's words.
    Unread(String),
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Field<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(
            Option::<serde_json::Value>::deserialize(deserializer)?.map_or(Self::Absent, |value| {
                serde_json::from_value(value)
                    .map_or_else(|error| Self::Unread(error.to_string()), Self::Read)
            }),
        )
    }
}

impl<T> Field<T> {
    /// The value when it is set and read, without recording a gap: for a value only shown.
    pub const fn value(&self) -> Option<&T> {
        match self {
            Self::Read(value) => Some(value),
            Self::Absent | Self::Unread(_) => None,
        }
    }

    /// The value, when it is set and read. A field that is set and not read is a gap: `gaps`
    /// gets why, naming `path` in the upstream CRD and the tool's `version`.
    pub fn get(&self, path: &str, version: &str, gaps: &mut Vec<String>) -> Option<&T> {
        match self {
            Self::Read(value) => Some(value),
            Self::Absent => None,
            Self::Unread(error) => {
                gaps.push(format!("{path} ({version}): {error}"));
                None
            }
        }
    }

    /// Like [`Field::get`], and a field that is not set is a gap too: the conclusion needs it.
    pub fn need(&self, path: &str, version: &str, gaps: &mut Vec<String>) -> Option<&T> {
        let value = self.get(path, version, gaps);
        if matches!(self, Self::Absent) {
            gaps.push(format!("{path} ({version}): is not set"));
        }
        value
    }

    /// The value when it is read; a field set and not read adds an [`Unread`] naming `path`.
    pub fn read(self, path: &str, unread: &mut Vec<Unread>) -> Option<T> {
        match self {
            Self::Read(value) => Some(value),
            Self::Absent => None,
            Self::Unread(reason) => {
                unread.push(Unread {
                    path: path.to_owned(),
                    reason,
                });
                None
            }
        }
    }
}

/// A field of an object that is set and does not read: where, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Unread {
    /// The path of the field in the object (`spec.hostnames`).
    pub path: String,
    /// What is wrong with it, in serde's words.
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default, Deserialize)]
    struct View {
        #[serde(default)]
        count: Field<i64>,
    }

    fn view(value: serde_json::Value) -> View {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_field_is_absent_read_or_unread_and_only_an_unread_one_is_a_gap() {
        let mut gaps = Vec::new();
        assert_eq!(
            view(serde_json::json!({}))
                .count
                .get("spec.count", "Op v1", &mut gaps),
            None
        );
        assert_eq!(
            view(serde_json::json!({"count": 3}))
                .count
                .get("spec.count", "Op v1", &mut gaps),
            Some(&3)
        );
        assert_eq!(gaps, Vec::<String>::new());
        assert_eq!(
            view(serde_json::json!({"count": "3"}))
                .count
                .get("spec.count", "Op v1", &mut gaps),
            None
        );
        assert!(
            gaps[0].starts_with("spec.count (Op v1): invalid type"),
            "{gaps:?}"
        );
    }

    #[test]
    fn a_needed_field_that_is_not_set_is_a_gap() {
        let mut gaps = Vec::new();
        assert_eq!(
            view(serde_json::json!({}))
                .count
                .need("spec.count", "Op v1", &mut gaps),
            None
        );
        assert_eq!(gaps, ["spec.count (Op v1): is not set"]);
    }

    #[test]
    fn a_field_that_does_not_read_is_named_by_its_path() {
        let mut unread = Vec::new();
        let field = view(serde_json::json!({"count": "x"})).count;
        assert_eq!(field.read("spec.count", &mut unread), None);
        assert_eq!(unread[0].path, "spec.count");
    }
}
