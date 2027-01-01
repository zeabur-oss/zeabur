//! A person's edit of a rendered object, sent as full YAML or as a [JSON Patch].
//!
//! [JSON Patch]: https://www.rfc-editor.org/rfc/rfc6902
#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "template manifests and RFC 6902 patches have arbitrary Kubernetes schemas"
)]

use std::collections::BTreeMap;

use serde::Deserialize as _;
use serde_json::Value;

/// Accept [JSON Patch] documents alongside full YAML. Only the rendered object is
/// available to the patch. Never open a path, resolve a URL or execute a plugin.
///
/// [JSON Patch]: https://www.rfc-editor.org/rfc/rfc6902
/// # Errors
/// Returns a field-independent error when a patch cannot apply to the identified object.
pub(super) fn compose(base: &Value, input: Value) -> Result<(Value, Value), String> {
    if !input.is_array() {
        return Ok((base.clone(), input));
    }
    let operations = json_patch::Patch::deserialize(&input)
        .map_err(|_error| "Invalid JSON Patch.".to_owned())?;
    let mut edited = base.clone();
    let mut comparison = base.clone();
    let mut guards = BTreeMap::new();
    if operations.0.len() > 1024 {
        return Err("Split this patch into fewer than 1025 operations.".to_owned());
    }
    for (index, operation) in operations.0.iter().enumerate() {
        use json_patch::PatchOperation;
        let path = operation.path().as_str();
        if path.is_empty() || path.matches('/').count() > 128 {
            return Err("Choose a field within the rendered object.".to_owned());
        }
        // A numeric position is not an identity. Require a successful test of
        // the name on the same item and verify it again after preceding edits.
        if !matches!(operation, PatchOperation::Test(_)) {
            for (offset, _) in path.match_indices('/') {
                let (parent, rest) = path.split_at(offset);
                if edited.pointer(parent).is_some_and(Value::is_array) {
                    let Some((position, _)) = rest.trim_start_matches('/').split_once('/') else {
                        return Err(
                            "Replace the list as a whole to change its membership.".to_owned()
                        );
                    };
                    let name = format!("{parent}/{position}/name");
                    if !guards
                        .get(&name)
                        .is_some_and(|expected| edited.pointer(&name) == Some(expected))
                    {
                        return Err("Test the name before editing an item by index.".to_owned());
                    }
                }
            }
        }
        match operation {
            PatchOperation::Test(test) => {
                if test.value.is_string() && path.ends_with("/name") {
                    guards.insert(path.to_owned(), test.value.clone());
                }
            }
            PatchOperation::Add(_) | PatchOperation::Remove(_) => {}
            PatchOperation::Replace(replace) => {
                // Explicitly replacing a scalar with the current value pins that
                // value. Retain the real base for identity and removal checks.
                let path = replace.path.as_str();
                if let Some(previous) = comparison.pointer_mut(path)
                    && !previous.is_object()
                    && !previous.is_array()
                    && *previous == replace.value
                {
                    *previous = Value::Null;
                }
            }
            PatchOperation::Move(_) | PatchOperation::Copy(_) => {
                return Err("Use add, replace, remove or test in template patches.".to_owned());
            }
        }
        json_patch::patch(&mut edited, std::slice::from_ref(operation))
            .map_err(|_error| format!("Template patch operation {} failed.", index + 1))?;
    }
    Ok((comparison, edited))
}
