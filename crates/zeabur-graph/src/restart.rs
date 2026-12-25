//! Variables whose ConfigMap or Secret was written after a running pod started: see
//! [`zeabur_model::PendingRestart`] for what that does and does not tell.

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use zeabur_model::{Container, PendingRestart, Source, SourceKind};

use crate::fields::{Fields, Step};
use crate::snapshot::{ByName, name_of};

/// The writes to each ConfigMap and Secret that a variable names, read from its `managedFields`
/// once for all the variables.
#[derive(Default)]
pub(crate) struct Writes<'a>(BTreeMap<(SourceKind, &'a str), Vec<Write<'a>>>);

/// A write with its time, by one manager.
struct Write<'a> {
    at: Timestamp,
    manager: &'a str,
    /// The fields the manager owns; `None` when they do not read.
    fields: Option<Fields>,
}

impl<'a> Writes<'a> {
    fn of(&mut self, kind: SourceKind, meta: &'a ObjectMeta) -> &[Write<'a>] {
        self.0.entry((kind, name_of(meta))).or_insert_with(|| {
            meta.managed_fields
                .iter()
                .flatten()
                .filter_map(|entry| {
                    Some(Write {
                        at: entry.time.as_ref()?.0,
                        manager: entry.manager.as_deref()?,
                        fields: Fields::of(entry).ok(),
                    })
                })
                .collect()
        })
    }
}

/// The last of `writes` by a manager owning `path`. One whose fields do not read may own it, so it
/// counts.
fn last_write<'w>(writes: &'w [Write<'_>], path: &[Step]) -> Option<&'w Write<'w>> {
    writes
        .iter()
        .filter(|write| write.fields.as_ref().is_none_or(|f| f.reaches(path)))
        .max_by_key(|write| write.at)
}

/// The running pod of `pods` that started first, with its start.
fn oldest(pods: &[&Pod]) -> Option<(Timestamp, String)> {
    pods.iter()
        .filter(|pod| pod.metadata.deletion_timestamp.is_none())
        .filter_map(|pod| {
            let status = pod.status.as_ref()?;
            (status.phase.as_deref() == Some("Running"))
                .then_some(())
                .and(status.start_time.as_ref())
                .map(|t| (t.0, name_of(&pod.metadata).to_owned()))
        })
        .min_by_key(|(time, _)| *time)
}

fn written_after<'a>(
    objects: &ByName<'a>,
    writes: &mut Writes<'a>,
    source: &Source,
    started: &(Timestamp, String),
) -> Option<PendingRestart> {
    let name = source.name.as_deref()?;
    let meta = match source.kind {
        SourceKind::ConfigMap => &objects.config_map(name)?.metadata,
        SourceKind::Secret => &objects.secret(name)?.metadata,
        SourceKind::Literal
        | SourceKind::PodField
        | SourceKind::ResourceField
        | SourceKind::File => {
            return None;
        }
    };
    let mut path = vec![Step::field("data")];
    if let Some(key) = &source.key {
        path.push(Step::field(key));
    }
    let writes = writes.of(source.kind, meta);
    let last = last_write(writes, &path)
        .into_iter()
        .chain(
            source
                .key
                .as_ref()
                .filter(|_| source.kind == SourceKind::ConfigMap)
                .and_then(|key| last_write(writes, &[Step::field("binaryData"), Step::field(key)])),
        )
        .max_by_key(|write| write.at)?;
    (last.at > started.0).then(|| PendingRestart {
        written_at: last.at,
        manager: last.manager.to_owned(),
        pod: started.1.clone(),
    })
}

/// Marks the variables and imports of `containers` whose object was written after the oldest
/// running pod of `pods`, their workload's, started.
pub(crate) fn mark<'a>(
    objects: &ByName<'a>,
    writes: &mut Writes<'a>,
    pods: &[&Pod],
    containers: &mut [Container],
) {
    let Some(started) = oldest(pods) else {
        return;
    };
    for container in containers {
        for variable in &mut container.env {
            variable.pending_restart = written_after(objects, writes, &variable.source, &started);
        }
        for import in &mut container.imported_env {
            import.pending_restart = written_after(objects, writes, &import.source, &started);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Snapshot;

    /// The pod of a Deployment, controlled by `owner`, and a ConfigMap whose `mode` key was
    /// written at `config_written`.
    fn snapshot_with(config_written: &str, owner: &serde_json::Value) -> Snapshot {
        let objects = vec![
            json!({"apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": {"name": "web", "uid": "web-uid"},
                "spec": {"selector": {"matchLabels": {"app": "web"}},
                    "template": {"metadata": {"labels": {"app": "web"}},
                        "spec": {"containers": [{"name": "app", "image": "app:1",
                            "env": [{"name": "MODE", "valueFrom":
                                {"configMapKeyRef": {"name": "settings", "key": "mode"}}}],
                            "envFrom": [{"configMapRef": {"name": "settings"}}]}]}}}}),
            json!({"apiVersion": "apps/v1", "kind": "ReplicaSet",
                "metadata": {"name": "web-5d8f", "uid": "rs-uid", "ownerReferences": [
                    {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web",
                        "uid": "web-uid", "controller": true}]}}),
            json!({"apiVersion": "v1", "kind": "Pod",
                "metadata": {"name": "web-1", "labels": {"app": "web"},
                    "ownerReferences": owner},
                "spec": {"containers": [{"name": "app"}]},
                "status": {"phase": "Running", "startTime": "2026-10-01T10:00:00Z"}}),
            json!({"apiVersion": "v1", "kind": "ConfigMap",
                "metadata": {"name": "settings", "managedFields": [
                    {"manager": "kubectl-edit", "operation": "Update",
                        "time": config_written, "fieldsV1": {"f:data": {"f:mode": {}}}},
                    {"manager": "helm", "operation": "Update",
                        "time": "2026-09-01T00:00:00Z", "fieldsV1": {"f:data": {"f:other": {}}}}]},
                "data": {"mode": "on", "other": "x"}}),
        ];
        let mut snapshot = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        for object in objects {
            snapshot.insert(object).unwrap();
        }
        snapshot
    }

    fn snapshot(config_written: &str) -> Snapshot {
        snapshot_with(
            config_written,
            &json!([{"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "web-5d8f",
                "uid": "rs-uid", "controller": true}]),
        )
    }

    fn marked(snapshot: &Snapshot) -> Container {
        let project = crate::project(snapshot);
        project.services[0].containers[0].clone()
    }

    #[test]
    fn a_key_written_after_the_pod_started_waits_for_a_restart() {
        let container = marked(&snapshot("2026-10-02T08:00:00Z"));
        let pending = container.env[0].pending_restart.as_ref().unwrap();
        assert_eq!(pending.manager, "kubectl-edit");
        assert_eq!(pending.pod, "web-1");
        assert!(container.imported_env[0].pending_restart.is_some());
    }

    #[test]
    fn a_key_written_before_the_pod_started_is_in_it() {
        let container = marked(&snapshot("2026-09-30T08:00:00Z"));
        assert_eq!(container.env[0].pending_restart, None);
        assert_eq!(container.imported_env[0].pending_restart, None);
    }

    #[test]
    fn a_pod_with_the_labels_but_no_controller_waits_for_nothing() {
        let container = marked(&snapshot_with("2026-10-02T08:00:00Z", &json!([])));
        assert_eq!(container.env[0].pending_restart, None);
        assert_eq!(container.imported_env[0].pending_restart, None);
    }
}
