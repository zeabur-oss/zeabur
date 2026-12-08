//! What a plan reads before it edits a Secret: the values of one edited as YAML, read as the
//! person, and whether the Secrets could be listed.

use std::collections::BTreeMap;

use zeabur_core::problem::Status;
use zeabur_kube::{Cluster, ClusterError};
use zeabur_plan::{Change, DataKind, PlanRequest};

use crate::error::{ApiError, get_read, list_read, read_problem};

/// The values of the Secrets `request` edits as YAML. A key edit reads none: it adds the keys
/// set as `stringData`, and the plan shows the dry run's answer.
///
/// # Errors
///
/// When the person may not read one: the plan compares a YAML edit with the Secret as read. When
/// the Secrets of `project` are in `unreadable` and `request` changes keys of one or copies keys
/// into one: the plan cannot tell whether it exists or is a copy.
pub(super) async fn secret_values(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    unreadable: &[Status],
) -> Result<BTreeMap<String, BTreeMap<String, Vec<u8>>>, ApiError> {
    let changes_keys = request.changes.iter().any(|c| {
        matches!(
            c,
            Change::Data {
                kind: DataKind::Secret,
                ..
            } | Change::CopyS3Keys(_)
        )
    });
    if changes_keys && let Some(refused) = unreadable.iter().find(|u| u.resource() == "secrets") {
        return Err(read_problem(
            ClusterError::Status(refused.clone()),
            &format!("the Secrets in {project}"),
            list_read("", "secrets", Some(project)),
        ));
    }
    let mut secret_values = BTreeMap::new();
    for change in &request.changes {
        if let Change::Edit { resource, name, .. } = change
            && resource.group.is_empty()
            && resource.resource == "secrets"
            && !secret_values.contains_key(name)
        {
            match cluster.reveal_secret(project, name).await {
                Ok(values) => {
                    secret_values.insert(name.clone(), values);
                }
                Err(error) if error.is_not_found() => {}
                Err(other) => {
                    return Err(read_problem(
                        other,
                        &format!("Secret {name}"),
                        get_read("", "secrets", Some(project), name),
                    ));
                }
            }
        }
    }
    Ok(secret_values)
}
