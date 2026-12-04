//! Which group a workload is listed in.

use std::collections::BTreeMap;

use crate::adapters::{Conventions, label};

/// The group the group label of `conventions` names, if it is set.
#[must_use]
pub fn explicit_group_with<'a>(
    labels: Option<&'a BTreeMap<String, String>>,
    conventions: &Conventions,
) -> Option<&'a str> {
    label(labels, &conventions.group_label)
}
