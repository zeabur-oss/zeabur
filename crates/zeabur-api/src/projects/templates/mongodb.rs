//! Name the catalog's MongoDB as the database form asks. The template has no input for the name:
//! its objects and the Secret of the system users are all named after `mongodb`.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the catalog renders objects of different kinds and owns their remaining fields"
)]

use serde_json::{Value, json};
use zeabur_model::kernel::dns::is_rfc1035_label;
use zeabur_model::kernel::names::DATABASE_NAME_MAX;

pub(super) fn rename(objects: &mut [Value], name: &str) -> Result<(), String> {
    if !is_rfc1035_label(name, DATABASE_NAME_MAX) {
        return Err(format!("Invalid MongoDB database name {name:?}."));
    }
    let account = format!("{name}-workload");
    let mut found = (false, false);
    for object in objects {
        let object_name = match object["kind"].as_str() {
            Some("PerconaServerMongoDB") if !found.0 => {
                found.0 = true;
                json_patch::merge(
                    object,
                    &json!({"spec": {"secrets": {"users": format!("{name}-secrets")}}}),
                );
                object
                    .pointer_mut("/spec/replsets/0")
                    .and_then(Value::as_object_mut)
                    .ok_or("The MongoDB template needs a replica set.")?
                    .insert("serviceAccountName".to_owned(), json!(account));
                name
            }
            Some("ServiceAccount") if !found.1 => {
                found.1 = true;
                &account
            }
            _ => return Err("Unexpected object in the MongoDB template.".to_owned()),
        };
        json_patch::merge(object, &json!({"metadata": {"name": object_name}}));
    }
    if found != (true, true) {
        return Err(
            "The MongoDB template needs a PerconaServerMongoDB and a ServiceAccount.".to_owned(),
        );
    }
    Ok(())
}
