//! The gaps a read of another operator's object leaves: a part that is not set or does not read.

use serde::{Deserialize, Serialize};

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
    /// The `apiVersion` the path is of, such as `postgresql.cnpg.io/v1`.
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
