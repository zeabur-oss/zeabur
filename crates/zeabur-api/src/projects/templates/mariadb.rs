//! Apply the database form's name and replication settings to the catalog's single-member
//! MariaDB. The operator's webhook requires replication exactly when there are multiple members.

#![expect(
    clippy::disallowed_types,
    reason = "the catalog renders objects of different kinds and owns their remaining fields"
)]

use serde_json::{Value, json};
use zeabur_model::kernel::dns::is_rfc1035_label;
use zeabur_model::kernel::names::DATABASE_NAME_MAX;

pub(super) fn configure(
    objects: &mut [Value],
    name: Option<&str>,
    members: Option<&str>,
) -> Result<(), String> {
    let name = name.unwrap_or("mariadb");
    if !is_rfc1035_label(name, DATABASE_NAME_MAX) {
        return Err(format!("Invalid MariaDB database name {name:?}."));
    }
    let replicas = match members.unwrap_or("1") {
        "1" => 1,
        "2" => 2,
        "3" => 3,
        _ => return Err("MariaDB needs one, two or three members.".to_owned()),
    };
    let account = format!("{name}-workload");
    let mut database_found = false;
    let mut account_found = false;
    for object in objects {
        let object_name = match object["kind"].as_str() {
            Some("MariaDB") if !database_found => {
                database_found = true;
                json_patch::merge(
                    object,
                    &json!({"spec": {
                        "replicas": replicas,
                        "replication": (replicas > 1).then(|| json!({"enabled": true})),
                        "serviceAccountName": account,
                        "rootPasswordSecretKeyRef": {"name": format!("{name}-root"), "generate": false},
                        "passwordSecretKeyRef": {"name": format!("{name}-app"), "generate": false},
                    }}),
                );
                name
            }
            Some("ServiceAccount") if !account_found => {
                account_found = true;
                &account
            }
            _ => return Err("Unexpected object in the MariaDB template.".to_owned()),
        };
        json_patch::merge(object, &json!({"metadata": {"name": object_name}}));
    }
    if !database_found || !account_found {
        return Err("The MariaDB template needs a MariaDB and a ServiceAccount.".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use zeabur_catalog::{Catalog, RenderOptions};

    use super::*;

    fn rendered() -> Vec<Value> {
        let catalog = Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0;
        catalog
            .render(
                &catalog.template("mariadb").unwrap(),
                &RenderOptions {
                    namespace: "shop",
                    inputs: &[("storage".to_owned(), "30Gi".to_owned())].into(),
                },
            )
            .unwrap()
            .objects
    }

    #[test]
    fn each_database_has_its_own_account_and_passwords() {
        for (name, members) in [("billing", 1), ("archive", 2), ("shop-db", 3)] {
            let mut objects = rendered();
            configure(&mut objects, Some(name), Some(&members.to_string())).unwrap();
            let account = objects
                .iter()
                .find(|o| o["kind"] == "ServiceAccount")
                .unwrap();
            assert_eq!(account["metadata"]["name"], format!("{name}-workload"));
            assert_eq!(account["automountServiceAccountToken"], false);
            let database = objects.iter().find(|o| o["kind"] == "MariaDB").unwrap();
            assert_eq!(database["metadata"]["name"], name);
            let spec = &database["spec"];
            assert_eq!(spec["replicas"], members);
            assert_eq!(
                spec["replication"],
                json!((members > 1).then(|| json!({"enabled": true})))
            );
            assert_eq!(spec["storage"]["size"], "30Gi");
            assert_eq!(spec["serviceAccountName"], account["metadata"]["name"]);
            assert_eq!(spec["podSecurityContext"]["runAsNonRoot"], true);
            assert!(spec["image"].as_str().unwrap().contains("@sha256:"));
            for (field, suffix) in [
                ("passwordSecretKeyRef", "app"),
                ("rootPasswordSecretKeyRef", "root"),
            ] {
                assert_eq!(
                    spec[field],
                    json!({
                        "name": format!("{name}-{suffix}"), "key": "password", "generate": false
                    })
                );
            }
        }
    }

    #[test]
    fn invalid_names_counts_and_incomplete_templates_are_refused() {
        let mut objects = rendered();
        for name in [
            "",
            "1test",
            "db-",
            "BadName",
            &"x".repeat(DATABASE_NAME_MAX + 1),
        ] {
            assert!(configure(&mut objects, Some(name), None).is_err());
        }
        for count in ["", "0", "4", "1.5"] {
            assert!(configure(&mut objects, None, Some(count)).is_err());
        }
        assert!(configure(&mut objects[..1], Some("billing"), None).is_err());
    }
}
