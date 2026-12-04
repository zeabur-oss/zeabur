//! Which group a workload is listed in.

use std::collections::BTreeMap;

use crate::adapters::{Conventions, label};

/// The Kubernetes recommended label that names the application a workload is part of.
/// <https://kubernetes.io/docs/concepts/overview/working-with-objects/common-labels/>
pub const PART_OF_LABEL: &str = "app.kubernetes.io/part-of";

/// The group the group label of `conventions` names; else the application `part-of` names.
/// An empty group label puts the workload in no group, even with `part-of`.
#[must_use]
pub fn group_with<'a>(
    labels: Option<&'a BTreeMap<String, String>>,
    conventions: &Conventions,
) -> Option<&'a str> {
    labels
        .and_then(|labels| labels.get(conventions.group_label.as_ref()))
        .map_or_else(
            || label(labels, PART_OF_LABEL),
            |group| Some(group.as_str()).filter(|group| !group.is_empty()),
        )
}
