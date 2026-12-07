//! What deleting a root takes besides what it owns: the objects Zeabur made for it.
//!
//! - **Made for it.** Zeabur labels what it creates for a database `zeabur.com/database: <name>`:
//!   its passwords, backup settings, backup schedules and the Job that makes its app user.
//! - **Not in this list.** An object with an owner reference goes with its owner through the
//!   garbage collector, and the deletion lists it already.
//! - **Used by nothing else.** A Secret that another database, or what Zeabur made for one, names
//!   stays, with the reason.
//! - **Not listed.** The resources that could not be listed are named in a warning, with the label
//!   that finds what they hold.

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
use serde_json::Value;

use crate::change::{KeptReason, ObjectName, Warning};
use crate::checks::ResourceRef;
use crate::json::meta_of;
use crate::plan::Fetched;

/// The label Zeabur puts on what it creates for a database.
pub const DATABASE_LABEL: &str = "zeabur.com/database";

/// What the API read to delete a root with what Zeabur made for it.
#[derive(Debug, Clone, Default)]
pub struct MadeReads {
    /// The objects labelled [`DATABASE_LABEL`], of the kinds Zeabur makes for a database.
    pub objects: Vec<Fetched>,
    /// The project's database objects.
    pub databases: Vec<Fetched>,
    /// The resources that could not be listed.
    pub unlisted: Vec<ResourceRef>,
}

/// What deleting root `name`, a `resource`, deletes besides what it owns, and what stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Made {
    /// The objects to delete, in the order read.
    pub deleted: Vec<(ResourceRef, String)>,
    /// A warning for each object that stays, and for the resources not listed.
    pub warnings: Vec<Warning>,
}

/// The database `object` was made for: its [`DATABASE_LABEL`].
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn database_of(object: &Value) -> Option<String> {
    meta_of(object)
        .labels
        .and_then(|l| l.get(DATABASE_LABEL).cloned())
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn kind_of(object: &Value) -> &str {
    object
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn owned(object: &Value) -> bool {
    meta_of(object)
        .owner_references
        .is_some_and(|owners| !owners.is_empty())
}

/// Whether `value` holds the string `name` anywhere: a reference to a Secret sits at a
/// different field in each operator's kinds.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn mentions(value: &Value, name: &str) -> bool {
    match value {
        Value::String(text) => text == name,
        Value::Array(items) => items.iter().any(|v| mentions(v, name)),
        Value::Object(fields) => fields.values().any(|v| mentions(v, name)),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

/// What deleting root `name`, a `resource`, also deletes from `reads`.
pub(crate) fn made(reads: &MadeReads, resource: &ResourceRef, name: &str) -> Made {
    let mut out = Made::default();
    let user = |secret: &str| -> Option<String> {
        let named_by_other = reads
            .databases
            .iter()
            .filter(|d| !(d.resource == *resource && d.name == name))
            .find(|d| mentions(&d.object, secret))
            .map(|d| d.name.clone());
        named_by_other.or_else(|| {
            reads.objects.iter().find_map(|o| {
                database_of(&o.object).filter(|d| d != name && mentions(&o.object, secret))
            })
        })
    };
    for object in &reads.objects {
        if database_of(&object.object).as_deref() != Some(name)
            || owned(&object.object)
            || object.resource == *resource
        {
            continue;
        }
        let is_secret = object.resource.group.is_empty() && object.resource.resource == "secrets";
        match is_secret.then(|| user(&object.name)).flatten() {
            Some(database) => out.warnings.push(Warning::Stays {
                object: ObjectName::of(kind_of(&object.object), &object.name),
                reason: KeptReason::UsedByDatabase,
                workloads: Vec::new(),
                owner: None,
                tool: None,
                database: Some(database),
                pods: Vec::new(),
            }),
            None => out
                .deleted
                .push((object.resource.clone(), object.name.clone())),
        }
    }
    if !reads.unlisted.is_empty() {
        out.warnings.push(Warning::MadeUnlisted {
            label: format!("{DATABASE_LABEL}={name}"),
            resources: reads
                .unlisted
                .iter()
                .map(|r| {
                    if r.group.is_empty() {
                        r.resource.clone()
                    } else {
                        format!("{}.{}", r.resource, r.group)
                    }
                })
                .collect(),
        });
    }
    out
}
