//! The fields Zeabur reads of system-upgrade-controller's `upgrade.cattle.io/v1` `Plan`, as of
//! v0.21.1 (`pkg/apis/upgrade.cattle.io/v1/types.go` of
//! <https://github.com/rancher/system-upgrade-controller/tree/v0.21.1>).
//!
//! A newer release may add fields, which the view ignores; a field of another shape is a gap (see
//! [`zeabur_model::ViewGap`]).

use serde::Deserialize;
use zeabur_model::Field;

/// `Plan`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Plan {
    pub spec: Option<Spec>,
    pub status: Option<Status>,
}

/// `Plan.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Spec {
    /// `spec.channel`.
    pub channel: Field<String>,
    /// `spec.version`.
    pub version: Field<String>,
}

/// `Plan.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Status {
    /// `status.latestVersion`.
    pub latest_version: Field<String>,
    /// `status.applying`.
    pub applying: Field<Vec<String>>,
}
