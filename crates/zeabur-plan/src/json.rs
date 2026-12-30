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

use json_patch::jsonptr::PointerBuf;
use json_patch::{AddOperation, PatchOperation, RemoveOperation, ReplaceOperation, TestOperation};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::de::DeserializeOwned;
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
use serde_json::Value;

/// A field of a known shape that is in an object and does not read as its type.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{pointer} does not read: {reason}")]
pub struct ReadError {
    /// Where the field is, as a JSON Pointer [rfc6901].
    ///
    /// [rfc6901]: https://www.rfc-editor.org/rfc/rfc6901
    pub pointer: String,
    /// Why it does not read.
    pub reason: String,
}

/// The `metadata` of `object`, as k8s-openapi's type; empty when it has none.
///
/// The plan's working objects are `serde_json::Value`, because a plan edits them with JSON Patch
/// and shows the patch (see the module docs); a read of what an object means goes through this
/// and [`read_at`], not through a pointer.
///
/// # Errors
///
/// When `metadata` is there and does not read as `ObjectMeta`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn meta_of(object: &Value) -> Result<ObjectMeta, ReadError> {
    Ok(read_at(object, "/metadata")?.unwrap_or_default())
}

/// The list of `T` at `pointer` in `object`; empty when it is absent.
///
/// # Errors
///
/// When the field is there and is not a list of `T`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn list_at<T: DeserializeOwned>(object: &Value, pointer: &str) -> Result<Vec<T>, ReadError> {
    Ok(read_at(object, pointer)?.unwrap_or_default())
}

/// The part of `object` at `pointer`, read as `T`; `None` when it is absent or `null`, as
/// Kubernetes reads a `null` field.
///
/// # Errors
///
/// When the field is there and is not a `T`.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn read_at<T: DeserializeOwned>(object: &Value, pointer: &str) -> Result<Option<T>, ReadError> {
    match object.pointer(pointer) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => T::deserialize(value).map(Some).map_err(|e| ReadError {
            pointer: pointer.to_owned(),
            reason: e.to_string(),
        }),
    }
}

/// `object` read whole as `T`.
///
/// # Errors
///
/// When it is not a `T`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn read<T: DeserializeOwned>(object: &Value) -> Result<T, ReadError> {
    T::deserialize(object).map_err(|e| ReadError {
        pointer: String::new(),
        reason: e.to_string(),
    })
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

/// `path` as a JSON Pointer. One that does not read as a pointer becomes the name of a field no
/// object has, so its operation is refused.
fn at(path: &str) -> PointerBuf {
    PointerBuf::parse(path).unwrap_or_else(|_| PointerBuf::from_tokens([path]))
}

/// `{"op": "test", "path": …, "value": …}`.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn test(path: &str, value: Value) -> PatchOperation {
    let path = at(path);
    PatchOperation::Test(TestOperation { path, value })
}

/// `{"op": "add", "path": …, "value": …}`.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn add(path: &str, value: Value) -> PatchOperation {
    let path = at(path);
    PatchOperation::Add(AddOperation { path, value })
}

/// `{"op": "replace", "path": …, "value": …}`.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn replace(path: &str, value: Value) -> PatchOperation {
    let path = at(path);
    PatchOperation::Replace(ReplaceOperation { path, value })
}

/// `{"op": "remove", "path": …}`.
#[must_use]
pub fn remove(path: &str) -> PatchOperation {
    PatchOperation::Remove(RemoveOperation { path: at(path) })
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
/// When a target is missing or a `test` fails.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn apply_patch(document: &Value, operations: &[PatchOperation]) -> Result<Value, PatchError> {
    let mut out = document.clone();
    json_patch::patch(&mut out, operations).map_err(|e| PatchError(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_field_that_does_not_read_is_an_error_not_an_absence() {
        let object = json!({
            "metadata": {"labels": ["web"]},
            "spec": {"replicas": null, "volumes": "cache", "containers": [{"name": "app"}]}
        });
        assert_eq!(read_at::<i32>(&object, "/spec/replicas").unwrap(), None);
        assert_eq!(read_at::<i32>(&object, "/spec/paused").unwrap(), None);
        let error =
            list_at::<k8s_openapi::api::core::v1::Volume>(&object, "/spec/volumes").unwrap_err();
        assert_eq!(error.pointer, "/spec/volumes");
        assert_eq!(meta_of(&object).unwrap_err().pointer, "/metadata");
        assert_eq!(
            list_at::<k8s_openapi::api::core::v1::Container>(&object, "/spec/containers")
                .unwrap()
                .len(),
            1
        );
        assert_eq!(meta_of(&json!({})).unwrap(), ObjectMeta::default());
    }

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
