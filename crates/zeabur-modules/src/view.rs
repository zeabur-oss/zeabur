//! Tolerant views of third-party custom resources.
//!
//! A view is a small `serde` struct of the fields Zeabur reads from an object another operator
//! owns. The cluster may run another version of that operator than the one Zeabur was written
//! against, so a view allows unknown fields, reads enums as strings and makes every field
//! optional. A field of an unexpected shape is [`zeabur_model::Field::Unread`]: only the conclusion
//! that needs it is unknown, and the rest of the object still reads.

use serde::de::DeserializeOwned;
use zeabur_kube::DynamicObject;
use zeabur_model::ViewGap;

use crate::NotReadable;

/// `object`'s fields as the view `V`.
///
/// # Errors
///
/// When the object is not the shape the view expects at all, such as a `spec` that is not a map.
/// The error names the object and the operator `version`.
pub(crate) fn read<V: DeserializeOwned>(
    object: &DynamicObject,
    version: &str,
) -> Result<V, NotReadable> {
    serde_json::from_value(object.data.clone()).map_err(|e| NotReadable {
        kind: object
            .types
            .as_ref()
            .map_or_else(String::new, |t| t.kind.clone()),
        name: object.metadata.name.clone().unwrap_or_default(),
        error: format!("{e} ({version})"),
    })
}

/// `gaps` without repeats, in order.
pub(crate) fn unique(gaps: &[ViewGap]) -> Vec<ViewGap> {
    let mut out: Vec<ViewGap> = Vec::new();
    for gap in gaps {
        if !out.contains(gap) {
            out.push(gap.clone());
        }
    }
    out
}

/// `object`'s fields as the view `V`, or the one gap at the root path that says the view fails
/// as a whole.
pub(crate) fn read_or_gap<V: DeserializeOwned>(
    object: &DynamicObject,
    version: &str,
) -> Result<V, ViewGap> {
    serde_json::from_value(object.data.clone()).map_err(|e| {
        ViewGap::unread("", version, &e).of(object.metadata.name.as_deref().unwrap_or_default())
    })
}
