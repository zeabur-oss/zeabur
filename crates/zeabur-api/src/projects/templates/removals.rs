//! Server-side apply cannot own an absent field. Keep the paths the installer
//! removed on the object itself, without storing any deleted values. Replay them
//! before computing upgrade conflicts, including when a default skips a revision.
//! See <https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management>.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "walk arbitrary rendered Kubernetes objects"
)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeabur_catalog::templates::annotate;

pub(crate) const ANNOTATION: &str = "templates.zeabur.com/removed-fields";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Removal {
    Field,
    Keys(BTreeMap<String, Self>),
    Named(BTreeMap<String, Self>),
}

fn difference(base: &Value, edited: &Value) -> Option<Removal> {
    if base == edited {
        return None;
    }
    // YAML retains the key when a user clears its value with an explicit null.
    if edited.is_null() {
        return Some(Removal::Field);
    }
    if let (Some(before), Some(after)) = (base.as_object(), edited.as_object()) {
        let mut keys = BTreeMap::new();
        for (key, old) in before {
            let removal = after
                .get(key)
                .map_or(Some(Removal::Field), |new| difference(old, new));
            if let Some(removal) = removal {
                keys.insert(key.clone(), removal);
            }
        }
        return (!keys.is_empty()).then_some(Removal::Keys(keys));
    }
    // Never address an item by position. An upgrade can reorder or add containers.
    // Without unique names, leave the list to the whole-list ownership claim.
    let before = named(base)?;
    let after = named(edited)?;
    let mut items = BTreeMap::new();
    for (name, old) in before {
        let removal = after
            .get(name)
            .map_or(Some(Removal::Field), |new| difference(old, new));
        if let Some(removal) = removal {
            items.insert(name.to_owned(), removal);
        }
    }
    (!items.is_empty()).then_some(Removal::Named(items))
}

fn named(array: &Value) -> Option<BTreeMap<&str, &Value>> {
    let mut items = BTreeMap::new();
    for item in array.as_array()? {
        if items.insert(item.get("name")?.as_str()?, item).is_some() {
            return None;
        }
    }
    Some(items)
}

impl Removal {
    fn apply(&self, object: &mut Value) {
        match self {
            Self::Keys(keys) => {
                if let Some(map) = object.as_object_mut() {
                    map.retain(|key, value| keep(keys.get(key), value));
                }
            }
            Self::Named(items) => {
                if named(object).is_some()
                    && let Some(array) = object.as_array_mut()
                {
                    array.retain_mut(|item| {
                        let removal = item
                            .get("name")
                            .and_then(Value::as_str)
                            .and_then(|name| items.get(name));
                        keep(removal, item)
                    });
                }
            }
            Self::Field => {}
        }
    }
}

fn keep(removal: Option<&Removal>, value: &mut Value) -> bool {
    match removal {
        Some(Removal::Field) => false,
        Some(nested) => {
            nested.apply(value);
            true
        }
        None => true,
    }
}

/// Called once per object on initial deployment. Each plan compares the entire
/// submitted draft against a fresh catalog render, never against a previous edit.
pub(crate) fn record(base: &Value, edited: &mut Value) -> Result<(), serde_json::Error> {
    if let Some(removed) = difference(base, edited) {
        annotate(
            edited,
            &BTreeMap::from([(ANNOTATION.to_owned(), serde_json::to_string(&removed)?)]),
        );
    }
    Ok(())
}

pub(crate) fn replay(body: &mut Value, saved: &str) -> Result<(), &'static str> {
    let removed: Removal = serde_json::from_str(saved)
        .map_err(|_error| "Invalid templates.zeabur.com/removed-fields annotation.")?;
    let mut updated = body.clone();
    removed.apply(&mut updated);
    if !super::same_identity(body, &updated) {
        return Err("Template removals cannot change object identity or template metadata.");
    }
    annotate(
        &mut updated,
        &BTreeMap::from([(ANNOTATION.to_owned(), saved.to_owned())]),
    );
    *body = updated;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn cleared_limit_survives_reordering_and_an_intermediate_revision() {
        let base = json!({"metadata": {}, "spec": {"containers": [
            {"name":"app","resources":{"limits":{"cpu":"1","memory":"1Gi"}}},
            {"name":"old"}
        ]}});
        let mut edited = json!({"metadata": {}, "spec": {"containers": [
            {"name":"app","resources":{"limits":{"memory":"1Gi"}}}
        ]}});
        record(&base, &mut edited).unwrap();
        let mut middle = json!({"metadata": {}});
        replay(
            &mut middle,
            edited["metadata"]["annotations"][ANNOTATION]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        let mut next = json!({"metadata": {}, "spec": {"containers": [
            {"name":"new","resources":{"limits":{"cpu":"2"}}},
            {"name":"app","resources":{"limits":{"cpu":"3","memory":"2Gi"}}},
            {"name":"old"}
        ]}});
        replay(
            &mut next,
            middle["metadata"]["annotations"][ANNOTATION]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            next["spec"]["containers"],
            json!([
                {"name":"new","resources":{"limits":{"cpu":"2"}}},
                {"name":"app","resources":{"limits":{"memory":"2Gi"}}}
            ])
        );
    }

    #[test]
    fn yaml_null_and_a_missing_key_both_clear_limits_on_upgrade() {
        let base =
            json!({"metadata": {}, "resources": {"limits":{"cpu":"1"}, "requests":{"cpu":"500m"}}});
        for yaml in [
            "metadata: {}\nresources:\n  limits: null\n  requests: {cpu: 500m}",
            "metadata: {}\nresources:\n  requests: {cpu: 500m}",
        ] {
            let mut edited: Value = serde_saphyr::from_str(yaml).unwrap();
            assert_eq!(super::super::changed(&base, &edited), None);
            record(&base, &mut edited).unwrap();
            let mut next = base.clone();
            replay(
                &mut next,
                edited["metadata"]["annotations"][ANNOTATION]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(next["resources"], json!({"requests":{"cpu":"500m"}}));
        }
    }

    #[test]
    fn tampered_removals_cannot_change_identity() {
        let mut body = json!({"metadata":{"name":"app"}});
        assert!(replay(&mut body, r#"{"keys":{"metadata":"field"}}"#).is_err());
        assert_eq!(body["metadata"]["name"], "app");
    }
}
