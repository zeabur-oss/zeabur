//! JSON merge patches ([RFC 7386]) between two forms of an object, so an edit sends only what it
//! changes and the fields it does not set stay as they are.
//!
//! [RFC 7386]: https://www.rfc-editor.org/rfc/rfc7386

#![expect(
    clippy::disallowed_types,
    reason = "a merge patch is a JSON document of any object's fields"
)]

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A JSON object.
pub type Object = Map<String, Value>;

/// A JSON value: a field kept or replaced as a whole.
pub type Json = Value;

/// `value` as a JSON object; empty when it is not one.
///
/// # Errors
///
/// When `value` does not serialize.
pub fn object(value: &impl Serialize) -> Result<Object, serde_json::Error> {
    Ok(match serde_json::to_value(value)? {
        Value::Object(map) => map,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) => {
            Object::new()
        }
    })
}

/// Sets the field `key` of `at` to `value`.
///
/// # Errors
///
/// When `value` does not serialize.
pub fn set(
    at: &mut Object,
    key: &str,
    value: &(impl Serialize + ?Sized),
) -> Result<(), serde_json::Error> {
    at.insert(key.to_owned(), serde_json::to_value(value)?);
    Ok(())
}

/// What `after` changes in `before`: each changed field, maps field by field, and a removed field
/// as null. Empty when nothing changes.
#[must_use]
pub fn diff(after: &Object, before: &Object) -> Object {
    let mut patch: Object = before
        .keys()
        .filter(|key| !after.contains_key(*key))
        .map(|key| (key.clone(), Value::Null))
        .collect();
    for (key, value) in after {
        match (value, before.get(key)) {
            (Value::Object(a), Some(Value::Object(b))) => {
                let inner = diff(a, b);
                if !inner.is_empty() {
                    patch.insert(key.clone(), Value::Object(inner));
                }
            }
            (a, b) if b != Some(a) => {
                patch.insert(key.clone(), a.clone());
            }
            _ => {}
        }
    }
    patch
}

/// `live` with what changes from `before` to `after`, so what they do not set stays; `after`
/// itself when `live` is not an object.
#[must_use]
pub fn patched(live: Option<&Value>, after: &Object, before: &Object) -> Object {
    let Some(Value::Object(live)) = live else {
        return after.clone();
    };
    let mut merged = live.clone();
    apply(&mut merged, &diff(after, before));
    merged
}

fn apply(target: &mut Object, patch: &Object) {
    for (key, value) in patch {
        match (value, target.get_mut(key)) {
            (Value::Null, _) => {
                target.remove(key);
            }
            (Value::Object(inner), Some(Value::Object(at))) => apply(at, inner),
            _ => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

/// The `spec` of `object` read as `T`; `T`'s default when it has none.
///
/// # Errors
///
/// When the spec does not read as `T`.
pub fn spec_of<'a, T: Deserialize<'a> + Default>(
    object: &'a Value,
) -> Result<T, serde_json::Error> {
    #[derive(Deserialize)]
    struct WithSpec<T> {
        #[serde(default = "Option::default")]
        spec: Option<T>,
    }
    WithSpec::<T>::deserialize(object).map(|o| o.spec.unwrap_or_default())
}

/// A claim spec's requested storage; the other fields stay.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimEdit {
    /// What it asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<ClaimResourcesEdit>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A claim's `resources`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimResourcesEdit {
    /// The amounts asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<Object>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A volume's `size`; the other fields stay.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeEdit {
    /// Its size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

impl ClaimEdit {
    /// The claim asking for `storage`.
    pub fn ask_for(&mut self, storage: &str) {
        self.resources
            .get_or_insert_default()
            .requests
            .get_or_insert_default()
            .insert("storage".to_owned(), Value::String(storage.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Object {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_patch_holds_what_changes_and_nulls_what_goes() {
        let before = map(json!({"a": 1, "b": {"c": 1, "d": 2}, "e": [1], "gone": true}));
        let after = map(json!({"a": 1, "b": {"c": 2, "d": 2}, "e": [1, 2]}));
        assert_eq!(
            Value::Object(diff(&after, &before)),
            json!({"b": {"c": 2}, "e": [1, 2], "gone": null})
        );
        assert!(diff(&before, &before).is_empty());
    }

    #[test]
    fn a_patched_entry_keeps_what_the_form_does_not_set() {
        let live = json!({"name": "scheduled", "type": "physical", "schedule": "0 3 * * *"});
        let before = map(json!({"name": "scheduled", "schedule": "0 3 * * *"}));
        let after = map(json!({"name": "scheduled", "schedule": "0 4 * * *"}));
        assert_eq!(
            Value::Object(patched(Some(&live), &after, &before)),
            json!({"name": "scheduled", "type": "physical", "schedule": "0 4 * * *"})
        );
        assert_eq!(
            Value::Object(patched(None, &after, &before)),
            Value::Object(after)
        );
    }
}
