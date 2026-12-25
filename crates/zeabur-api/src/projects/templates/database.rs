//! Database form fields that the catalog templates cannot express. Keep them in the
//! install annotations so rendering again preserves the chosen storage and replicas.

use std::collections::BTreeMap;

use serde_json::json;
use zeabur_catalog::templates::INSTANCE_LABEL;
use zeabur_catalog::{Encoding, Generated, Rendered};
use zeabur_model::kernel::dns::is_dns_subdomain;
use zeabur_model::kernel::names::LABEL_DATABASE;

pub(super) struct Options {
    name: String,
    storage: Storage,
    class: Option<String>,
}

enum Storage {
    Mysql,
    Mariadb(String),
    Dragonfly,
    Mongodb,
}

impl Options {
    pub(super) fn take(id: &str, inputs: &mut BTreeMap<String, String>) -> Option<Self> {
        // Only New → Database supplies databaseName. A plain template install may
        // include both name and members too, but keeps the catalog's own labels.
        if !matches!(id, "mysql" | "mariadb" | "dragonfly" | "mongodb")
            || !inputs.contains_key("members")
            || inputs.contains_key("name")
        {
            return None;
        }
        let name = inputs.remove("databaseName")?;
        let storage = match id {
            "mariadb" => Storage::Mariadb(inputs.remove("members")?),
            "mongodb" => Storage::Mongodb,
            _ => {
                inputs.insert("name".to_owned(), name.clone());
                if id == "mysql" {
                    Storage::Mysql
                } else {
                    Storage::Dragonfly
                }
            }
        };
        Some(Self {
            name,
            storage,
            class: inputs.remove("storageClass"),
        })
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the storage path differs between the rendered catalog objects"
    )]
    pub(super) fn configure(self, rendered: &mut Rendered) -> Result<(), String> {
        if let Storage::Mariadb(members) = &self.storage {
            super::mariadb::configure(&mut rendered.objects, Some(&self.name), Some(members))?;
            // The plan creates each password, refusing an existing Secret of that name.
            for suffix in ["root", "app"] {
                rendered.secrets.insert(
                    format!("{}-{suffix}", self.name),
                    BTreeMap::from([(
                        "password".to_owned(),
                        Generated {
                            bytes: 18,
                            encoding: Encoding::Base64url,
                        },
                    )]),
                );
            }
        }
        if matches!(self.storage, Storage::Mongodb) {
            super::mongodb::rename(&mut rendered.objects, &self.name)?;
        }
        if let Some(class) = self.class {
            if !is_dns_subdomain(&class) {
                return Err(format!("Invalid storage class name {class:?}."));
            }
            let (kind, path) = match self.storage {
                Storage::Mariadb(_) => ("MariaDB", "/spec/storage"),
                Storage::Mysql => ("MySQLCluster", "/spec/volumeClaimTemplates/0/spec"),
                Storage::Dragonfly => ("Dragonfly", "/spec/snapshot/persistentVolumeClaimSpec"),
                Storage::Mongodb => (
                    "PerconaServerMongoDB",
                    "/spec/replsets/0/volumeSpec/persistentVolumeClaim",
                ),
            };
            let storage = rendered
                .objects
                .iter_mut()
                .find(|object| object["kind"] == kind)
                .and_then(|object| object.pointer_mut(path))
                .filter(|spec| spec.is_object())
                .ok_or_else(|| format!("The {kind} template needs a storage specification."))?;
            json_patch::merge(storage, &json!({"storageClassName": class}));
        }
        // Generated Secrets take their labels from the render, separately from the objects.
        for key in [LABEL_DATABASE, INSTANCE_LABEL] {
            rendered.labels.insert(key.to_owned(), self.name.clone());
        }
        for object in &mut rendered.objects {
            json_patch::merge(
                object,
                &json!({"metadata": {"labels": {
                    (LABEL_DATABASE): self.name, (INSTANCE_LABEL): self.name
                }}}),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use zeabur_catalog::Catalog;
    use zeabur_plan::{Change, PlanRequest, TemplateChange};

    use super::super::{INPUTS_ANNOTATION, Value, open};
    use super::*;

    fn request(id: &str, class: &str) -> PlanRequest {
        PlanRequest {
            changes: vec![Change::Template(TemplateChange {
                record_release: false,
                display_name: None,
                edits: BTreeMap::new(),
                template: id.to_owned(),
                revision: String::new(),
                domain: None,
                inputs: [
                    ("databaseName".to_owned(), "billing".to_owned()),
                    ("members".to_owned(), "3".to_owned()),
                    ("storage".to_owned(), "31Gi".to_owned()),
                    ("storageClass".to_owned(), class.to_owned()),
                ]
                .into(),
            })],
        }
    }

    #[test]
    fn named_databases_keep_storage_members_and_generated_passwords() {
        let catalog = Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0;
        for id in ["mysql", "mariadb", "dragonfly", "mongodb"] {
            let opened = open(&catalog, "shop", None, request(id, "ssd.fast")).unwrap();
            let mut secrets = Vec::new();
            let mut found = false;
            for change in opened.request.changes {
                let Change::Create {
                    object,
                    yaml,
                    generate,
                    ..
                } = change
                else {
                    panic!()
                };
                let object: Value = yaml.map_or_else(
                    || {
                        assert_eq!(
                            generate["password"].bytes,
                            match id {
                                "mysql" => 32,
                                "dragonfly" => 24,
                                _ => 18,
                            }
                        );
                        secrets.push(object["metadata"]["name"].as_str().unwrap().to_owned());
                        object
                    },
                    |yaml| serde_saphyr::from_str(&yaml).unwrap(),
                );
                let meta = &object["metadata"];
                assert_eq!(meta["labels"][LABEL_DATABASE], "billing");
                assert_eq!(meta["labels"][INSTANCE_LABEL], "billing");
                let inputs: BTreeMap<String, String> =
                    serde_json::from_str(meta["annotations"][INPUTS_ANNOTATION].as_str().unwrap())
                        .unwrap();
                assert_eq!(inputs["storageClass"], "ssd.fast");
                let spec = &object["spec"];
                match object["kind"].as_str() {
                    Some("MySQLCluster") => {
                        let volume = &spec["volumeClaimTemplates"][0]["spec"];
                        assert_eq!(volume["storageClassName"], "ssd.fast");
                        assert_eq!(volume["resources"]["requests"]["storage"], "31Gi");
                        assert_eq!(meta["annotations"]["zeabur.com/app-secret"], "billing-app");
                    }
                    Some("Dragonfly") => {
                        assert!(spec.get("image").is_none());
                        let volume = &spec["snapshot"]["persistentVolumeClaimSpec"];
                        assert_eq!(volume["storageClassName"], "ssd.fast");
                        assert_eq!(volume["resources"]["requests"]["storage"], "31Gi");
                        assert_eq!(
                            spec["authentication"]["passwordFromSecret"]["name"],
                            "billing-auth"
                        );
                    }
                    Some("MariaDB") => {
                        assert_eq!(spec["storage"]["storageClassName"], "ssd.fast");
                        assert_eq!(spec["storage"]["size"], "31Gi");
                        assert_eq!(spec["replication"]["enabled"], true);
                        assert_eq!(spec["passwordSecretKeyRef"]["generate"], false);
                    }
                    Some("PerconaServerMongoDB") => {
                        let replset = &spec["replsets"][0];
                        let volume = &replset["volumeSpec"]["persistentVolumeClaim"];
                        assert_eq!(volume["storageClassName"], "ssd.fast");
                        assert_eq!(volume["resources"]["requests"]["storage"], "31Gi");
                        assert_eq!(replset["size"], 3);
                        assert_eq!(replset["serviceAccountName"], "billing-workload");
                        assert_eq!(spec["secrets"]["users"], "billing-secrets");
                    }
                    Some("ServiceAccount") if id == "mongodb" => {
                        assert_eq!(meta["name"], "billing-workload");
                        continue;
                    }
                    _ => continue,
                }
                assert_eq!(meta["name"], "billing");
                if id != "mongodb" {
                    assert_eq!(spec["replicas"], 3);
                }
                found = true;
            }
            assert!(found);
            // The operator makes the passwords of a MongoDB.
            let expected: &[&str] = match id {
                "mongodb" => &[],
                "dragonfly" => &["billing-auth"],
                "mariadb" => &["billing-app", "billing-root"],
                _ => &["billing-app"],
            };
            assert_eq!(secrets, expected);
        }
    }

    #[test]
    fn a_regular_catalog_install_keeps_its_inputs() {
        let mut inputs = BTreeMap::from([
            ("name".to_owned(), "billing".to_owned()),
            ("members".to_owned(), "3".to_owned()),
        ]);
        let original = inputs.clone();
        assert!(Options::take("mysql", &mut inputs).is_none());
        assert_eq!(inputs, original);
    }

    #[test]
    fn invalid_storage_class_is_refused_before_apply() {
        let catalog = Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0;
        let error = open(&catalog, "shop", None, request("mysql", "wrong/class")).unwrap_err();
        assert_eq!(error.0.kind, zeabur_core::problem::Kind::Invalid);
    }
}
