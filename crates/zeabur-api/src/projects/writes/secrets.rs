//! Secret reads for YAML edits, new keys and copies between Secrets.

use std::collections::BTreeMap;

use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::{Cluster, ClusterError};
use zeabur_plan::{Change, DataKind, PlanRequest, SecretValues};

use crate::error::{ApiError, get_read, list_read, read_problem};

/// The Secrets edited as YAML or checked for a new key. Ordinary sets and removals need no read.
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
            } | Change::KeepFile { secret: true, .. }
                | Change::CopyS3Keys(_)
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
        let name = if let Change::Edit { resource, name, .. } = change
            && resource.group.is_empty()
            && resource.resource == "secrets"
        {
            name
        } else if let Change::Data {
            kind: DataKind::Secret,
            name,
            changes,
        } = change
            && changes.iter().any(|edit| edit.op == "add")
        {
            name
        } else {
            continue;
        };
        if !secret_values.contains_key(name) {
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

/// The values of the Secret `name`, read as the person.
///
/// # Errors
///
/// When the person may not read the Secret, or it is gone.
pub(super) async fn read_values(
    cluster: &dyn Cluster,
    project: &str,
    name: &str,
) -> Result<BTreeMap<String, Vec<u8>>, ApiError> {
    cluster.reveal_secret(project, name).await.map_err(|e| {
        read_problem(
            e,
            &format!("Secret {name}"),
            get_read("", "secrets", Some(project), name),
        )
    })
}

/// `value`, of `key` of the Secret `name`, as `stringData` holds it.
///
/// # Errors
///
/// `400` for a value that is not text.
pub(super) fn as_text(name: &str, key: &str, value: Vec<u8>) -> Result<String, ApiError> {
    String::from_utf8(value).ok().ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("Key {key} of Secret {name} is not text, so Zeabur does not copy it."),
        ))
    })
}

/// The values `copy` names, read as the person.
///
/// # Errors
///
/// What [`read_values`] and [`as_text`] refuse; `409` when the Secret no longer has a key.
pub(super) async fn copied_values(
    cluster: &dyn Cluster,
    project: &str,
    copy: &SecretValues,
) -> Result<Vec<(String, String)>, ApiError> {
    let name = &copy.secret;
    let mut found = read_values(cluster, project, name).await?;
    copy.keys
        .iter()
        .map(|key| {
            let value = found.remove(key).ok_or_else(|| {
                ApiError::from(Problem::new(
                    Kind::Conflict,
                    format!("Secret {name} has no key {key} any more. Plan again to see its keys."),
                ))
            })?;
            Ok((key.clone(), as_text(name, key, value)?))
        })
        .collect()
}
