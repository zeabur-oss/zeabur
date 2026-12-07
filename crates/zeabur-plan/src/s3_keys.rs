//! The keys of an S3 destination copied into a project's Secret ([`Change::CopyS3Keys`]).
//!
//! The change gives the whole Secret: its name, labels, `type` and `stringData`, nothing else.
//! The labels let a form mark the copy as its own, such as a database's `zeabur.com/database`. The
//! plan writes it with [`FILLED_AT_APPLY`] under the two keys and the [`Fill`] that names the
//! destination; the apply reads the destination's keys as the person and writes them. A new
//! Secret is created; an existing one that no tool manages gets a merge patch of that
//! `stringData` and the marks, and keeps the keys it does not name, unread. The copy is the only
//! change of its Secret in a plan. Either way the Secret is labelled [`LABEL`] with the
//! destination and names its keys in [`KEYS`], so a plan that changes the destination's keys can
//! update the copy.
//!
//! [`Change::CopyS3Keys`]: crate::Change::CopyS3Keys

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use k8s_openapi::api::core::v1::Secret;
use serde_json::{Value, json};
use zeabur_model::kernel::s3::{KEYS, LABEL};

use crate::change::{CopyS3KeysChange, DataKind, FILLED_AT_APPLY, Fill, S3Keys, Target};
use crate::fields::Step;
use crate::json::meta_of;
use crate::plan::{ErrorKind, PlanError, Planner, error, to_json};

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    /// Plans `copy`, the change at `index`.
    pub(crate) fn copy_s3_keys(
        &mut self,
        copy: &CopyS3KeysChange,
        index: usize,
    ) -> Result<(), PlanError> {
        let CopyS3KeysChange {
            destination,
            object,
            access_key_id,
            secret_access_key,
        } = copy;
        whole_secret(object)?;
        let name = meta_of(object).name.unwrap_or_default();
        let name = name.as_str();
        let keys = [access_key_id.as_str(), secret_access_key.as_str()];
        let mut given = object.clone();
        mark(&mut given, destination, &keys.join(","));
        for key in keys {
            set(&mut given, &["stringData", key], json!(FILLED_AT_APPLY));
        }
        let at = if let Some(existing) = self.input.snapshot.secret(name) {
            self.copy_into(existing, &given, name)?
        } else {
            self.create_object(&given, index)?;
            self.objects.len().saturating_sub(1)
        };
        self.fills.insert(
            at,
            Fill::S3Keys(S3Keys {
                destination: destination.clone(),
                access_key_id: access_key_id.clone(),
                secret_access_key: secret_access_key.clone(),
            }),
        );
        self.readers(DataKind::Secret, name);
        Ok(())
    }

    /// Plans `given` as a merge patch of the Secret `existing`, and answers its index.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn copy_into(
        &mut self,
        existing: &Secret,
        given: &Value,
        name: &str,
    ) -> Result<usize, PlanError> {
        Self::refuse_managed(&existing.metadata, "Secret", name)?;
        let target = Target {
            api_version: "v1".to_owned(),
            kind: "Secret".to_owned(),
            plural: "secrets".to_owned(),
            name: name.to_owned(),
        };
        let at = self.working(target, to_json(existing)?);
        if self.merges.contains_key(&at) || self.fills.contains_key(&at) {
            return Err(not_alone(name));
        }
        let [values, labels, annotations] =
            ["/stringData", "/metadata/labels", "/metadata/annotations"].map(|pointer| {
                given
                    .pointer(pointer)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default()
            });
        for key in values.keys() {
            self.claim(
                at,
                &[Step::field("data"), Step::field(key)],
                &format!("data.{key}"),
            )?;
        }
        for key in labels.keys().filter(|key| *key != LABEL) {
            self.claim(
                at,
                &[
                    Step::field("metadata"),
                    Step::field("labels"),
                    Step::field(key),
                ],
                &format!("metadata.labels.{key}"),
            )?;
        }
        self.claim_marks(at)?;
        if let Some(working) = self.objects.get_mut(at) {
            for (key, value) in &values {
                let encoded = BASE64.encode(value.as_str().unwrap_or_default());
                set(&mut working.current, &["data", key], json!(encoded));
            }
            for (field, map) in [("labels", &labels), ("annotations", &annotations)] {
                for (key, value) in map {
                    set(
                        &mut working.current,
                        &["metadata", field, key],
                        value.clone(),
                    );
                }
            }
        }
        self.merges.insert(
            at,
            crate::plan::Merge {
                string_data: values,
                labels,
                annotations,
                ..crate::plan::Merge::default()
            },
        );
        Ok(at)
    }

    /// Refuses a key change of the Secret at `index` when a copy writes it in this plan.
    pub(crate) fn refuse_beside_copy(&self, index: usize, name: &str) -> Result<(), PlanError> {
        if self.fills.contains_key(&index) {
            return Err(not_alone(name));
        }
        Ok(())
    }

    /// Drops the marks of a copy at `index` when `edited` sets or removes a copied key: those
    /// keys are the person's own from now on, so a later rotation leaves them.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn detach_s3_keys<'k>(
        &mut self,
        index: usize,
        mut edited: impl Iterator<Item = &'k String>,
    ) -> Result<(), PlanError> {
        let Some(working) = self.objects.get(index) else {
            return Ok(());
        };
        let meta = meta_of(&working.current);
        let copied = meta
            .annotations
            .as_ref()
            .and_then(|a| a.get(KEYS))
            .map_or("", String::as_str)
            .split(',')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let marked = meta.labels.as_ref().is_some_and(|l| l.contains_key(LABEL));
        if !marked || !edited.any(|key| copied.contains(key)) {
            return Ok(());
        }
        self.claim_marks(index)?;
        let Some(working) = self.objects.get_mut(index) else {
            return Ok(());
        };
        for field in ["labels", "annotations"] {
            if let Some(map) = working
                .current
                .pointer_mut(&format!("/metadata/{field}"))
                .and_then(Value::as_object_mut)
            {
                map.remove(if field == "labels" { LABEL } else { KEYS });
            }
        }
        let merge = self.merges.entry(index).or_default();
        merge.labels.insert(LABEL.to_owned(), Value::Null);
        merge.annotations.insert(KEYS.to_owned(), Value::Null);
        Ok(())
    }

    /// Claims the marks of the Secret at `index`, which a copy sets and a detach removes.
    fn claim_marks(&mut self, index: usize) -> Result<(), PlanError> {
        for (field, key) in [("labels", LABEL), ("annotations", KEYS)] {
            self.claim(
                index,
                &[
                    Step::field("metadata"),
                    Step::field(field),
                    Step::field(key),
                ],
                &format!("metadata.{field}.{key}"),
            )?;
        }
        Ok(())
    }
}

/// Labels `object` a copy of `destination` whose keys are `keys`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn mark(object: &mut Value, destination: &str, keys: &str) {
    set(object, &["metadata", "labels", LABEL], json!(destination));
    set(object, &["metadata", "annotations", KEYS], json!(keys));
}

/// Sets `value` at `path` in `object`, making the maps on the way.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn set(object: &mut Value, path: &[&str], value: Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut at = object;
    for key in parents {
        let Some(map) = at.as_object_mut() else {
            return;
        };
        at = map.entry((*key).to_owned()).or_insert_with(|| json!({}));
    }
    if let Some(map) = at.as_object_mut() {
        map.insert((*last).to_owned(), value);
    }
}

/// Refuses `object` unless it is a whole Secret a copy may write: a name, string labels, `type`
/// and string `stringData`.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn whole_secret(object: &Value) -> Result<(), PlanError> {
    let refused = || {
        error(
            ErrorKind::Invalid,
            "s3_keys_not_whole_secret",
            "The keys of an S3 destination go into a Secret given by its name, labels, type \
             and stringData only.",
        )
    };
    let Some(fields) = object.as_object() else {
        return Err(refused());
    };
    let known = fields.keys().all(|key| {
        ["apiVersion", "kind", "metadata", "type", "stringData"].contains(&key.as_str())
    });
    let strings = |map: Option<&Value>| {
        map.is_none_or(|map| {
            map.as_object()
                .is_some_and(|map| map.values().all(Value::is_string))
        })
    };
    let named = object
        .get("metadata")
        .and_then(Value::as_object)
        .is_some_and(|meta| {
            meta.keys()
                .all(|key| ["name", "namespace", "labels"].contains(&key.as_str()))
                && strings(meta.get("labels"))
        });
    let strings = strings(object.get("stringData"));
    if fields.get("kind").and_then(Value::as_str) != Some("Secret") || !known || !named || !strings
    {
        return Err(refused());
    }
    Ok(())
}

fn not_alone(name: &str) -> PlanError {
    error(
        ErrorKind::Invalid,
        "s3_keys_not_alone",
        format!(
            "A copy of S3 keys is the only change of Secret {name} in a plan; plan them apart."
        ),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_graph::Snapshot;

    use crate::{Change, CopyS3KeysChange, Input, PlanRequest, plan};

    fn copy_into(secret: &Value, object: Value) -> Result<crate::Plan, crate::PlanError> {
        let secret = serde_json::from_value(secret.clone()).unwrap_or_default();
        let snapshot = Snapshot {
            namespace: "shop".to_owned(),
            secrets: vec![secret],
            ..Snapshot::default()
        };
        plan(
            Input::new(&snapshot, "2026-12-01T00:00:00Z"),
            &PlanRequest {
                changes: vec![Change::CopyS3Keys(CopyS3KeysChange {
                    destination: "r2".to_owned(),
                    object,
                    access_key_id: "ACCESS_KEY_ID".to_owned(),
                    secret_access_key: "ACCESS_SECRET_KEY".to_owned(),
                })],
            },
        )
    }

    fn backups() -> Value {
        json!({"apiVersion": "v1", "kind": "Secret", "metadata": {"name": "backups"},
            "type": "Opaque", "stringData": {"RESTIC_PASSWORD": "pw"}})
    }

    fn existing() -> Value {
        json!({"apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": "backups", "namespace": "shop"}})
    }

    /// A copy gives the whole Secret: labels, annotations or `data` of its own are refused.
    #[test]
    fn a_copy_gives_only_a_name_labels_type_and_string_data() {
        for (pointer, value) in [
            ("/metadata/labels", json!({"app": 1})),
            ("/metadata/annotations", json!({"note": "x"})),
            ("/data", json!({"REGION": "ZXU="})),
        ] {
            let mut object = backups();
            let (parent, field) = pointer.rsplit_once('/').unwrap_or_default();
            object
                .pointer_mut(if parent.is_empty() { "" } else { parent })
                .and_then(Value::as_object_mut)
                .unwrap()
                .insert(field.to_owned(), value);
            let refused = copy_into(&existing(), object).unwrap_err();
            assert_eq!(refused.code, "s3_keys_not_whole_secret", "{pointer}");
        }
    }

    /// A database's form labels the copy as its own.
    #[test]
    fn a_copy_keeps_the_labels_it_gives() {
        let mut object = backups();
        object["metadata"]["labels"] = json!({"zeabur.com/database": "pg"});
        let plan = copy_into(&existing(), object).unwrap();
        assert!(
            serde_json::to_string(&plan)
                .unwrap()
                .contains("zeabur.com/database"),
            "{plan:?}"
        );
    }

    /// A Secret that Helm manages is refused as a whole: Helm would put its keys back.
    #[test]
    fn a_secret_a_tool_manages_is_refused() {
        let mut secret = existing();
        secret["metadata"]["labels"] = json!({"app.kubernetes.io/managed-by": "Helm"});
        let refused = copy_into(&secret, backups()).unwrap_err();
        assert_eq!(
            refused.managed_by,
            Some(zeabur_model::adapters::provenance::Tool::Helm),
            "{refused:?}"
        );
    }

    /// The marks of a copy that Helm owns on the Secret are claimed, so the copy is refused:
    /// Helm would put them back.
    #[test]
    fn a_mark_a_tool_owns_is_refused() {
        let mut secret = existing();
        secret["metadata"]["managedFields"] = json!([{"manager": "helm", "operation": "Update",
            "apiVersion": "v1", "fieldsType": "FieldsV1",
            "fieldsV1": {"f:metadata": {"f:labels": {"f:zeabur.com/s3-destination": {}}}}}]);
        let refused = copy_into(&secret, backups()).unwrap_err();
        assert_eq!(refused.code, "field_managed_by_tool", "{refused:?}");
    }

    /// A label the copy gives that Helm owns on the Secret is refused: Helm would put it back.
    #[test]
    fn a_given_label_a_tool_owns_is_refused() {
        let mut secret = existing();
        secret["metadata"]["managedFields"] = json!([{"manager": "helm", "operation": "Update",
            "apiVersion": "v1", "fieldsType": "FieldsV1",
            "fieldsV1": {"f:metadata": {"f:labels": {"f:zeabur.com/database": {}}}}}]);
        let mut object = backups();
        object["metadata"]["labels"] = json!({"zeabur.com/database": "pg"});
        let refused = copy_into(&secret, object).unwrap_err();
        assert_eq!(refused.code, "field_managed_by_tool", "{refused:?}");
    }

    /// Typing into a copied key drops the marks; when Helm owns one, the edit is refused.
    #[test]
    fn a_detach_of_a_mark_a_tool_owns_is_refused() {
        let mut secret = existing();
        secret["metadata"]["labels"] = json!({"zeabur.com/s3-destination": "r2"});
        secret["metadata"]["annotations"] =
            json!({"zeabur.com/s3-destination-keys": "ACCESS_KEY_ID,ACCESS_SECRET_KEY"});
        secret["metadata"]["managedFields"] = json!([{"manager": "helm", "operation": "Update",
            "apiVersion": "v1", "fieldsType": "FieldsV1",
            "fieldsV1": {"f:metadata": {"f:labels": {"f:zeabur.com/s3-destination": {}}}}}]);
        let snapshot = Snapshot {
            namespace: "shop".to_owned(),
            secrets: vec![serde_json::from_value(secret).unwrap_or_default()],
            ..Snapshot::default()
        };
        let typed = PlanRequest {
            changes: vec![Change::Data {
                kind: crate::DataKind::Secret,
                name: "backups".to_owned(),
                changes: vec![crate::DataEdit {
                    op: "set".to_owned(),
                    key: "ACCESS_KEY_ID".to_owned(),
                    value: Some("mine".to_owned()),
                }],
            }],
        };
        let refused = plan(Input::new(&snapshot, "2026-12-01T00:00:00Z"), &typed).unwrap_err();
        assert_eq!(refused.code, "field_managed_by_tool", "{refused:?}");
    }

    /// Typing into a copied key drops the marks; the values of the Secret's other keys stay out
    /// of the plan.
    #[test]
    fn a_detach_plan_does_not_show_the_values_of_the_other_keys() {
        let mut secret = existing();
        secret["metadata"]["labels"] = json!({"zeabur.com/s3-destination": "r2"});
        secret["metadata"]["annotations"] =
            json!({"zeabur.com/s3-destination-keys": "ACCESS_KEY_ID,ACCESS_SECRET_KEY"});
        secret["data"] = json!({
            "ACCESS_KEY_ID": "QUtJQQ==",
            "ACCESS_SECRET_KEY": "c2VjcmV0",
            "RESTIC_PASSWORD": "cmVzdGljLXBhc3N3b3JkLTQyMQ=="
        });
        let snapshot = Snapshot {
            namespace: "shop".to_owned(),
            secrets: vec![serde_json::from_value(secret).unwrap()],
            ..Snapshot::default()
        };
        let typed = PlanRequest {
            changes: vec![Change::Data {
                kind: crate::DataKind::Secret,
                name: "backups".to_owned(),
                changes: vec![crate::DataEdit {
                    op: "set".to_owned(),
                    key: "ACCESS_KEY_ID".to_owned(),
                    value: Some("mine".to_owned()),
                }],
            }],
        };
        let planned = plan(Input::new(&snapshot, "2026-12-01T00:00:00Z"), &typed).unwrap();
        let shown = serde_json::to_string(&planned).unwrap();
        assert!(shown.contains("s3-destination"), "the marks go: {shown}");
        for hidden in [
            "restic-password-421",
            "cmVzdGljLXBhc3N3b3JkLTQyMQ",
            "c2VjcmV0",
        ] {
            assert!(!shown.contains(hidden), "{hidden} is in {shown}");
        }
    }
}
