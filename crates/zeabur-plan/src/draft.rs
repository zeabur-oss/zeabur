//! A draft: the changes a form or a button asks the person to plan, and what the server tells
//! besides them. Nothing is written until the person plans and applies the changes.

use serde::{Deserialize, Serialize};

use crate::change::Change;

/// Changes to plan, with notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Draft {
    /// The changes, as `POST /api/v1/projects/{project}/plan` takes them; empty when there is
    /// nothing to change.
    pub changes: Vec<Change>,
    /// What the changes do not say themselves.
    pub notes: Vec<DraftNote>,
}

impl Draft {
    /// A draft of `changes` without notes.
    #[must_use]
    pub const fn of(changes: Vec<Change>) -> Self {
        Self {
            changes,
            notes: Vec::new(),
        }
    }
}

/// A note of a draft. An open set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DraftNote {
    /// The address other services reach a new Service at.
    #[serde(rename_all = "camelCase")]
    PrivateAddress {
        /// `<service>.<namespace>.svc:<port>`.
        address: String,
    },
    /// The other ports the containers declare, which the new Service also has.
    #[serde(rename_all = "camelCase")]
    OtherPorts {
        /// Each port, as `8080` or `53/UDP`.
        ports: Vec<String>,
    },
}
