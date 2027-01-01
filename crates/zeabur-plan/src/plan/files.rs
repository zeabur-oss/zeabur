use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use k8s_openapi::ByteString;
use k8s_openapi::api::core::v1::{
    ConfigMap, ConfigMapVolumeSource, PodSpec, Secret, SecretVolumeSource, Volume, VolumeMount,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde_json::json;
use zeabur_model::kernel::digest::{hex, sha256};
use zeabur_model::kernel::names::{KEPT_FILE, ORIGINAL_FILE, kept_file};
use zeabur_model::{LocalObjectRef, Message, WorkloadKind, WorkloadRef};

use super::{ErrorKind, PlanError, Planner, Words, error, to_json};
use crate::change::{DataKind, FILLED_AT_APPLY, FileContent, Fill, Target};
use crate::json::{add, list_at, read_at, remove, test};
use crate::rules::service_labels;
use crate::settings::spec_of;

fn problem(code: &str, detail: &str) -> PlanError {
    PlanError {
        words: Some(Box::new(Words {
            summary: Message::new(&format!("files.{code}")),
            fix: Message::new(&format!("files.{code}.fix")),
        })),
        ..error(ErrorKind::Invalid, code, detail)
    }
}

pub(super) fn check_version(expected: Option<&str>, actual: Option<&str>) -> Result<(), PlanError> {
    if expected.is_some_and(|v| !v.is_empty()) && expected == actual {
        return Ok(());
    }
    Err(PlanError {
        kind: ErrorKind::Conflict,
        ..problem(
            "file_changed",
            "The file changed. Reopen it before editing.",
        )
    })
}

fn mounted() -> PlanError {
    problem(
        "file_mounted",
        "Another file or disk already uses this path.",
    )
}

pub(super) fn placeholder() -> String {
    STANDARD.encode(FILLED_AT_APPLY)
}

/// The data of a kept file's object.
fn file_data<T>(content: T) -> BTreeMap<String, T> {
    BTreeMap::from([("file".to_owned(), content)])
}

impl FileContent {
    /// The bytes to write, with the same limit for both encodings.
    ///
    /// # Errors
    /// Invalid base64 or more than 1 MiB.
    pub fn bytes(&self) -> Result<Vec<u8>, PlanError> {
        let bytes = match self {
            Self::Text(text) => text.as_bytes().to_vec(),
            Self::Base64(data) => STANDARD.decode(data).map_err(|_encoding| {
                problem(
                    "file_encoding",
                    "Couldn't read the file. Check the base64 encoding.",
                )
            })?,
        };
        if bytes.len() > 1024 * 1024 {
            return Err(problem(
                "file_too_large",
                "Can't keep more than 1 MiB. Use a disk for larger files.",
            ));
        }
        Ok(bytes)
    }
}

fn file_name(workload: &WorkloadRef, container: &str, path: &str) -> Result<String, PlanError> {
    let Some(parts) = path.strip_prefix('/') else {
        return Err(problem("file_absolute", "The file path must start with /."));
    };
    if parts.split('/').any(|p| p == "..") {
        return Err(problem("file_parent", "Can't use .. in a file path."));
    }
    if path.len() > 4096
        || path.contains('\0')
        || parts
            .split('/')
            .any(|p| p.is_empty() || p == "." || p.len() > 255)
    {
        return Err(problem(
            "file_absolute",
            "Enter the full path, including the file name.",
        ));
    }
    let slug = |s: &str, n| {
        s.chars()
            .take(n)
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect::<String>()
    };
    let service = slug(&workload.name, 30);
    let file = slug(parts.rsplit('/').next().unwrap_or_default(), 19);
    let mut hash = hex(&sha256(kept_file(workload, container, path).as_bytes()));
    hash.truncate(12);
    Ok(format!(
        "{}-{}-{}",
        service.trim_matches('-'),
        file.trim_matches('-'),
        hash
    ))
}

fn source(volume: &Volume, name: &str) -> Option<bool> {
    if volume.config_map.as_ref().is_some_and(|s| s.name == name) {
        Some(false)
    } else if volume
        .secret
        .as_ref()
        .and_then(|s| s.secret_name.as_deref())
        == Some(name)
    {
        Some(true)
    } else {
        None
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "one module per change kind")]
impl Planner<'_> {
    fn file_object(
        &self,
        workload: &WorkloadRef,
        container: &str,
        path: &str,
        name: &str,
        secret: bool,
    ) -> Result<Option<super::WorkingObject>, PlanError> {
        let snapshot = self.input.snapshot;
        let found = if secret {
            snapshot.secret(name).map(|o| (&o.metadata, to_json(o)))
        } else {
            snapshot.config_map(name).map(|o| (&o.metadata, to_json(o)))
        };
        let Some((meta, object)) = found else {
            return Ok(None);
        };
        let mark = kept_file(workload, container, path);
        if meta.annotations.as_ref().and_then(|a| a.get(KEPT_FILE)) != Some(&mark)
            || !crate::made_for(meta, None, Some((crate::LABEL_SERVICE, &workload.name)))
        {
            return Err(problem(
                "file_taken",
                "Can't keep this file. Another file already uses its name in the project.",
            ));
        }
        Self::refuse_managed(meta, if secret { "Secret" } else { "ConfigMap" }, name)?;
        object.map(Some)
    }

    #[expect(
        clippy::too_many_lines,
        clippy::too_many_arguments,
        reason = "one change kind, read top to bottom"
    )]
    pub(super) fn keep_file(
        &mut self,
        workload: &WorkloadRef,
        container: &str,
        path: &str,
        content: &FileContent,
        secret: bool,
        change: usize,
        resource_version: Option<&str>,
    ) -> Result<(), PlanError> {
        let name = file_name(workload, container, path)?;
        let bytes = content.bytes()?;
        let found = self.editable_workload(workload)?;
        let target = self.container(found, workload, Some(container))?;
        let mode = self.input.reads.file_modes.get(&change).copied();
        let scratch = target.spec.volume_mounts.iter().flatten().any(|m| {
            path.strip_prefix(&m.mount_path)
                .is_some_and(|rest| rest.starts_with('/'))
        });
        let kind = if secret { "Secret" } else { "ConfigMap" };
        let existing = self.file_object(workload, container, path, &name, secret)?;
        if existing.is_some() || resource_version.is_some() {
            let metadata = existing.as_ref().map(crate::json::meta_of).transpose()?;
            check_version(
                resource_version,
                metadata
                    .as_ref()
                    .and_then(|m| m.resource_version.as_deref()),
            )?;
        }
        let (field, value) = match content {
            _ if secret => ("data", placeholder()),
            FileContent::Text(text) => ("data", text.clone()),
            FileContent::Base64(_) => ("binaryData", STANDARD.encode(&bytes)),
        };
        // Write the contents before replacing any replica.
        let warnings = self.warnings.len();
        let created = existing.is_none();
        let object_at = if let Some(object) = existing {
            let at = self.working(
                Target {
                    api_version: "v1".into(),
                    kind: kind.into(),
                    plural: if secret { "secrets" } else { "configmaps" }.into(),
                    name: name.clone(),
                },
                object,
            );
            if secret {
                self.refuse_beside_copy(at, &name)?;
                self.keys.entry(at).or_default().file = true;
            } else {
                for key in ["data", "binaryData"] {
                    let entry = format!("/{key}/file");
                    if let Some(old) = read_at::<String>(self.current(at), &entry)? {
                        self.patch(at, vec![test(&entry, json!(old)), remove(&entry)])?;
                    }
                }
                let map = format!("/{field}");
                let op = if read_at::<BTreeMap<String, String>>(self.current(at), &map)?.is_some() {
                    add(&format!("{map}/file"), json!(value))
                } else {
                    add(&map, json!({"file":value}))
                };
                self.patch(at, vec![op])?;
            }
            self.readers(
                if secret {
                    DataKind::Secret
                } else {
                    DataKind::ConfigMap
                },
                &name,
            );
            at
        } else {
            let at = self.objects.len();
            let metadata = ObjectMeta {
                name: Some(name.clone()),
                labels: Some(service_labels(&workload.name)),
                annotations: Some(BTreeMap::from([
                    (KEPT_FILE.to_owned(), kept_file(workload, container, path)),
                    (
                        ORIGINAL_FILE.to_owned(),
                        (mode.is_some() && !scratch).to_string(),
                    ),
                ])),
                ..ObjectMeta::default()
            };
            let object = match content {
                _ if secret => to_json(&Secret {
                    metadata,
                    data: Some(file_data(ByteString(FILLED_AT_APPLY.into()))),
                    ..Secret::default()
                }),
                FileContent::Text(text) => to_json(&ConfigMap {
                    metadata,
                    data: Some(file_data(text.clone())),
                    ..ConfigMap::default()
                }),
                FileContent::Base64(_) => to_json(&ConfigMap {
                    metadata,
                    binary_data: Some(file_data(ByteString(bytes))),
                    ..ConfigMap::default()
                }),
            }?;
            self.create_object(&object, change)?;
            at
        };
        if secret {
            self.fills
                .entry(object_at)
                .or_default()
                .push(Fill::KeptFile { change });
        }

        let (at, base) = self.container_slot(found, &target)?;
        let mounts = format!("{base}/volumeMounts");
        let volumes = format!("{}/volumes", spec_of(&base));
        let mounted_here = read_at::<Vec<VolumeMount>>(self.current(at), &mounts)?;
        let sources = read_at::<Vec<Volume>>(self.current(at), &volumes)?;
        let volume = |n: &str| sources.iter().flatten().find(|v| v.name == n);
        for mount in mounted_here.iter().flatten() {
            let parent = mount.mount_path.trim_end_matches('/');
            if path == parent {
                if created
                    || mount.name != name
                    || mount.sub_path.as_deref() != Some("file")
                    || volume(&name).and_then(|v| source(v, &name)) != Some(secret)
                {
                    return Err(mounted());
                }
                let reloaded = self.warnings.iter().skip(warnings).any(|warning| {
                    matches!(warning, crate::Warning::ReloaderRestarts { confirmed: true, workloads }
                        if workloads.contains(workload))
                });
                if !reloaded && !matches!(workload.kind, WorkloadKind::CronJob | WorkloadKind::Job)
                {
                    self.restart_workload(workload)?;
                }
                return Ok(());
            }
            if (path
                .strip_prefix(parent)
                .is_some_and(|s| s.starts_with('/'))
                && volume(&mount.name).is_none_or(|v| v.empty_dir.is_none()))
                || parent
                    .strip_prefix(path)
                    .is_some_and(|s| s.starts_with('/'))
            {
                return Err(mounted());
            }
        }
        if volume(&name).is_some() {
            return Err(mounted());
        }
        let mode = mode.unwrap_or(0o644);
        let volume = Volume {
            name: name.clone(),
            secret: secret.then(|| SecretVolumeSource {
                secret_name: Some(name.clone()),
                default_mode: Some(mode),
                ..SecretVolumeSource::default()
            }),
            config_map: (!secret).then(|| ConfigMapVolumeSource {
                name: name.clone(),
                default_mode: Some(mode),
                ..ConfigMapVolumeSource::default()
            }),
            ..Volume::default()
        };
        let mount = VolumeMount {
            name,
            mount_path: path.to_owned(),
            sub_path: Some("file".to_owned()),
            read_only: Some(true),
            ..VolumeMount::default()
        };
        self.patch(
            at,
            vec![
                if sources.is_some() {
                    add(&format!("{volumes}/-"), to_json(&volume)?)
                } else {
                    add(&volumes, to_json(&[volume])?)
                },
                if mounted_here.is_some() {
                    add(&format!("{mounts}/-"), to_json(&mount)?)
                } else {
                    add(&mounts, to_json(&[mount])?)
                },
            ],
        )
    }

    pub(super) fn stop_keeping_file(
        &mut self,
        workload: &WorkloadRef,
        container: &str,
        path: &str,
    ) -> Result<(), PlanError> {
        let name = file_name(workload, container, path)?;
        let found = self.editable_workload(workload)?;
        let target = self.container(found, workload, Some(container))?;
        let (at, base) = self.container_slot(found, &target)?;
        let spec = spec_of(&base);
        let mounts: Vec<VolumeMount> = list_at(self.current(at), &format!("{base}/volumeMounts"))?;
        let volumes: Vec<Volume> = list_at(self.current(at), &format!("{spec}/volumes"))?;
        let secret = volumes
            .iter()
            .find(|v| v.name == name)
            .and_then(|v| source(v, &name))
            .ok_or_else(mounted)?;
        if !mounts.iter().any(|m| {
            m.name == name && m.mount_path == path && m.sub_path.as_deref() == Some("file")
        }) {
            return Err(mounted());
        }
        let exists = self
            .file_object(workload, container, path, &name, secret)?
            .is_some();
        self.remove_volume(workload, Some(container), path)?;
        if !exists || self.input.cluster.users_unread {
            return Ok(());
        }
        let kind = if secret { "Secret" } else { "ConfigMap" };
        let object = LocalObjectRef::new("", kind, &name);
        let remaining = read_at::<PodSpec>(self.current(at), &spec)?.unwrap_or_default();
        if zeabur_graph::spec_references(&remaining, "", None)
            .iter()
            .any(|(o, ..)| o == &object)
        {
            return Ok(());
        }
        let owned = crate::owned(
            self.input.snapshot,
            &self.evidence,
            self.input.http_routes,
            workload,
        );
        if let Some((resource, _)) = owned
            .offered
            .iter()
            .find(|(r, n)| n == &name && crate::owned::kind_of(r) == kind)
        {
            self.delete(resource, &name, None)?;
            // The workload's old mount was the last reader.
            self.warnings.retain(|w| {
                !matches!(w, crate::Warning::StillUsed { target, .. }
                    if target.name == name && target.kind == kind)
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use zeabur_graph::Snapshot;

    use super::*;
    use crate::{Change, Input, Plan, PlanRequest, ServedKind, plan};

    fn snapshot() -> Snapshot {
        Snapshot {
            namespace: "shop".into(),
            deployments: vec![
                serde_json::from_value(json!({
                    "metadata":{"name":"web","namespace":"shop","uid":"web","resourceVersion":"5"},
                    "spec":{"selector":{},"template":{"spec":{"containers":[{"name":"app"}]}}}
                }))
                .unwrap(),
            ],
            ..Snapshot::default()
        }
    }

    fn keep(path: &str, content: FileContent, secret: bool) -> Change {
        Change::KeepFile {
            resource_version: None,
            workload: WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: "web".into(),
            },
            container: "app".into(),
            path: path.into(),
            content,
            secret,
        }
    }

    fn review(snapshot: &Snapshot, change: Change) -> Result<Plan, PlanError> {
        let kinds = ["ConfigMap", "Secret"].map(|kind| ServedKind {
            kind: kind.into(),
            plural: format!("{}s", kind.to_lowercase()),
            group: String::new(),
            namespaced: true,
        });
        let modes = BTreeMap::from([(0, 0o751)]);
        let mut input = Input::new(snapshot, "2026-01-01T00:00:00Z");
        input.cluster.kinds = &kinds;
        let reads = crate::Reads {
            file_modes: &modes,
            ..crate::Reads::default()
        };
        input.reads = &reads;
        plan(
            input,
            &PlanRequest {
                changes: vec![change],
            },
        )
    }

    #[test]
    fn a_script_stays_executable_and_a_foreign_name_is_refused() {
        let mut snapshot = snapshot();
        let change = keep("/start.sh", FileContent::Text("exit 0".into()), false);
        let plan = review(&snapshot, change.clone()).unwrap();
        let map = &plan.objects[0];
        let spec: PodSpec = read_at(
            plan.objects[1].after.as_ref().unwrap(),
            "/spec/template/spec",
        )
        .unwrap()
        .unwrap();
        let mount = &spec.containers[0].volume_mounts.as_ref().unwrap()[0];
        assert_eq!(mount.mount_path, "/start.sh");
        assert_eq!(mount.sub_path.as_deref(), Some("file"));
        let volume = spec.volumes.unwrap().pop().unwrap().config_map.unwrap();
        assert_eq!(volume.name, map.target.name);
        assert_eq!(volume.default_mode, Some(0o751));
        snapshot.config_maps.push(serde_json::from_value(json!({"metadata":{"name":volume.name,"labels":service_labels("web")},"data":{"file":"unrelated"}})).unwrap());
        assert_eq!(review(&snapshot, change).unwrap_err().code, "file_taken");
    }

    #[test]
    fn only_the_apply_receives_secret_bytes() {
        let change = keep("/token", FileContent::Text("private-value".into()), true);
        assert!(!format!("{change:?}").contains("private-value"));
        let answer = serde_json::to_string(&review(&snapshot(), change).unwrap()).unwrap();
        assert!(!answer.contains("private-value"));
        assert!(!answer.contains(&STANDARD.encode("private-value")));
        let invalid = keep("/token", FileContent::Base64("private-value".into()), true);
        assert!(
            !review(&snapshot(), invalid)
                .unwrap_err()
                .to_string()
                .contains("private-value")
        );
    }

    #[test]
    fn an_existing_mount_and_a_managed_service_are_refused() {
        let mut snapshot = snapshot();
        let change = keep("/app", FileContent::Text("new".into()), false);
        snapshot.deployments[0]
            .spec
            .as_mut()
            .unwrap()
            .template
            .spec
            .as_mut()
            .unwrap()
            .containers[0]
            .volume_mounts = Some(vec![VolumeMount {
            name: "disk".into(),
            mount_path: "/app".into(),
            ..Default::default()
        }]);
        assert_eq!(
            review(&snapshot, change.clone()).unwrap_err().code,
            "file_mounted"
        );
        snapshot.deployments[0].metadata.labels = Some(BTreeMap::from([(
            "app.kubernetes.io/managed-by".into(),
            "Helm".into(),
        )]));
        assert_eq!(
            review(&snapshot, change).unwrap_err().code,
            "managed_by_helm"
        );
    }

    #[test]
    fn paths_and_decoded_size_are_checked() {
        for (path, code) in [("app", "file_absolute"), ("/app/../key", "file_parent")] {
            assert_eq!(
                review(
                    &snapshot(),
                    keep(path, FileContent::Text(String::new()), false)
                )
                .unwrap_err()
                .code,
                code
            );
        }
        let content = FileContent::Base64(STANDARD.encode(vec![255; 1024 * 1024 + 1]));
        assert_eq!(
            review(&snapshot(), keep("/bin", content, true))
                .unwrap_err()
                .code,
            "file_too_large"
        );
        let plan = review(
            &snapshot(),
            keep("/bin", FileContent::Base64("/w==".into()), false),
        )
        .unwrap();
        assert_eq!(
            read_at::<String>(plan.objects[0].after.as_ref().unwrap(), "/binaryData/file")
                .unwrap()
                .as_deref(),
            Some("/w==")
        );
    }
}
