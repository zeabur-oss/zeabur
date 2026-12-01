//! The fields of a tolerant view of another operator's object, and the gaps they leave.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

/// A field of an operator's object that Zeabur could not use, so the conclusion that needs it is
/// not known. The page words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "openapi", schema(as = ViewGap))]
pub struct ViewGap {
    /// The object it is a field of, when it is not the database itself (an `ObjectStore`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// The field's path in the operator's CRD, such as `spec.instances`.
    pub path: String,
    /// The operator release the path is of, such as `CloudNativePG v1.30.1`.
    pub version: String,
    /// Why it could not be used.
    pub reason: ViewGapReason,
}

/// Why a field could not be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", tag = "type")]
#[cfg_attr(feature = "openapi", schema(as = ViewGapReason))]
pub enum ViewGapReason {
    /// The conclusion needs it, and the object does not set it.
    Unset,
    /// It is set to a value of another shape than the operator's release defines.
    Unread {
        /// What the reader said.
        error: String,
    },
}

impl ViewGap {
    /// A field that is not set.
    #[must_use]
    pub fn unset(path: &str, version: &str) -> Self {
        Self::new(path, version, ViewGapReason::Unset)
    }

    /// A field set to a value that does not read, because of `error`.
    #[must_use]
    pub fn unread(path: &str, version: &str, error: &impl ToString) -> Self {
        Self::new(
            path,
            version,
            ViewGapReason::Unread {
                error: error.to_string(),
            },
        )
    }

    fn new(path: &str, version: &str, reason: ViewGapReason) -> Self {
        Self {
            object: None,
            path: path.to_owned(),
            version: version.to_owned(),
            reason,
        }
    }

    /// The same gap, of the field of the object `name`.
    #[must_use]
    pub fn of(self, name: &str) -> Self {
        Self {
            object: Some(name.to_owned()),
            ..self
        }
    }
}

impl std::fmt::Display for ViewGap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(object) = &self.object {
            write!(f, "{object} ")?;
        }
        write!(f, "{} ({}): ", self.path, self.version)?;
        match &self.reason {
            ViewGapReason::Unset => f.write_str("is not set"),
            ViewGapReason::Unread { error } => f.write_str(error),
        }
    }
}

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
    /// gets why, naming `path` in the upstream CRD and the operator's `version`.
    pub fn get(&self, path: &str, version: &str, gaps: &mut Vec<ViewGap>) -> Option<&T> {
        match self {
            Self::Read(value) => Some(value),
            Self::Absent => None,
            Self::Unread(error) => {
                gaps.push(ViewGap::unread(path, version, error));
                None
            }
        }
    }

    /// Like [`Field::get`], and a field that is not set is a gap too: the conclusion needs it.
    pub fn need(&self, path: &str, version: &str, gaps: &mut Vec<ViewGap>) -> Option<&T> {
        let value = self.get(path, version, gaps);
        if matches!(self, Self::Absent) {
            gaps.push(ViewGap::unset(path, version));
        }
        value
    }

    /// The value when it is read, taken out of the field; a field set and not read adds a gap.
    pub fn read(self, path: &str, version: &str, gaps: &mut Vec<ViewGap>) -> Option<T> {
        match self {
            Self::Read(value) => Some(value),
            Self::Absent => None,
            Self::Unread(error) => {
                gaps.push(ViewGap::unread(path, version, &error));
                None
            }
        }
    }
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
        assert_eq!(gaps, Vec::<ViewGap>::new());
        assert_eq!(
            view(serde_json::json!({"count": "3"}))
                .count
                .get("spec.count", "Op v1", &mut gaps),
            None
        );
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].path, "spec.count");
        assert_eq!(gaps[0].version, "Op v1");
        assert!(matches!(gaps[0].reason, ViewGapReason::Unread { .. }));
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
        assert_eq!(gaps, [ViewGap::unset("spec.count", "Op v1")]);
    }

    #[test]
    fn a_field_taken_out_that_does_not_read_is_a_gap_at_its_path() {
        let mut gaps = Vec::new();
        let field = view(serde_json::json!({"count": "x"})).count;
        assert_eq!(field.read("spec.count", "Op v1", &mut gaps), None);
        assert_eq!(gaps[0].path, "spec.count");
        assert!(matches!(gaps[0].reason, ViewGapReason::Unread { .. }));
    }
}
