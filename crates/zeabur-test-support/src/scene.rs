//! Scenes: Kubernetes objects of one namespace, captured from a real cluster on a VM, for the API
//! tests, the demo and the web tests.
//!
//! A scene is `fixtures/scenes/<scene>/objects.yaml`, one object per YAML document. It is the
//! format of the demo's `demo-data/`, which loads through [`Scene::parse`] too. A string `now`,
//! `now-2d4h` or `now+30m` (units `d`, `h`, `m`, `s`) is a time relative to the clock the scene
//! is loaded at. A Secret lists its keys under `data` with empty values; only the count is read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::Value;
use zeabur_kube::k8s_openapi::api::apps::v1::ReplicaSet;
use zeabur_kube::k8s_openapi::api::core::v1::{Node, Secret};
use zeabur_kube::k8s_openapi::api::events::v1::Event;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_kube::{NamespaceObjects, SecretSummary};

/// Typed objects, as the in-memory cluster's `State` holds them.
#[derive(Debug, Default)]
pub struct Scene {
    /// Objects per namespace.
    pub objects: Vec<NamespaceObjects>,
    /// Events per namespace.
    pub events: BTreeMap<String, Vec<Event>>,
    /// ReplicaSets per namespace.
    pub replica_sets: BTreeMap<String, Vec<ReplicaSet>>,
    /// Nodes.
    pub nodes: Vec<Node>,
}

/// Why a scene did not load: the file, and what in it.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SceneError(String);

/// Where the scenes are: `fixtures/scenes/` of the repository.
#[must_use]
pub fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/scenes")
}

impl Scene {
    /// The scene `name`, in the namespace of the same name, with its times relative to `now`.
    ///
    /// # Errors
    ///
    /// When the file cannot be read or an object does not fit its kind.
    pub fn load(name: &str, now: Timestamp) -> Result<Self, SceneError> {
        let path = dir().join(name).join("objects.yaml");
        let source = std::fs::read_to_string(&path)
            .map_err(|error| SceneError(format!("{}: {error}", path.display())))?;
        Self::parse(&[(name, &source)], now)
    }

    /// Objects of each `(namespace, YAML)`, with their times relative to `now`. The namespace
    /// `""` holds cluster-wide objects (Nodes).
    ///
    /// # Errors
    ///
    /// When a document is not YAML or an object does not fit its kind.
    pub fn parse(files: &[(&str, &str)], now: Timestamp) -> Result<Self, SceneError> {
        let mut scene = Self::default();
        for (namespace, source) in files {
            let namespace = (*namespace).to_owned();
            let mut objects = NamespaceObjects {
                namespace: namespace.clone(),
                ..NamespaceObjects::default()
            };
            let manifests = serde_saphyr::from_multiple::<Value>(source)
                .map_err(|error| SceneError(format!("{namespace}: {error}")))?;
            for mut manifest in manifests {
                resolve_times(&mut manifest, now);
                let kind = manifest
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let typed = Typed {
                    namespace: &namespace,
                    kind: &kind,
                };
                match kind.as_str() {
                    "Deployment" => objects.deployments.push(typed.of(manifest)?),
                    "StatefulSet" => objects.stateful_sets.push(typed.of(manifest)?),
                    "DaemonSet" => objects.daemon_sets.push(typed.of(manifest)?),
                    "Job" => objects.jobs.push(typed.of(manifest)?),
                    "CronJob" => objects.cron_jobs.push(typed.of(manifest)?),
                    "Pod" => objects.pods.push(typed.of(manifest)?),
                    "Service" => objects.services.push(typed.of(manifest)?),
                    "ConfigMap" => objects.config_maps.push(typed.of(manifest)?),
                    "PersistentVolumeClaim" => {
                        objects.persistent_volume_claims.push(typed.of(manifest)?);
                    }
                    "Ingress" => objects.ingresses.push(typed.of(manifest)?),
                    "HTTPRoute" => objects.http_routes.push(typed.of(manifest)?),
                    "Secret" => {
                        let mut secret: Secret = typed.of(manifest)?;
                        let key_count = secret.data.take().map_or(0, |data| data.len());
                        objects.secrets.push(SecretSummary { secret, key_count });
                    }
                    "ReplicaSet" => scene
                        .replica_sets
                        .entry(namespace.clone())
                        .or_default()
                        .push(typed.of(manifest)?),
                    "Event" => scene
                        .events
                        .entry(namespace.clone())
                        .or_default()
                        .push(typed.of(manifest)?),
                    "Node" => scene.nodes.push(typed.of(manifest)?),
                    _ => return Err(SceneError(format!("{namespace}: unknown kind {kind}"))),
                }
            }
            if !namespace.is_empty() {
                scene.objects.push(objects);
            }
        }
        Ok(scene)
    }
}

struct Typed<'a> {
    namespace: &'a str,
    kind: &'a str,
}

impl Typed<'_> {
    fn of<T: DeserializeOwned>(&self, manifest: Value) -> Result<T, SceneError> {
        serde_json::from_value(manifest)
            .map_err(|error| SceneError(format!("{}: {}: {error}", self.namespace, self.kind)))
    }
}

/// The time `text` names, if it is `now` with an optional signed offset.
fn relative_time(text: &str, now: Timestamp) -> Option<String> {
    let rest = text.strip_prefix("now")?;
    if rest.is_empty() {
        return Some(now.to_string());
    }
    let (sign, mut rest) = match rest.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, rest.strip_prefix('+')?),
    };
    let mut seconds = 0_i64;
    while !rest.is_empty() {
        let (count, tail) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit())?);
        let mut chars = tail.chars();
        let unit = match chars.next()? {
            'd' => 86_400,
            'h' => 3_600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        seconds += count.parse::<i64>().ok()? * unit;
        rest = chars.as_str();
    }
    now.checked_add(SignedDuration::from_secs(sign * seconds))
        .ok()
        .map(|time| time.to_string())
}

fn resolve_times(value: &mut Value, now: Timestamp) {
    match value {
        Value::String(text) => {
            if let Some(time) = relative_time(text, now) {
                *text = time;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| resolve_times(item, now)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|item| resolve_times(item, now)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_times_count_from_the_clock() {
        let now: Timestamp = "2026-10-26T12:00:00Z".parse().unwrap();
        assert_eq!(
            relative_time("now", now).as_deref(),
            Some("2026-10-26T12:00:00Z")
        );
        assert_eq!(
            relative_time("now-2d4h30m", now).as_deref(),
            Some("2026-10-24T07:30:00Z")
        );
        assert_eq!(
            relative_time("now+90s", now).as_deref(),
            Some("2026-10-26T12:01:30Z")
        );
        assert_eq!(relative_time("nowhere", now), None);
        assert_eq!(relative_time("now-3w", now), None);
        assert_eq!(relative_time("2026-10-26T12:00:00Z", now), None);
    }

    #[test]
    fn times_follow_the_clock() {
        let source =
            "apiVersion: v1\nkind: Node\nmetadata:\n  name: a\n  creationTimestamp: now-1d\n";
        let created = |now: &str| {
            Scene::parse(&[("", source)], now.parse().unwrap())
                .unwrap()
                .nodes[0]
                .metadata
                .creation_timestamp
                .clone()
                .unwrap()
                .0
        };
        assert_eq!(
            created("2026-10-27T12:00:00Z").duration_since(created("2026-10-26T12:00:00Z")),
            SignedDuration::from_hours(24)
        );
    }

    #[test]
    fn every_scene_loads() {
        let now: Timestamp = "2026-12-07T09:00:00Z".parse().unwrap();
        let scenes = std::fs::read_dir(dir()).unwrap();
        for scene in scenes {
            let name = scene.unwrap().file_name().into_string().unwrap();
            Scene::load(&name, now).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }
}
