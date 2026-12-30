//! `cargo xtask capture-scene`: one namespace's objects, read with kubectl, written as a scene in
//! `fixtures/scenes/<scene>/objects.yaml` (the format is in `zeabur_test_support::scene`).

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::output::say;
use crate::process::{Cmd, QUICK};

/// The kinds a scene holds, in the order they are written.
const KINDS: [&str; 6] = [
    "deployments.apps",
    "replicasets.apps",
    "pods",
    "services",
    "configmaps",
    "events.events.k8s.io",
];

#[derive(Deserialize)]
struct List {
    items: Vec<Object>,
}

/// An object of any kind: its metadata typed, the rest as it came.
#[derive(Deserialize, Serialize)]
struct Object {
    kind: String,
    metadata: ObjectMeta,
    #[serde(flatten)]
    rest: serde_json::Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    server_version: ServerVersion,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServerVersion {
    git_version: String,
}

/// `scene.yaml`. `description` is written as a YAML string, whatever lines and signs it has.
fn about(description: &str, kubernetes: &str, captured: Timestamp) -> Result<String, String> {
    #[derive(Serialize)]
    struct Description<'a> {
        description: &'a str,
    }
    let description =
        serde_saphyr::to_string(&Description { description }).map_err(|e| e.to_string())?;
    Ok(format!(
        "{}\n\
         # kubectl get of the namespace, read by `cargo xtask capture-scene` on a VM.\n\
         # kube-apiserver keeps Events about an hour (--event-ttl), so capture again soon\n\
         # after the steps in make.sh, or the Events are gone.\n\
         kubernetes: {kubernetes}\n\
         captured: {}\n",
        description.trim_end(),
        captured.strftime("%Y-%m-%d"),
    ))
}

/// Reads the namespace `name` from the current kubeconfig context and writes it as the scene of
/// the same name. Times become offsets from now.
pub(crate) fn capture(name: &str, description: &str) -> Result<(), String> {
    let since_epoch = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let captured = i64::try_from(since_epoch.as_secs())
        .ok()
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
        .ok_or("the clock is out of range")?;
    let mut documents = Vec::new();
    for kind in KINDS {
        let json = Cmd::new("kubectl", QUICK)
            .args(["get", kind, "-n", name, "-o", "json"])
            .read()?;
        let list: List = serde_json::from_str(&json).map_err(|e| format!("{kind}: {e}"))?;
        let mut items = list.items;
        items.retain(|item| !is_cluster_default(item));
        items.sort_by(|a, b| a.metadata.name.cmp(&b.metadata.name));
        for mut item in items {
            strip(&mut item.metadata);
            let mut item = serde_json::to_value(item).map_err(|e| e.to_string())?;
            relative(&mut item, captured);
            documents.push(item);
        }
    }
    let version: Version = serde_json::from_str(
        &Cmd::new("kubectl", QUICK)
            .args(["version", "-o", "json"])
            .read()?,
    )
    .map_err(|e| e.to_string())?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/scenes")
        .join(name);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let yaml = serde_saphyr::to_string_multiple(&documents).map_err(|e| e.to_string())?;
    write(&dir.join("objects.yaml"), &yaml)?;
    write(
        &dir.join("scene.yaml"),
        &about(description, &version.server_version.git_version, captured)?,
    )?;
    say(&format!("{} objects in {}", documents.len(), dir.display()));
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The ConfigMap `kube-root-ca.crt` that every namespace gets.
fn is_cluster_default(item: &Object) -> bool {
    item.kind == "ConfigMap" && item.metadata.name.as_deref() == Some("kube-root-ca.crt")
}

/// Drops what the API server sets on every object and no test reads.
fn strip(metadata: &mut ObjectMeta) {
    metadata.managed_fields = None;
    metadata.resource_version = None;
    if let Some(annotations) = &mut metadata.annotations {
        annotations.remove("kubectl.kubernetes.io/last-applied-configuration");
    }
}

/// Every RFC 3339 time in `value` as an offset from `captured`.
fn relative(value: &mut Value, captured: Timestamp) {
    match value {
        Value::String(text) => {
            if let Ok(at) = text.parse::<Timestamp>() {
                *text = offset(at, captured);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| relative(item, captured)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|item| relative(item, captured)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// `at` as an offset from `captured`, as `zeabur_test_support::scene` reads it: `now-1h2m3s`.
fn offset(at: Timestamp, captured: Timestamp) -> String {
    let seconds = captured.duration_since(at).as_secs();
    let (sign, mut left) = if seconds < 0 {
        ('+', -seconds)
    } else {
        ('-', seconds)
    };
    if left == 0 {
        return "now".to_owned();
    }
    let parts: String = [('d', 86_400), ('h', 3_600), ('m', 60), ('s', 1)]
        .into_iter()
        .filter_map(|(unit, size)| {
            let count = left / size;
            left %= size;
            (count > 0).then(|| format!("{count}{unit}"))
        })
        .collect();
    format!("now{sign}{parts}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_description_reads_back_as_it_was_given() {
        let captured: Timestamp = "2026-12-07T09:00:00Z".parse().unwrap();
        for description in [
            "One line.",
            "Two lines:\nthe second # is not a comment.",
            "A line, an empty one,\n\n  and an indented one.\n",
        ] {
            let yaml = about(description, "v1.37.4+k3s1", captured).unwrap();
            let read: Value = serde_saphyr::from_str(&yaml).unwrap();
            assert_eq!(read["description"], description, "{yaml}");
            assert_eq!(read["kubernetes"], "v1.37.4+k3s1", "{yaml}");
        }
    }

    #[test]
    fn a_time_is_an_offset_from_the_capture() {
        let captured: Timestamp = "2026-12-07T09:00:00Z".parse().unwrap();
        let at = |text: &str| offset(text.parse().unwrap(), captured);
        assert_eq!(at("2026-12-07T09:00:00Z"), "now");
        assert_eq!(at("2026-12-05T07:58:57Z"), "now-2d1h1m3s");
        assert_eq!(at("2026-12-07T09:00:30Z"), "now+30s");
    }
}
