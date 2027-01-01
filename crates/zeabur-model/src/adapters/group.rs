//! Which group a workload is listed in.

use std::collections::BTreeMap;

use crate::adapters::label;
use crate::kernel::names::LABEL_GROUP;

/// The Kubernetes recommended label that names the application a workload is part of.
/// <https://kubernetes.io/docs/concepts/overview/working-with-objects/common-labels/>
pub const PART_OF_LABEL: &str = "app.kubernetes.io/part-of";

/// The group [`LABEL_GROUP`] names; else the application `part-of` names.
/// An empty group label puts the workload in no group, even with `part-of`.
#[must_use]
pub fn group_with(labels: Option<&BTreeMap<String, String>>) -> Option<&str> {
    labels
        .and_then(|labels| labels.get(LABEL_GROUP))
        .map_or_else(
            || label(labels, PART_OF_LABEL),
            |group| Some(group.as_str()).filter(|group| !group.is_empty()),
        )
}
