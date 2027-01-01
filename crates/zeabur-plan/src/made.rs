//! What deleting a root takes besides what it owns: the objects Zeabur made for it.
//!
//! - **Made for it.** Zeabur labels what it creates for a database `zeabur.com/database: <name>`:
//!   its passwords, backup settings, backup schedules and the Job that makes its app user. What it
//!   creates for an object store has `zeabur.com/object-storage: <name>`.
//! - **Not in this list.** An object with an owner reference goes with its owner through the
//!   garbage collector, and the deletion lists it already.
//! - **Used by nothing else.** A Secret that another database or object store, or what Zeabur made
//!   for one, names stays, with the reason.
//! - **Several of one name.** The operator of each engine can have a database `pg`, and the label
//!   does not say which one an object is for. Then an object goes only when its operator's kind or
//!   a reference from this root leads to it; one that another of these databases leads to, or that
//!   nothing leads to, stays.
//! - **Not listed.** The resources that could not be listed are named in a warning, with the label
//!   that finds what they hold.

use std::collections::BTreeSet;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
use serde_json::Value;
use zeabur_model::kernel::names::{LABEL_DATABASE, LABEL_OBJECT_STORAGE};

use crate::change::{KeptReason, ObjectName, Warning};
use crate::checks::ResourceRef;
use crate::json::{ReadError, meta_of};
use crate::owned::made_for;
use crate::plan::Fetched;

/// The labels Zeabur puts on what it creates for a database or an object store.
pub const LABELS: [&str; 2] = [LABEL_DATABASE, LABEL_OBJECT_STORAGE];

/// The label of what Zeabur makes for a root `resource`.
fn label_of(resource: &ResourceRef) -> &'static str {
    if resource.group == "seaweed.seaweedfs.com" {
        LABEL_OBJECT_STORAGE
    } else {
        LABEL_DATABASE
    }
}

/// What the API read to delete a root with what Zeabur made for it.
#[derive(Debug, Clone, Default)]
pub struct MadeReads {
    /// The objects with one of [`LABELS`], of the kinds Zeabur makes for a database or a store.
    pub objects: Vec<Fetched>,
    /// The project's databases and object stores.
    pub roots: Vec<Fetched>,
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

/// The root an object was made for, by `label`.
fn root_of<'a>(meta: &'a ObjectMeta, label: &str) -> Option<&'a str> {
    meta.labels.as_ref()?.get(label).map(String::as_str)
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

fn owned(meta: &ObjectMeta) -> bool {
    !zeabur_graph::OwnerGraph::references(meta).is_empty()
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

/// `object` stays: `database` uses it.
fn used_by(object: &Fetched, database: &str) -> Warning {
    Warning::Stays {
        object: ObjectName::of(kind_of(&object.object), &object.name),
        reason: KeptReason::UsedByDatabase,
        workloads: Vec::new(),
        owner: None,
        tool: None,
        database: Some(database.to_owned()),
        pods: Vec::new(),
    }
}

/// An object of [`MadeReads::objects`], by its group, plural and name: two operators have
/// `backups`.
fn key(object: &Fetched) -> [&str; 3] {
    let resource = &object.resource;
    [&resource.group, &resource.resource, &object.name]
}

/// The API group of the databases whose operator reads the kinds of `group`: the backup plugin of
/// `CloudNativePG` has its own.
fn operator(group: &str) -> &str {
    match group {
        "barmancloud.cnpg.io" => "postgresql.cnpg.io",
        group => group,
    }
}

/// The objects of `reads` that the operator of root `name`, a `resource`, has a kind for, and
/// those that the root or one of these names. An object of a kind of another of `operators`, those
/// of the roots of this name, is not among them: it can have the name of one that this root names.
fn reached<'a>(
    reads: &'a MadeReads,
    resource: &ResourceRef,
    name: &str,
    operators: &BTreeSet<&str>,
) -> BTreeSet<[&'a str; 3]> {
    let root = reads
        .roots
        .iter()
        .filter(|d| d.resource == *resource && d.name == name);
    let own = reads
        .objects
        .iter()
        .filter(|o| operator(&o.resource.group) == resource.group);
    let mut out: BTreeSet<_> = own.clone().map(key).collect();
    let mut sources: Vec<&Fetched> = root.chain(own).collect();
    while let Some(source) = sources.pop() {
        for object in &reads.objects {
            let group = operator(&object.resource.group);
            if (group == resource.group || !operators.contains(group))
                && mentions(&source.object, &object.name)
                && out.insert(key(object))
            {
                sources.push(object);
            }
        }
    }
    out
}

/// What deleting root `name`, a `resource`, also deletes from `reads`.
///
/// # Errors
///
/// When the `metadata` of an object read does not read.
pub(crate) fn made(
    reads: &MadeReads,
    resource: &ResourceRef,
    name: &str,
) -> Result<Made, ReadError> {
    let label = label_of(resource);
    let mut out = Made::default();
    let objects: Vec<(&Fetched, ObjectMeta)> = reads
        .objects
        .iter()
        .map(|o| Ok((o, meta_of(&o.object)?)))
        .collect::<Result<_, ReadError>>()?;
    let user = |secret: &str| -> Option<String> {
        let named_by_other = reads
            .roots
            .iter()
            .filter(|d| !(d.resource == *resource && d.name == name))
            .find(|d| mentions(&d.object, secret))
            .map(|d| d.name.clone());
        named_by_other.or_else(|| {
            objects.iter().find_map(|(o, meta)| {
                LABELS
                    .into_iter()
                    .filter_map(|other| Some((other, root_of(meta, other)?)))
                    .find(|made| *made != (label, name) && mentions(&o.object, secret))
                    .map(|(_, root)| root.to_owned())
            })
        })
    };
    let others: Vec<&ResourceRef> = reads
        .roots
        .iter()
        .filter(|d| d.name == name && label_of(&d.resource) == label)
        .map(|d| &d.resource)
        .filter(|other| other.group != resource.group)
        .collect();
    let split = (!others.is_empty()).then(|| {
        let operators = others.iter().chain([&resource]).map(|r| r.group.as_str());
        let operators = operators.collect();
        let theirs: BTreeSet<_> = others
            .iter()
            .flat_map(|other| reached(reads, other, name, &operators))
            .collect();
        (reached(reads, resource, name, &operators), theirs)
    });
    for (object, meta) in &objects {
        if !made_for(meta, None, Some((label, name))) || owned(meta) || object.resource == *resource
        {
            continue;
        }
        if let Some((ours, theirs)) = &split
            && (theirs.contains(&key(object)) || !ours.contains(&key(object)))
        {
            out.warnings.push(used_by(object, name));
            continue;
        }
        let is_secret = object.resource.group.is_empty() && object.resource.resource == "secrets";
        match is_secret.then(|| user(&object.name)).flatten() {
            Some(database) => out.warnings.push(used_by(object, &database)),
            None => out
                .deleted
                .push((object.resource.clone(), object.name.clone())),
        }
    }
    if !reads.unlisted.is_empty() {
        out.warnings.push(Warning::MadeUnlisted {
            label: format!("{label}={name}"),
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_object_whose_labels_do_not_read_is_an_error_not_kept() {
        let reads = MadeReads {
            objects: vec![Fetched {
                resource: ResourceRef {
                    group: String::new(),
                    version: "v1".to_owned(),
                    resource: "secrets".to_owned(),
                },
                name: "db-app".to_owned(),
                object: json!({"kind": "Secret",
                    "metadata": {"name": "db-app", "labels": [LABEL_DATABASE]}}),
            }],
            ..MadeReads::default()
        };
        let clusters = ResourceRef {
            group: "postgresql.cnpg.io".to_owned(),
            version: "v1".to_owned(),
            resource: "clusters".to_owned(),
        };
        let error = made(&reads, &clusters, "db").unwrap_err();
        assert_eq!(error.pointer, "/metadata");
    }
}
