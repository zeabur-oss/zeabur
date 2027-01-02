//! An object as the [`Change`] of a plan that makes it, or edits the one that is there.

use kube::Resource;
use serde::{Deserialize, Serialize};
use zeabur_plan::{Change, ResourceRef};

use crate::merge_patch::{Object, diff, object};

/// The changes that do what was asked, in the order a person reviews them.
pub type Changes = Result<Vec<Change>, NoChange>;

/// The edit of one object; none when it is already as asked.
pub type Edit = Result<Option<Change>, NoChange>;

/// Why there is no change.
#[derive(Debug)]
pub enum NoChange {
    /// The object cannot be changed as asked; the sentence says why.
    Refused(String),
    /// An object does not read or write as JSON.
    Unwritten {
        /// Which one.
        what: String,
        /// Why.
        error: serde_json::Error,
    },
}

impl NoChange {
    /// For `map_err`: `what` does not read or write as JSON.
    pub fn unwritten(what: &str) -> impl Fn(serde_json::Error) -> Self {
        move |error| Self::Unwritten {
            what: what.to_owned(),
            error,
        }
    }
}

/// A `create` of `object`, a `what`.
///
/// # Errors
///
/// When `object` does not serialize.
pub fn created(object: &impl Serialize, what: &str) -> Result<Change, NoChange> {
    serde_json::to_value(object)
        .map(Change::create)
        .map_err(NoChange::unwritten(what))
}

/// `after` created, or, when the object exists as `before`, its spec edited where they differ.
///
/// # Errors
///
/// When an object does not serialize.
pub fn write_object<K>(after: &K, before: Option<&K>) -> Edit
where
    K: Resource<DynamicType = ()> + Serialize,
{
    #[derive(Deserialize)]
    struct SpecOf {
        #[serde(default)]
        spec: Object,
    }
    let kind = K::kind(&());
    let Some(before) = before else {
        return created(after, &kind).map(Some);
    };
    let spec = |written: &K| {
        object(written)
            .and_then(|o| serde_json::from_value::<SpecOf>(o.into()))
            .map(|o| o.spec)
            .map_err(NoChange::unwritten(&kind))
    };
    let resource = ResourceRef {
        group: K::group(&()).into_owned(),
        version: K::version(&()).into_owned(),
        resource: K::plural(&()).into_owned(),
    };
    let name = after.meta().name.clone().unwrap_or_default();
    edit_spec(resource, &kind, &name, diff(&spec(after)?, &spec(before)?))
}

/// An edit that merges `spec` into the spec of the object `name`; none when `spec` is empty.
///
/// # Errors
///
/// When `spec` does not serialize.
pub fn edit_spec(resource: ResourceRef, kind: &str, name: &str, spec: Object) -> Edit {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Copy<'a> {
        api_version: String,
        kind: &'a str,
        metadata: Named<'a>,
        spec: Object,
    }
    #[derive(Serialize)]
    struct Named<'a> {
        name: &'a str,
    }
    if spec.is_empty() {
        return Ok(None);
    }
    let yaml = serde_json::to_string(&Copy {
        api_version: resource.api_version(),
        kind,
        metadata: Named { name },
        spec,
    })
    .map_err(NoChange::unwritten(kind))?;
    Ok(Some(Change::Edit {
        resource,
        name: name.to_owned(),
        yaml,
        base: None,
        spec_only: true,
        generated: true,
    }))
}
