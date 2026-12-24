//! The deployment tools whose objects Zeabur does not edit.
//!
//! One type for every layer: the adapters detect a tool, the model shows it, and a refused
//! write names it in its problem.

use serde::{Deserialize, Serialize};

/// A deployment tool that would revert a direct edit on its next sync or upgrade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Tool {
    /// Helm.
    Helm,
    /// Argo CD.
    #[serde(rename = "Argo CD")]
    ArgoCd,
    /// Flux.
    Flux,
}

impl Tool {
    /// Its display name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Helm => "Helm",
            Self::ArgoCd => "Argo CD",
            Self::Flux => "Flux",
        }
    }
}
