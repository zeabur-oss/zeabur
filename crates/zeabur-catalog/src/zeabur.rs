//! The objects Zeabur adds when it installs a component.
//!
//! These are the alert rules of its notifications and the peers of the metrics store with
//! VictoriaMetrics, and Zeabur Proxy's access to the log store with VictoriaLogs. They ship with
//! the Zeabur version that reads them, not with the catalog. [`engine::steps_of`] adds them as a
//! last step of the component, and `zeaburctl components export` prints them.
//!
//! [`engine::steps_of`]: crate::engine::steps_of

use sha2::{Digest as _, Sha256};
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::networking::v1::NetworkPolicy;
use zeabur_kube::{DynamicObject, ResourceRef};

use crate::engine::{SOURCE_DIGEST, dynamic, label_release};

/// The release name of the step with Zeabur's objects.
pub const RELEASE: &str = "zeabur";

/// The namespace the files name as Zeabur's; [`objects`] puts the real one in its place.
const FILE_NAMESPACE: &str = "zeabur";

/// The label a namespace selector matches a namespace's name with.
const NAMESPACE_NAME: &str = "kubernetes.io/metadata.name";

/// Each component with Zeabur's objects, and the file that holds them.
const FILES: [(&str, &str); 2] = [
    (
        "victoria-metrics",
        concat!(
            include_str!("../zeabur/notification-rules.yaml"),
            "---\n",
            include_str!("../zeabur/metrics-store.yaml")
        ),
    ),
    ("victoria-logs", include_str!("../zeabur/proxy-logs.yaml")),
];

/// The file of `component`'s objects.
fn file(component: &str) -> Option<&'static str> {
    FILES
        .iter()
        .find(|(id, _)| *id == component)
        .map(|(_, text)| *text)
}

/// The SHA-256 of the file of `component`'s objects, hex; `None` when Zeabur adds none. A
/// written object carries it in [`SOURCE_DIGEST`], so a different value means another Zeabur
/// version wrote it, and [`crate::engine::holds`] writes it again.
fn digest(component: &str) -> Option<String> {
    file(component).map(|text| hex::encode(Sha256::digest(text)))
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
                assert!(crate::engine::holds(&desired, &desired), "{component}");
                let mut older = desired.clone();
                older
                    .metadata
                    .annotations
                    .get_or_insert_default()
                    .insert(SOURCE_DIGEST.to_owned(), "0".repeat(64));
                assert!(!crate::engine::holds(&desired, &older), "{component}");
            }
        }
    }

    #[test]
    fn the_proxy_policy_admits_zeaburs_namespace() {
        let objects = objects("victoria-logs", "platform").unwrap();
        let policy = serde_json::to_value(&objects[0]).unwrap();
        let from = &policy["spec"]["ingress"][0]["from"][0];
        assert_eq!(
            from["namespaceSelector"]["matchLabels"][NAMESPACE_NAME],
            "platform"
        );
        assert_eq!(
            from["podSelector"]["matchLabels"]["app.kubernetes.io/name"],
            "zeabur-proxy"
        );
    }

    #[test]
    fn the_metrics_store_admits_its_components_and_zeaburs_proxy() {
        let objects = objects("victoria-metrics", "platform").unwrap();
        let policy = serde_json::to_value(&objects[1]).unwrap();
        assert_eq!(policy["kind"], NetworkPolicy::KIND);
        assert_eq!(
            policy["spec"]["podSelector"]["matchLabels"]["app.kubernetes.io/name"],
            "vmsingle"
        );
        let from = &policy["spec"]["ingress"][0]["from"];
        let peer = |at: usize| {
            (
                from[at]["namespaceSelector"]["matchLabels"][NAMESPACE_NAME].clone(),
                from[at]["podSelector"]["matchLabels"]["app.kubernetes.io/name"].clone(),
            )
        };
        assert_eq!(peer(0), (serde_json::Value::Null, "vmagent".into()));
        assert_eq!(peer(1), (serde_json::Value::Null, "vmalert".into()));
        assert_eq!(peer(2), ("platform".into(), "zeabur-proxy".into()));
        assert_eq!(from.as_array().unwrap().len(), 3);
    }

    #[test]
    fn objects_are_labelled_as_the_components_step() {
        let objects = objects("victoria-metrics", "zeabur").unwrap();
        let metadata = &objects[0].metadata;
        let labels = metadata.labels.as_ref().unwrap();
        assert_eq!(labels[crate::engine::COMPONENT], "victoria-metrics");
        assert_eq!(labels[crate::engine::RELEASE], RELEASE);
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
