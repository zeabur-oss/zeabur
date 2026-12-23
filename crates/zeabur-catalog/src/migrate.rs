//! The one-time move of the values that Zeabur v0.3.x kept in the `catalog.zeabur.com/inputs`
//! annotation of a `HelmChart` into the person's layer of the release.
//!
//! Zeabur reads the annotation when it plans a release that still has it. The first write of the
//! release's `HelmChart` with catalog v2 does not have the annotation, so the move occurs once.
//! Only the values below move. The Secrets of the old inputs keep their names, so they need
//! nothing.
//!
//! Delete this module in the next minor release after v0.3.x.

use serde_json::{Map, Value};
use zeabur_catalog_format::values::set_path;

use crate::api::ComponentFile;

/// The annotation on a `HelmChart` that Zeabur v0.3.x wrote: a JSON object of input name to
/// value.
pub const INPUTS: &str = "catalog.zeabur.com/inputs";

/// The old inputs that move, as `(component, release, input, path)`.
const MOVED: &[(&str, &str, &str, &str)] = &[
    ("zeabur-builder", "zot", "clusterIp", "service.clusterIP"),
    ("zeabur-builder", "builder", "agentEnabled", "agent.enabled"),
    (
        "zeabur-builder",
        "builder",
        "agentProvider",
        "agent.provider",
    ),
    ("zeabur-builder", "builder", "agentModel", "agent.model"),
    ("zeabur-builder", "builder", "agentBaseUrl", "agent.baseUrl"),
    ("zeabur-builder", "builder", "agentAuth", "agent.auth"),
    (
        "velero",
        "velero",
        "bucket",
        "configuration.backupStorageLocation.0.bucket",
    ),
    (
        "velero",
        "velero",
        "s3Url",
        "configuration.backupStorageLocation.0.config.s3Url",
    ),
    (
        "velero",
        "velero",
        "region",
        "configuration.backupStorageLocation.0.config.region",
    ),
    ("velero", "velero", "fileBackup", "deployNodeAgent"),
];

/// Whether migrating the old Velero inputs would configure a backup location.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "legacy Helm inputs mix strings and booleans"
)]
pub fn has_velero_location(annotation: &str) -> bool {
    let Ok(old) = serde_json::from_str::<Map<String, Value>>(annotation) else {
        return false;
    };
    MOVED.iter().any(|(component, _, input, path)| {
        *component == "velero"
            && path.starts_with("configuration.backupStorageLocation.")
            && old.contains_key(*input)
    })
}

/// `layer`, the person's layer of `release` of `file`, with the values of `annotation` that it
/// does not set.
///
/// When a path goes through a list that `layer` does not have, the list of the catalog's layer
/// goes in first: Helm replaces a list, so the person's list holds whole items.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "chart values, whose schema the chart owns"
)]
pub fn layer(
    file: &ComponentFile,
    release: &str,
    annotation: &str,
    mut layer: Map<String, Value>,
) -> Map<String, Value> {
    let Ok(old) = serde_json::from_str::<Map<String, Value>>(annotation) else {
        return layer;
    };
    let catalog = file
        .declaration
        .release(release)
        .and_then(|r| r.helm())
        .map(|r| &r.values);
    let given = layer.clone();
    for (_, _, input, path) in MOVED
        .iter()
        .filter(|(c, r, ..)| *c == file.id && *r == release)
    {
        let Some(value) = old.get(*input) else {
            continue;
        };
        if lookup(&given, path).is_some() {
            continue;
        }
        if let Some(list) = list_path(path)
            && lookup(&layer, &list).is_none()
            && let Some(items) = catalog
                .and_then(|c| lookup(c, &list))
                .filter(|items| items.as_array().is_none_or(|a| !a.is_empty()))
                .cloned()
                .or_else(|| (file.id == "velero").then(velero_location))
        {
            let _ignored = set_path(&mut layer, &list, items);
        }
        let _ignored = set_path(&mut layer, path, value.clone());
    }
    layer
}

/// Velero's location as catalog v0.7.0 shipped it. Catalog v0.7.2 ships none, and the old inputs
/// gave only its bucket, URL and region.
#[expect(
    clippy::disallowed_types,
    reason = "chart values, whose schema the chart owns"
)]
fn velero_location() -> Value {
    serde_json::json!([{
        "name": "default",
        "annotations": {"helm.sh/resource-policy": "keep"},
        "provider": "aws",
        "default": true,
        "caCertRef": {"name": "velero-ca", "key": "ca.crt"},
        "config": {
            "region": "us-east-1",
            "s3ForcePathStyle": "true",
            "customerKeyEncryptionSecret": "velero-backup-key/key",
        },
    }])
}

/// The value at a dotted `path`, where a number indexes a list.
#[expect(
    clippy::disallowed_types,
    reason = "chart values, whose schema the chart owns"
)]
fn lookup<'a>(values: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    let mut keys = path.split('.');
    let mut node = values.get(keys.next()?)?;
    for key in keys {
        node = match node {
            Value::Object(map) => map.get(key)?,
            Value::Array(list) => list.get(key.parse::<usize>().ok()?)?,
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => return None,
        };
    }
    Some(node)
}

/// The part of `path` before its first list index: `a.b` of `a.b.0.c`.
fn list_path(path: &str) -> Option<String> {
    let keys: Vec<&str> = path.split('.').collect();
    let at = keys.iter().position(|k| k.parse::<usize>().is_ok())?;
    Some(keys.get(..at)?.join("."))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        let Value::Object(m) = value else {
            unreachable!()
        };
        m
    }

    fn file(id: &str) -> ComponentFile {
        crate::api::fixture().unwrap().components[id].clone()
    }

    #[test]
    fn zots_address_and_the_agent_settings_move_and_a_set_value_stays() {
        let builder = file("zeabur-builder");
        let zot = layer(&builder, "zot", r#"{"clusterIp":"10.43.0.7"}"#, Map::new());
        assert_eq!(
            Value::Object(zot),
            json!({"service": {"clusterIP": "10.43.0.7"}})
        );

        let annotation = json!({
            "agentEnabled": true,
            "agentProvider": "openai",
            "agentModel": "gpt-5",
            "agentBaseUrl": "https://llm.example.com",
            "agentAuth": {"secretName": "llm"}
        })
        .to_string();
        let agent = layer(
            &builder,
            "builder",
            &annotation,
            map(json!({"agent": {"model": "kept"}})),
        );
        assert_eq!(
            Value::Object(agent),
            json!({"agent": {
                "enabled": true,
                "provider": "openai",
                "model": "kept",
                "baseUrl": "https://llm.example.com",
                "auth": {"secretName": "llm"}
            }})
        );
        // A release that moves nothing, and an annotation that does not read.
        assert!(layer(&builder, "tls", &annotation, Map::new()).is_empty());
        assert!(layer(&builder, "zot", "not json", Map::new()).is_empty());
    }

    #[test]
    fn veleros_store_settings_move_into_the_whole_list_item() {
        let velero = file("velero");
        let annotation = json!({
            "bucket": "backups",
            "s3Url": "https://s3.example.com",
            "region": "eu-west-1",
            "fileBackup": true
        })
        .to_string();
        let moved = layer(&velero, "velero", &annotation, Map::new());
        let item = &moved["configuration"]["backupStorageLocation"][0];
        assert_eq!(item["bucket"], "backups");
        assert_eq!(item["config"]["s3Url"], "https://s3.example.com");
        assert_eq!(item["config"]["region"], "eu-west-1");
        assert_eq!(moved["deployNodeAgent"], true);
        // The fixed fields of the location are there, so the item passes `settings`.
        let catalog = &velero
            .declaration
            .release("velero")
            .unwrap()
            .helm()
            .unwrap();
        let mut values = catalog.values.clone();
        zeabur_catalog_format::values::merge(&mut values, moved.clone());
        assert_eq!(
            zeabur_catalog_engine::settings::problems(&catalog.settings, &values),
            Vec::new()
        );
        assert_eq!(item["provider"], "aws");
    }
}
