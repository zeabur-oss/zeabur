use std::collections::BTreeMap;

pub mod error_pages;
pub mod gateway;
pub mod group;
pub mod images;
pub mod operators;
pub mod provenance;
pub mod selector;
pub mod traefik;

/// The label and annotation keys and the field manager, Zeabur's by default.
pub use crate::kernel::names::Conventions;
/// The field manager (`fieldManager`) Zeabur's writes are recorded under in `managedFields`.
pub use crate::kernel::names::FIELD_MANAGER;
/// The label that names the service a scheduled task was made from.
pub use crate::kernel::names::{LABEL_SHARED_VARIABLES, LABEL_TASK_OF};

/// The object's controller: the owner reference with `controller: true`, of which there is at
/// most one [k8s-owners]. Other owners only keep the object from garbage collection.
///
/// [k8s-owners]: https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/
#[must_use]
pub fn controller_of(
    meta: &k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta,
) -> Option<&k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference> {
    meta.owner_references
        .iter()
        .flatten()
        .find(|owner| owner.controller == Some(true))
}

/// The API group of an `apiVersion`: what precedes the `/`, or empty for the core group.
#[must_use]
pub fn api_group(api_version: &str) -> &str {
    api_version
        .split_once('/')
        .map_or("", |(group, _version)| group)
}

/// The annotation that links an object to its documentation, the key the OCI image annotations
/// define for it [oci-annotations].
///
/// [oci-annotations]: https://github.com/opencontainers/image-spec/blob/main/annotations.md
pub const DOCUMENTATION_ANNOTATION: &str = "org.opencontainers.image.documentation";

/// The documentation that `annotations` name: `org.opencontainers.image.documentation`, when it
/// is an https URL.
#[must_use]
pub fn documentation(annotations: Option<&BTreeMap<String, String>>) -> Option<&str> {
    label(annotations, DOCUMENTATION_ANNOTATION).filter(|url| url.starts_with("https://"))
}

/// The value of label `key`, when it is present and not empty.
///
/// An empty label value says nothing, so every convention here treats it as absent.
#[must_use]
pub fn label<'a>(labels: Option<&'a BTreeMap<String, String>>, key: &str) -> Option<&'a str> {
    labels
        .and_then(|labels| labels.get(key))
        .map(String::as_str)
        .filter(|value| !value.is_empty())
}
