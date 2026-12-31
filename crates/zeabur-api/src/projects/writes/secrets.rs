//! Secret reads for YAML edits, new keys and copies between Secrets.

use std::collections::BTreeMap;

use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::{Cluster, ClusterError};
use zeabur_plan::{
    Change, DataEdit, DataKind, FILLED_AT_APPLY, Fill, Plan, PlanError, PlanRequest,
    SECRETS_UNREAD, SecretValues, Target,
};

use super::plan_problem;
use crate::error::{ApiError, get_read, list_read, read_problem};

/// The dry run needs the actual bytes for Secrets with a specific format.
pub(super) fn hide_edits(plan: &mut Plan, request: &PlanRequest) -> Result<(), ApiError> {
    for object in &mut plan.objects {
        if object.target.kind != "Secret" {
            continue;
        }
        let keys = object.write.set_keys();
        let mut edited = BTreeMap::new();
        for (change, item) in request.changes.iter().enumerate() {
            if let Change::Data {
                kind: DataKind::Secret,
                name,
                resource_version,
                changes,
            } = item
                && name == &object.target.name
            {
                for edit in changes {
                    let key = edit.key();
                    if resource_version.is_some() && edit.value().is_some() && keys.contains(key) {
                        edited.insert(key.clone(), change);
                    } else {
                        edited.remove(key);
                    }
                }
            }
        }
        if !edited.is_empty() {
            object
                .write
                .set_string_data(
                    edited
                        .keys()
                        .map(|key| (key.clone(), FILLED_AT_APPLY.to_owned())),
                )
                .ok_or_else(missing_edit)?;
            object.fills.extend(
                edited
                    .into_iter()
                    .map(|(key, change)| Fill::EditedKey { change, key }),
            );
        }
    }
    Ok(())
}

fn missing_edit() -> ApiError {
    Problem::new(Kind::BadRequest, "Couldn't find the edited secret key.").into()
}

pub(super) fn edited_key(
    target: &Target,
    change: Option<&Change>,
    key: &str,
) -> Result<String, ApiError> {
    let Some(Change::Data {
        kind: DataKind::Secret,
        name,
        changes,
        resource_version: Some(_),
    }) = change
    else {
        return Err(missing_edit());
    };
    if target.kind != "Secret"
        || target.api_version != "v1"
        || target.plural != "secrets"
        || &target.name != name
    {
        return Err(missing_edit());
    }
    changes
        .iter()
        .rev()
        .find(|e| e.key() == key)
        .and_then(DataEdit::value)
        .cloned()
        .ok_or_else(missing_edit)
}

/// Why a plan was refused: the refusal to list the Secrets, when the plan needs them.
pub(super) fn refused_plan(error: PlanError, project: &str, unreadable: &[Status]) -> ApiError {
    (error.code == SECRETS_UNREAD)
        .then(|| refused_list(project, unreadable))
        .flatten()
        .unwrap_or_else(|| plan_problem(error))
}

/// The refusal to list the Secrets of `project`, when it is in `unreadable`.
fn refused_list(project: &str, unreadable: &[Status]) -> Option<ApiError> {
    let refused = unreadable.iter().find(|u| u.resource() == "secrets")?;
    Some(read_problem(
        ClusterError::Status(refused.clone()),
        &format!("the Secrets in {project}"),
        list_read("", "secrets", Some(project)),
    ))
}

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
    if changes_keys && let Some(refused) = refused_list(project, unreadable) {
        return Err(refused);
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
            ..
        } = change
            && changes
                .iter()
                .any(|edit| matches!(edit, DataEdit::Add { .. }))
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
