//! The objects Zeabur adds when it installs a component.
//!
//! These are the alert rules of its notifications with VictoriaMetrics. They ship with the Zeabur
//! version that reads them, not with the catalog. The catalog engine adds them as a last step of
//! the component ([`extra`]), and `zeaburctl components export` prints them.

use std::collections::BTreeMap;

use sha2::{Digest as _, Sha256};
use zeabur_catalog_engine::objects::{FIELD_MANAGER, SOURCE_DIGEST};
use zeabur_catalog_engine::snapshot::Snapshot;
use zeabur_catalog_engine::steps::{Desired, Step, dynamic, label_release};
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::networking::v1::NetworkPolicy;
use zeabur_kube::{DynamicObject, ResourceRef};
use zeabur_model::kernel::isolation::PLATFORM_LABEL;

/// The release name of the step with Zeabur's objects.
pub const RELEASE: &str = "zeabur";

/// The namespace the files name as Zeabur's; [`objects`] puts the real one in its place.
const FILE_NAMESPACE: &str = "zeabur";

/// The label a namespace selector matches a namespace's name with.
const NAMESPACE_NAME: &str = "kubernetes.io/metadata.name";

/// Each component with Zeabur's objects, and the file that holds them.
const FILES: [(&str, &str); 1] = [(
    "victoria-metrics",
    include_str!("../zeabur/notification-rules.yaml"),
)];

/// The file of `component`'s objects.
fn file(component: &str) -> Option<&'static str> {
    FILES
        .iter()
        .find(|(id, _)| *id == component)
        .map(|(_, text)| *text)
}

/// The SHA-256 of the file of `component`'s objects, hex; `None` when Zeabur adds none. A
/// written object carries it in [`SOURCE_DIGEST`], so a different value means another Zeabur
/// version wrote it, and [`zeabur_catalog_engine::plan::holds`] writes it again.
fn digest(component: &str) -> Option<String> {
    file(component).map(|text| hex::encode(Sha256::digest(text)))
}

/// The labels of every namespace the catalog engine writes: a project's policy admits the
/// platform's namespaces, so an operator reaches the databases it runs in a project.
#[must_use]
pub fn namespace_labels() -> BTreeMap<String, String> {
    BTreeMap::from([(PLATFORM_LABEL.to_owned(), "true".to_owned())])
}

/// The step with the objects Zeabur adds to `component`, if it adds any.
///
/// # Errors
///
/// The file of its objects does not read.
pub fn step(component: &str, zeabur_namespace: &str) -> Result<Option<Step>, String> {
    let objects = objects(component, zeabur_namespace)?;
    Ok((!objects.is_empty()).then(|| Step {
        component: component.to_owned(),
        release: RELEASE.to_owned(),
        objects: objects
            .into_iter()
            .map(|object| Desired {
                namespace: object.metadata.namespace.clone().unwrap_or_default(),
                object,
                field_manager: FIELD_MANAGER,
            })
            .collect(),
        skip_if_present: Vec::new(),
    }))
}

/// The steps Zeabur adds to the components of `snapshot`, as the catalog engine takes them.
///
/// # Errors
///
/// The file of a component's objects does not read.
pub fn extra(
    snapshot: &Snapshot,
    zeabur_namespace: &str,
) -> Result<BTreeMap<String, Vec<Step>>, String> {
    snapshot
        .components
        .keys()
        .filter_map(|id| {
            step(id, zeabur_namespace)
                .transpose()
                .map(|s| s.map(|s| (id.clone(), vec![s])))
        })
        .collect()
}

/// Fills `buffer` with random bytes, for the values the catalog engine generates.
///
/// # Errors
///
/// The system's random number generator fails.
pub fn fill_random(buffer: &mut [u8]) -> Result<(), String> {
    aws_lc_rs::rand::fill(buffer).map_err(|_unspecified| "no random bytes".to_owned())
}

/// The resource of one of the [`objects`], to read it with.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "the objects Zeabur adds to a component are of any kind"
)]
pub fn resource(object: &DynamicObject) -> Option<ResourceRef> {
    match object.types.as_ref()?.kind.as_str() {
        NetworkPolicy::KIND => Some(ResourceRef::of::<NetworkPolicy>()),
        "VMRule" => Some(ResourceRef::new(
            "operator.victoriametrics.com",
            "v1beta1",
            "vmrules",
            "VMRule",
        )),
        _ => None,
    }
}

/// The objects Zeabur adds to `component`, labelled as the component's [`RELEASE`] step, for a
/// Zeabur that runs in `zeabur_namespace`; empty when it adds none.
///
/// A [`DynamicObject`] is the plan's working object. The `NetworkPolicy` is read as its typed kind
/// to put the namespace in its selectors; the `VMRule` is passed on as the file has it.
///
/// # Errors
///
/// A file does not read, which a test rules out.
#[expect(
    clippy::disallowed_types,
    reason = "the objects Zeabur adds to a component are of any kind"
)]
pub fn objects(component: &str, zeabur_namespace: &str) -> Result<Vec<DynamicObject>, String> {
    let Some(text) = file(component) else {
        return Ok(Vec::new());
    };
    let digest = digest(component).unwrap_or_default();
    serde_saphyr::from_multiple::<DynamicObject>(text)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|mut object| {
            if object
                .types
                .as_ref()
                .is_some_and(|t| t.kind == NetworkPolicy::KIND)
            {
                object = in_namespace(&object, zeabur_namespace)?;
            }
            label_release(&mut object.metadata, component, RELEASE);
            object
                .metadata
                .annotations
                .get_or_insert_default()
                .insert(SOURCE_DIGEST.to_owned(), digest.clone());
            Ok(object)
        })
        .collect()
}

/// [`objects`] as YAML documents; empty when Zeabur adds none.
///
/// # Errors
///
/// A file does not read, which a test rules out.
pub fn yaml(component: &str, zeabur_namespace: &str) -> Result<String, String> {
    let mut out = String::new();
    for object in objects(component, zeabur_namespace)? {
        if !out.is_empty() {
            out.push_str("---\n");
        }
        out.push_str(&serde_saphyr::to_string(&object).map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// `policy` with `namespace` in each ingress namespace selector that names [`FILE_NAMESPACE`].
#[expect(
    clippy::disallowed_types,
    reason = "the objects Zeabur adds to a component are of any kind"
)]
fn in_namespace(policy: &DynamicObject, namespace: &str) -> Result<DynamicObject, String> {
    let mut typed: NetworkPolicy = policy.clone().try_parse().map_err(|e| e.to_string())?;
    let peers = typed
        .spec
        .iter_mut()
        .flat_map(|spec| spec.ingress.iter_mut().flatten())
        .flat_map(|rule| rule.from.iter_mut().flatten());
    for selector in peers.filter_map(|peer| peer.namespace_selector.as_mut()) {
        let name = selector
            .match_labels
            .as_mut()
            .and_then(|labels| labels.get_mut(NAMESPACE_NAME))
            .filter(|name| *name == FILE_NAMESPACE);
        if let Some(name) = name {
            namespace.clone_into(name);
        }
    }
    dynamic(&typed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_reads() {
        for (component, _) in FILES {
            let objects = objects(component, "zeabur").unwrap();
            assert!(!objects.is_empty(), "{component}");
            for object in &objects {
                let resource = resource(object).unwrap();
                assert_eq!(
                    object.types.as_ref().unwrap().api_version,
                    resource.api_version()
                );
            }
        }
    }

    #[test]
    fn an_object_from_another_zeabur_version_is_written_again() {
        for (component, _) in FILES {
            for desired in objects(component, "zeabur").unwrap() {
                assert!(
                    zeabur_catalog_engine::plan::holds(&desired, &desired),
                    "{component}"
                );
                let mut older = desired.clone();
                older
                    .metadata
                    .annotations
                    .get_or_insert_default()
                    .insert(SOURCE_DIGEST.to_owned(), "0".repeat(64));
                assert!(
                    !zeabur_catalog_engine::plan::holds(&desired, &older),
                    "{component}"
                );
            }
        }
    }

    #[test]
    fn objects_are_labelled_as_the_components_step() {
        let objects = objects("victoria-metrics", "zeabur").unwrap();
        let metadata = &objects[0].metadata;
        let labels = metadata.labels.as_ref().unwrap();
        assert_eq!(
            labels[zeabur_catalog_engine::objects::COMPONENT],
            "victoria-metrics"
        );
        assert_eq!(labels[zeabur_catalog_engine::objects::RELEASE], RELEASE);
        assert_eq!(
            metadata.annotations.as_ref().unwrap()[SOURCE_DIGEST],
            digest("victoria-metrics").unwrap()
        );
    }

    /// vmalert-tool, from the dev shell, evaluates the rules as vmalert does.
    #[test]
    fn the_notification_rules_fire_on_the_events() {
        let rules = objects("victoria-metrics", "zeabur").unwrap();
        let spec = serde_json::to_value(&rules[0]).unwrap()["spec"].clone();
        let dir = std::env::temp_dir().join(format!("zeabur-rules-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("rules.yaml"),
            serde_saphyr::to_string(&spec).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.join("tests.yaml"),
            include_str!("../zeabur/notification-rules.test.yaml"),
        )
        .unwrap();
        let out = std::process::Command::new("vmalert-tool")
            .args([
                "unittest",
                "--disableAlertgroupLabel",
                "--files",
                "tests.yaml",
            ])
            .current_dir(&dir)
            .output()
            .expect("vmalert-tool from the dev shell");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn other_components_get_nothing() {
        assert_eq!(objects("cert-manager", "zeabur").unwrap(), Vec::new());
        assert!(digest("cert-manager").is_none());
    }
}
