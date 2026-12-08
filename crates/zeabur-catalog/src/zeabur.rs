//! The objects Zeabur adds when it installs a component.
//!
//! These are the alert rules of its notifications with VictoriaMetrics, and Zeabur Proxy's
//! access to the log store with VictoriaLogs. They ship with the Zeabur version that reads them,
//! not with the catalog. [`engine::steps_of`] adds them as a last step of the component, and
//! `zeaburctl components export` prints them.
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
        include_str!("../zeabur/notification-rules.yaml"),
    ),
    ("victoria-logs", include_str!("../zeabur/proxy-logs.yaml")),
];

/// The text the files hold in place of the URL people open Zeabur at, such as in the links of
/// the notifications.
const PUBLIC_URL: &str = "ZEABUR_PUBLIC_URL";

/// The objects of `component` as text, with `public_url` in place of [`PUBLIC_URL`].
fn text(component: &str, public_url: &str) -> Option<String> {
    FILES
        .iter()
        .find(|(id, _)| *id == component)
        .map(|(_, text)| text.replace(PUBLIC_URL, public_url.trim_end_matches('/')))
}

/// The SHA-256 of `text`, hex. A written object carries it in [`SOURCE_DIGEST`], so a
/// different value means another Zeabur version or URL wrote it, and
/// [`crate::engine::holds`] writes it again.
fn digest(text: &str) -> String {
    hex::encode(Sha256::digest(text))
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

/// Where Zeabur runs, as the objects it adds name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site<'a> {
    /// The namespace Zeabur runs in, which its objects admit.
    pub namespace: &'a str,
    /// The URL people open Zeabur at, which its notifications link to; empty when not known.
    pub public_url: &'a str,
}

/// The objects Zeabur adds to `component`, labelled as the component's [`RELEASE`] step, for a
/// Zeabur at `site`; empty when it adds none.
///
/// A [`DynamicObject`] is the plan's working object. The `NetworkPolicy` is read as its typed kind
/// to put the namespace in its selectors; the `VMRule` is passed on as the file has it, with the
/// public URL in its links.
///
/// # Errors
///
/// A file does not read, which a test rules out.
#[expect(
    clippy::disallowed_types,
    reason = "the objects Zeabur adds to a component are of any kind"
)]
pub fn objects(component: &str, site: Site<'_>) -> Result<Vec<DynamicObject>, String> {
    let Some(text) = text(component, site.public_url) else {
        return Ok(Vec::new());
    };
    let digest = digest(&text);
    serde_saphyr::from_multiple::<DynamicObject>(&text)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|mut object| {
            if object
                .types
                .as_ref()
                .is_some_and(|t| t.kind == NetworkPolicy::KIND)
            {
                object = in_namespace(&object, site.namespace)?;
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
pub fn yaml(component: &str, site: Site<'_>) -> Result<String, String> {
    let mut out = String::new();
    for object in objects(component, site)? {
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

    const SITE: Site<'static> = Site {
        namespace: "zeabur",
        public_url: "https://zeabur.example.com",
    };

    #[test]
    fn every_file_reads() {
        for (component, _) in FILES {
            let objects = objects(component, SITE).unwrap();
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
            for desired in objects(component, SITE).unwrap() {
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
        let objects = objects(
            "victoria-logs",
            Site {
                namespace: "platform",
                ..SITE
            },
        )
        .unwrap();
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
    fn objects_are_labelled_as_the_components_step() {
        let objects = objects("victoria-metrics", SITE).unwrap();
        let metadata = &objects[0].metadata;
        let labels = metadata.labels.as_ref().unwrap();
        assert_eq!(labels[crate::engine::COMPONENT], "victoria-metrics");
        assert_eq!(labels[crate::engine::RELEASE], RELEASE);
        assert_eq!(
            metadata.annotations.as_ref().unwrap()[SOURCE_DIGEST],
            digest(&text("victoria-metrics", SITE.public_url).unwrap())
        );
    }

    /// vmalert-tool, from the dev shell, evaluates the rules as vmalert does.
    #[test]
    fn the_notification_rules_fire_on_the_events() {
        let rules = objects("victoria-metrics", SITE).unwrap();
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
        assert_eq!(objects("cert-manager", SITE).unwrap(), Vec::new());
        assert!(text("cert-manager", SITE.public_url).is_none());
    }
}
