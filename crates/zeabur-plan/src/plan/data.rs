use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use k8s_openapi::api::core::v1::{ConfigMap, Secret};
use serde_json::{Value, json};
use zeabur_model::{LocalObjectRef, RelationKind, WorkloadKind, WorkloadRef};

use super::{ErrorKind, PlanError, Planner, error, to_json};
use crate::change::{DataEdit, DataKind, Target, Warning};
use crate::edit::edit_operations;
use crate::json::pointer;

fn set_value(edit: &DataEdit) -> Result<&str, PlanError> {
    edit.value.as_deref().ok_or_else(|| {
        error(
            ErrorKind::BadRequest,
            "missing_value",
            "Supply a value for the key.",
        )
    })
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    /// Puts the values of Secret `name` the person read into `object`'s `data`, encoded.
    ///
    /// # Errors
    ///
    /// When they were not read: the edit would be compared with an object without its keys.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn with_secret_values(
        &self,
        name: &str,
        object: &mut Value,
    ) -> Result<(), PlanError> {
        let Some(values) = self.input.reads.secret_values.get(name) else {
            return Err(error(
                ErrorKind::BadRequest,
                "secret_not_read",
                format!("Secret {name} was not read, so it cannot be changed."),
            ));
        };
        let data: serde_json::Map<String, Value> = values
            .iter()
            .map(|(key, bytes)| {
                (
                    key.clone(),
                    json!(base64::engine::general_purpose::STANDARD.encode(bytes)),
                )
            })
            .collect();
        if !data.is_empty()
            && let Some(map) = object.as_object_mut()
        {
            map.insert("data".to_owned(), Value::Object(data));
        }
        Ok(())
    }

    /// Plans `edits` to the keys of ConfigMap or Secret `name`. A set value is plain text.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn data(
        &mut self,
        kind: DataKind,
        name: &str,
        edits: &[DataEdit],
        resource_version: Option<&str>,
    ) -> Result<(), PlanError> {
        if edits.is_empty() {
            return Err(error(
                ErrorKind::BadRequest,
                "no_changes",
                "No keys to change.",
            ));
        }
        let (kind_name, plural) = match kind {
            DataKind::ConfigMap => ("ConfigMap", "configmaps"),
            DataKind::Secret => ("Secret", "secrets"),
        };
        let found = match kind {
            DataKind::ConfigMap => self
                .input
                .snapshot
                .config_map(name)
                .map(|o| (o.metadata.clone(), to_json(o))),
            DataKind::Secret => self
                .input
                .snapshot
                .secret(name)
                .map(|o| (o.metadata.clone(), to_json(o))),
        };
        let Some((meta, json_object)) = found else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_object",
                format!("There is no {kind_name} named {name}."),
            ));
        };
        if let Some(version) = resource_version {
            super::files::check_version(Some(version), meta.resource_version.as_deref())?;
        }
        Self::refuse_managed(&meta, kind_name, name)?;
        let json_object = json_object?;
        let target = Target {
            api_version: "v1".to_owned(),
            kind: kind_name.to_owned(),
            plural: plural.to_owned(),
            name: name.to_owned(),
        };
        let index = self.working(target, json_object);
        let current = self.current(index);
        for edit in edits {
            if edit.key.is_empty()
                || !edit
                    .key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            {
                return Err(error(
                    ErrorKind::BadRequest,
                    "invalid_key",
                    format!("{:?} is not a valid key.", edit.key),
                ));
            }
            if !(matches!(edit.op.as_str(), "set" | "remove")
                || kind == DataKind::Secret && edit.op == "add")
            {
                return Err(error(
                    ErrorKind::BadRequest,
                    "invalid_data_op",
                    "Use set or remove, or add for a new secret key.",
                ));
            }
            if current
                .pointer(&pointer(&["binaryData", &edit.key]))
                .is_some()
            {
                return Err(error(
                    ErrorKind::Invalid,
                    "key_in_binary_data",
                    format!("{} holds binary data; edit it as YAML.", edit.key),
                ));
            }
        }
        match kind {
            DataKind::ConfigMap => self.config_map_keys(index, name, edits)?,
            DataKind::Secret => self.secret_keys(index, name, edits)?,
        }
        self.readers(kind, name);
        Ok(())
    }

    /// A ConfigMap's key changes: the object as read with the keys changed, compared as a YAML
    /// edit is.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn config_map_keys(
        &mut self,
        index: usize,
        name: &str,
        edits: &[DataEdit],
    ) -> Result<(), PlanError> {
        let current = self.current(index);
        let mut edited = current.clone();
        let mut data = edited
            .get("data")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for edit in edits {
            if edit.op == "set" {
                let value = set_value(edit)?;
                data.insert(edit.key.clone(), json!(value));
            } else if data.remove(&edit.key).is_none() {
                return Err(error(
                    ErrorKind::NotFound,
                    "unknown_key",
                    format!("{name} has no key {}.", edit.key),
                ));
            }
        }
        if let Some(object) = edited.as_object_mut() {
            object.insert("data".to_owned(), Value::Object(data));
        }
        for operation in edit_operations(current, &edited) {
            self.patch(index, operation)?;
        }
        Ok(())
    }

    /// A Secret's key changes. Only an addition needs the existing keys.
    fn secret_keys(
        &mut self,
        index: usize,
        name: &str,
        edits: &[DataEdit],
    ) -> Result<(), PlanError> {
        self.refuse_beside_copy(index, name)?;
        let keys: BTreeSet<&String> = edits.iter().map(|e| &e.key).collect();
        self.detach_s3_keys(index, keys.into_iter())?;
        let changes = self.keys.entry(index).or_default();
        for edit in edits {
            if edit.op == "add" {
                let keys = self.input.reads.secret_values.get(name).ok_or_else(|| {
                    error(
                        ErrorKind::BadRequest,
                        "secret_not_read",
                        format!("Couldn't check the keys in {name}."),
                    )
                })?;
                if keys.contains_key(&edit.key) || changes.set.contains_key(&edit.key) {
                    return Err(error(
                        ErrorKind::Conflict,
                        "key_exists",
                        format!(
                            "{name} already has a key named {}. Choose another name.",
                            edit.key
                        ),
                    ));
                }
            }
            if edit.op == "remove" {
                changes.remove(&edit.key);
            } else {
                changes.set(&edit.key, set_value(edit)?);
            }
        }
        Ok(())
    }

    /// Notes the workloads that read ConfigMap or Secret `name`, and the restarts its new keys
    /// need.
    pub(crate) fn readers(&mut self, kind: DataKind, name: &str) {
        let object = match kind {
            DataKind::ConfigMap => LocalObjectRef::of::<ConfigMap>(name),
            DataKind::Secret => LocalObjectRef::of::<Secret>(name),
        };
        // Each reader, and whether it reads the object into its environment.
        let mut readers: BTreeMap<WorkloadRef, bool> = BTreeMap::new();
        for relation in self.evidence.relations_to(&object) {
            let environment = match relation.kind {
                RelationKind::EnvReference | RelationKind::EnvImport => true,
                RelationKind::Volume => false,
                RelationKind::ClaimTemplate
                | RelationKind::ImagePullSecret
                | RelationKind::Selector
                | RelationKind::Route
                | RelationKind::ScaleTarget
                | RelationKind::Owner
                | RelationKind::ThroughOwner
                | RelationKind::Declared => continue,
            };
            *readers.entry(relation.workload.clone()).or_default() |= environment;
        }
        let mut needs_restart = BTreeSet::new();
        let mut reloaded = BTreeSet::new();
        for (reference, reads_env) in readers {
            self.impact.insert(reference.clone());
            if matches!(reference.kind, WorkloadKind::Job | WorkloadKind::CronJob) {
                continue;
            }
            // Reloader replaces the pods of every workload that follows the object and refers to
            // it, by environment or by volume; one Zeabur saw is not running restarts nothing.
            let follows = self.input.cluster.reloader != Some(false)
                && self
                    .project
                    .services
                    .iter()
                    .find(|s| {
                        s.workload.kind == reference.kind && s.workload.name == reference.name
                    })
                    .and_then(|s| s.config_reload.as_ref())
                    .is_some_and(|r| r.follows(kind == DataKind::Secret, name));
            if follows {
                reloaded.insert(reference);
            } else if reads_env
                || self
                    .workload(&reference)
                    .ok()
                    .and_then(zeabur_graph::Workload::pod_spec)
                    .is_some_and(|spec| zeabur_graph::mounts_subpath(spec, &object))
            {
                needs_restart.insert(reference);
            }
        }
        if !reloaded.is_empty() {
            self.warnings.push(Warning::ReloaderRestarts {
                workloads: reloaded.into_iter().collect(),
                confirmed: self.input.cluster.reloader == Some(true),
            });
        }
        if !needs_restart.is_empty() {
            self.warnings.push(Warning::RestartNeeded {
                workloads: needs_restart.into_iter().collect(),
            });
        }
    }
}
