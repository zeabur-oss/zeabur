//! JSON helpers: RFC 6901 pointers, builders for the RFC 6902 operations Zeabur sends, and the
//! key fields of the lists Kubernetes keys by a field.
//!
//! The edge: a plan's working object stays a `serde_json::Value` edited by JSON Patch, and a
//! `Value` read here is the value a `test` operation pins or the place an operation adds to.
//! Known kinds are read through k8s-openapi types and the typed CRD structs.
//!
//! The patch is applied locally to show the object as it will be after the write and to
//! re-project it; kube-apiserver applies the same operations to the stored object.
//!
//! # References
//!
//! - [rfc6901] P. Bryan, K. Zyp, M. Nottingham, "JavaScript Object Notation (JSON) Pointer,"
//!   RFC 6901, 2013. <https://www.rfc-editor.org/rfc/rfc6901>
//! - [rfc6902] P. Bryan, M. Nottingham, "JavaScript Object Notation (JSON) Patch," RFC 6902, 2013. <https://www.rfc-editor.org/rfc/rfc6902>
//! - [k8s-ssa-merge] The Kubernetes Authors, "Merge strategy," in "Server-Side Apply,"
//!   Kubernetes Documentation.
//!   <https://kubernetes.io/docs/reference/using-api/server-side-apply/#merge-strategy>
//!
//! [rfc6901]: https://www.rfc-editor.org/rfc/rfc6901
//! [rfc6902]: https://www.rfc-editor.org/rfc/rfc6902
//! [k8s-ssa-merge]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#merge-strategy

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The `metadata` of `object`, as k8s-openapi's type; empty when it has none.
///
/// The plan's working objects are `serde_json::Value`, because a plan edits them with JSON Patch
/// and shows the patch (see the module docs); a read of what an object means goes through this
/// and [`read_at`], not through a pointer.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn meta_of(object: &Value) -> ObjectMeta {
    read_at(object, "/metadata").unwrap_or_default()
}

/// The list of `T` at `pointer` in `object`; empty when it is absent or not a list of `T`.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn list_at<T: DeserializeOwned>(object: &Value, pointer: &str) -> Vec<T> {
    read_at(object, pointer).unwrap_or_default()
}

/// The part of `object` at `pointer`, read as `T`; `None` when it is absent or not a `T`.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn read_at<T: DeserializeOwned>(object: &Value, pointer: &str) -> Option<T> {
    serde_json::from_value(object.pointer(pointer)?.clone()).ok()
}

/// The JSON of a typed object. k8s-openapi types and the plan's own structs serialize without
/// error, so the fallback is not taken.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn value_of<T: serde::Serialize>(object: &T) -> Value {
    serde_json::to_value(object).unwrap_or_default()
}

/// One pointer token, escaped (`~` → `~0`, `/` → `~1`) [rfc6901].
///
/// [rfc6901]: https://www.rfc-editor.org/rfc/rfc6901
#[must_use]
pub fn escape(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

/// A pointer from tokens.
#[must_use]
pub fn pointer(tokens: &[&str]) -> String {
    tokens.iter().fold(String::new(), |mut path, token| {
        path.push('/');
        path.push_str(&escape(token));
        path
    })
}

/// `{"op": "test", "path": …, "value": …}`.
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "callers build the value with `json!` in place"
)]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn test(path: &str, value: Value) -> Value {
    json!({"op": "test", "path": path, "value": value})
}

/// `{"op": "add", "path": …, "value": …}`.
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "callers build the value with `json!` in place"
)]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn add(path: &str, value: Value) -> Value {
    json!({"op": "add", "path": path, "value": value})
}

/// `{"op": "replace", "path": …, "value": …}`.
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "callers build the value with `json!` in place"
)]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn replace(path: &str, value: Value) -> Value {
    json!({"op": "replace", "path": path, "value": value})
}

/// `{"op": "remove", "path": …}`.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn remove(path: &str) -> Value {
    json!({"op": "remove", "path": path})
}

/// Why a patch did not apply.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct PatchError(String);

/// `document` with `operations` applied, all or nothing [rfc6902]. A plan applies them to show
/// the object as it will be after the write.
///
/// [rfc6902]: https://www.rfc-editor.org/rfc/rfc6902
///
/// # Errors
///
/// When an operation is malformed, a target is missing or a `test` fails.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn apply_patch(document: &Value, operations: &[Value]) -> Result<Value, PatchError> {
    let patch: json_patch::Patch = serde_json::from_value(Value::Array(operations.to_vec()))
        .map_err(|e| PatchError(e.to_string()))?;
    let mut out = document.clone();
    json_patch::patch(&mut out, &patch).map_err(|e| PatchError(e.to_string()))?;
    Ok(out)
}

/// The key field of a list Kubernetes keys by a field (its merge key), by the list's name.
///
/// For the lists of a pod template: containers, env, volumes and the like by `name`, mounts by
/// `mountPath`, ports by `containerPort`, devices by `devicePath` [k8s-ssa-merge]. `None` for
/// lists a manager owns whole.
///
/// [k8s-ssa-merge]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#merge-strategy
#[must_use]
pub fn list_key(field: &str) -> Option<&'static str> {
    match field {
        "containers"
        | "initContainers"
        | "ephemeralContainers"
        | "env"
        | "volumes"
        | "imagePullSecrets"
        | "resourceClaims" => Some("name"),
        "volumeMounts" => Some("mountPath"),
        "volumeDevices" => Some("devicePath"),
        "ports" => Some("containerPort"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointers_escape_slashes_and_tildes() {
        assert_eq!(
            pointer(&[
                "metadata",
                "annotations",
                "kubectl.kubernetes.io/restartedAt"
            ]),
            "/metadata/annotations/kubectl.kubernetes.io~1restartedAt"
        );
        assert_eq!(escape("a~b"), "a~0b");
    }
}
