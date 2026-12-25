//! Name the catalog's object storage as its form asks, on the chosen disks. The template has no
//! inputs for them: its objects and the Secret of the administrator key have fixed names.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the catalog renders objects of different kinds and owns their remaining fields"
)]

use std::collections::BTreeMap;

use serde_json::{Value, json};
use zeabur_catalog::Rendered;
use zeabur_catalog::templates::INSTANCE_LABEL;
use zeabur_model::kernel::dns::{is_dns_subdomain, is_rfc1035_label};
use zeabur_model::kernel::names::{DATABASE_NAME_MAX, LABEL_OBJECT_STORAGE};
use zeabur_modules::merge_patch::spec_of;
use zeabur_modules::seaweedfs::writes::{StoreEdit, volume_limits};

pub(super) struct Options {
    name: String,
    class: Option<String>,
    storage: Option<String>,
}

impl Options {
    /// The form's fields that the template has no input for, and the size: the template takes at
    /// most 999Gi, because its count of volumes is another input. None for an install from the
    /// catalog, which has no `storeName`.
    pub(super) fn take(id: &str, inputs: &mut BTreeMap<String, String>) -> Option<Self> {
        if id != "seaweedfs" {
            return None;
        }
        Some(Self {
            name: inputs.remove("storeName")?,
            class: inputs.remove("storageClass"),
            storage: inputs.remove("storage"),
        })
    }

    pub(super) fn configure(self, rendered: &mut Rendered) -> Result<(), String> {
        let Self {
            name,
            class,
            storage,
        } = self;
        if !is_rfc1035_label(&name, DATABASE_NAME_MAX) {
            return Err(format!("Invalid object storage name {name:?}."));
        }
        if let Some(class) = class.as_deref().filter(|class| !is_dns_subdomain(class)) {
            return Err(format!("Invalid storage class name {class:?}."));
        }
        let account = format!("{name}-seaweedfs");
        let secret = format!("{name}-secrets");
        let mut found = (false, false);
        for object in &mut rendered.objects {
            let object_name = match object["kind"].as_str() {
                Some("Seaweed") if !found.0 => {
                    found.0 = true;
                    configure_store(object, &account, &secret)?;
                    configure_disks(object, storage.as_deref(), class.as_deref())?;
                    &name
                }
                Some("ServiceAccount") if !found.1 => {
                    found.1 = true;
                    &account
                }
                _ => return Err("Unexpected object in the SeaweedFS template.".to_owned()),
            };
            json_patch::merge(
                object,
                &json!({"metadata": {"name": object_name, "labels": {
                    (LABEL_OBJECT_STORAGE): name, (INSTANCE_LABEL): name
                }}}),
            );
        }
        let keys = std::mem::take(&mut rendered.secrets);
        let mut keys = keys.into_values();
        let (Some(key), None, (true, true)) = (keys.next(), keys.next(), found) else {
            return Err(
                "The SeaweedFS template needs a Seaweed, a ServiceAccount and one Secret."
                    .to_owned(),
            );
        };
        rendered.secrets.insert(secret, key);
        // Generated Secrets take their labels from the render, separately from the objects.
        for label in [LABEL_OBJECT_STORAGE, INSTANCE_LABEL] {
            rendered.labels.insert(label.to_owned(), name.clone());
        }
        Ok(())
    }
}

/// The store with its account and its administrator key.
fn configure_store(store: &mut Value, account: &str, secret: &str) -> Result<(), String> {
    for part in ["master", "volume", "filer", "s3"] {
        json_patch::merge(
            store,
            &json!({"spec": {(part): {"serviceAccountName": account}}}),
        );
    }
    let variables = store
        .pointer_mut("/spec/s3/env")
        .and_then(Value::as_array_mut)
        .ok_or("The SeaweedFS template needs the administrator key of its S3 gateway.")?;
    for variable in variables {
        if let Some(reference) = variable.pointer_mut("/valueFrom/secretKeyRef") {
            json_patch::merge(reference, &json!({"name": secret}));
        }
    }
    Ok(())
}

/// The store with a disk of `storage` for its files, volumes that fill it, and `class` for each
/// of its disks.
fn configure_disks(
    store: &mut Value,
    storage: Option<&str>,
    class: Option<&str>,
) -> Result<(), String> {
    let edit: StoreEdit = spec_of(store).map_err(|e| e.to_string())?;
    let requests = edit.volume.and_then(|v| v.requests);
    let offered = requests.as_ref().and_then(|r| r.get("storage")?.as_str());
    let storage = storage
        .or(offered)
        .ok_or("The SeaweedFS template needs the size of its disk.")?;
    let (size, count) =
        volume_limits(storage).ok_or_else(|| format!("Invalid storage size {storage:?}."))?;
    json_patch::merge(
        store,
        &json!({"spec": {
            "master": {"volumeSizeLimitMB": size},
            "volume": {"maxVolumeCounts": count, "requests": {"storage": storage}},
        }}),
    );
    if let Some(class) = class {
        json_patch::merge(
            store,
            &json!({"spec": {
                "master": {"persistence": {"storageClassName": class}},
                "volume": {"storageClassName": class},
                "filer": {"persistence": {"storageClassName": class}},
            }}),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use zeabur_catalog::Catalog;
    use zeabur_plan::{Change, PlanRequest, TemplateChange};

    use super::super::open;
    use super::*;
    use crate::error::ApiError;

    fn catalog() -> Catalog {
        Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0
    }

    fn opened(inputs: &[(&str, &str)]) -> Result<Vec<Change>, ApiError> {
        let request = PlanRequest {
            changes: vec![Change::Template(TemplateChange {
                record_release: false,
                display_name: None,
                edits: BTreeMap::new(),
                template: "seaweedfs".to_owned(),
                revision: String::new(),
                domain: None,
                inputs: inputs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            })],
        };
        open(&catalog(), "shop", None, request).map(|o| o.request.changes)
    }

    #[test]
    fn a_store_has_the_name_disks_account_and_administrator_key_of_its_own() {
        let changes = opened(&[
            ("storeName", "media"),
            ("storage", "20Gi"),
            ("storageClass", "ssd.fast"),
        ])
        .unwrap();
        let mut names = Vec::new();
        for change in changes {
            let Change::Create {
                object,
                yaml,
                generate,
                ..
            } = change
            else {
                panic!()
            };
            let object: Value = yaml.map_or(object, |yaml| serde_saphyr::from_str(&yaml).unwrap());
            let meta = &object["metadata"];
            assert_eq!(meta["labels"][LABEL_OBJECT_STORAGE], "media");
            assert_eq!(meta["labels"][INSTANCE_LABEL], "media");
            names.push(format!(
                "{}/{}",
                object["kind"].as_str().unwrap(),
                meta["name"].as_str().unwrap()
            ));
            match object["kind"].as_str() {
                Some("Secret") => assert_eq!(
                    generate.keys().collect::<Vec<_>>(),
                    ["access-key", "secret-key"]
                ),
                Some("Seaweed") => {
                    let spec = &object["spec"];
                    for part in ["master", "volume", "filer", "s3"] {
                        assert_eq!(spec[part]["serviceAccountName"], "media-seaweedfs");
                        assert_eq!(spec[part]["podSecurityContext"]["runAsNonRoot"], true);
                    }
                    for class in [
                        "/master/persistence/storageClassName",
                        "/volume/storageClassName",
                        "/filer/persistence/storageClassName",
                    ] {
                        assert_eq!(spec.pointer(class).unwrap(), "ssd.fast", "{class}");
                    }
                    assert_eq!(spec["volume"]["requests"]["storage"], "20Gi");
                    // 100 volumes that fill the disk, as when the disk grows.
                    assert_eq!(spec["master"]["volumeSizeLimitMB"], 204);
                    assert_eq!(spec["volume"]["maxVolumeCounts"], 100);
                    for variable in spec["s3"]["env"].as_array().unwrap() {
                        let reference = &variable["valueFrom"]["secretKeyRef"];
                        assert_eq!(reference["name"], "media-secrets");
                    }
                }
                _ => {}
            }
        }
        names.sort();
        assert_eq!(
            names,
            [
                "Seaweed/media",
                "Secret/media-secrets",
                "ServiceAccount/media-seaweedfs"
            ]
        );
    }

    #[test]
    fn a_store_can_have_more_than_the_input_of_the_template_takes() {
        assert!(opened(&[("storeName", "media"), ("storage", "4Ti")]).is_ok());
    }

    #[test]
    fn a_bad_name_class_or_size_is_refused_before_apply() {
        for inputs in [
            [("storeName", "Media"), ("storage", "20Gi")],
            [("storeName", "media"), ("storage", "big")],
            [("storeName", "media"), ("storageClass", "wrong/class")],
        ] {
            let error = opened(&inputs).unwrap_err();
            assert_eq!(
                error.0.kind,
                zeabur_core::problem::Kind::Invalid,
                "{inputs:?}"
            );
        }
    }

    #[test]
    fn an_install_from_the_catalog_keeps_the_template_names() {
        let mut inputs = BTreeMap::from([("storage".to_owned(), "20Gi".to_owned())]);
        assert!(Options::take("seaweedfs", &mut inputs).is_none());
        assert_eq!(inputs.len(), 1);
    }
}
