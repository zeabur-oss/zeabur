//! The keys of an S3 destination copied into a project's Secret ([`Change::CopyS3Keys`]).
//!
//! The plan writes the Secret with [`FILLED_AT_APPLY`] under the two keys and the [`Fill`] that
//! names the destination; the apply reads the destination's keys as the person and writes them.
//! A new Secret is created; an existing one gets a merge patch of the two keys and the other
//! `stringData`, labels and annotations the change gives, so its other keys are not read. Either
//! way the Secret is labelled [`LABEL`] with the destination and names its keys in [`KEYS`], so a
//! plan that changes the destination's keys can update the copy.
//!
//! [`Change::CopyS3Keys`]: crate::Change::CopyS3Keys

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use k8s_openapi::api::core::v1::Secret;
use serde_json::{Value, json};
use zeabur_model::kernel::s3::{KEYS, LABEL};

use crate::change::{CopyS3KeysChange, DataKind, FILLED_AT_APPLY, Fill, S3Keys, Target};
use crate::fields::Step;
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
        if object.get("kind").and_then(Value::as_str) != Some("Secret") {
            return Err(error(
                ErrorKind::Invalid,
                "s3_keys_not_in_secret",
                "The keys of an S3 destination go into a Secret.",
            ));
        }
        let name = object
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let keys = [access_key_id.as_str(), secret_access_key.as_str()];
        let mut given = object.clone();
        mark(&mut given, destination, &keys.join(","));
        for key in keys {
            set(&mut given, &["stringData", key], json!(FILLED_AT_APPLY));
        }
        let at = if let Some(existing) = self.input.snapshot.secret(name) {
            self.merge_copy(existing, &given, name)?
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

    /// Plans the `stringData`, labels and annotations of `given` as a merge patch of the Secret
    /// `existing`, whose other keys are not read, and answers its index.
    fn merge_copy(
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
        if self.fills.contains_key(&at) {
            return Err(error(
                ErrorKind::Invalid,
                "s3_keys_copied_twice",
                format!("Secret {name} gets the keys of two copies; plan them apart."),
            ));
        }
        let [values, labels, annotations] =
            ["/stringData", "/metadata/labels", "/metadata/annotations"].map(|pointer| {
                let mut map = given
                    .pointer(pointer)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                map.retain(|_, value| value.is_string());
                map
            });
        for key in values.keys() {
            self.claim(
                at,
                &[Step::field("data"), Step::field(key)],
                &format!("data.{key}"),
            )?;
        }
        if let Some(working) = self.objects.get_mut(at) {
            for (field, map) in [("labels", &labels), ("annotations", &annotations)] {
                for (key, value) in map {
                    set(
                        &mut working.current,
                        &["metadata", field, key],
                        value.clone(),
                    );
                }
            }
            for (key, value) in &values {
                let encoded = BASE64.encode(value.as_str().unwrap_or_default());
                set(&mut working.current, &["data", key], json!(encoded));
            }
        }
        let merge = self.merges.entry(at).or_default();
        merge.labels.extend(labels);
        merge.annotations.extend(annotations);
        merge.string_data.extend(values);
        Ok(at)
    }

    /// Drops the marks of a copy at `index` when `edited` sets or removes a copied key: those
    /// keys are the person's own from now on, so a later rotation leaves them.
    pub(crate) fn detach_s3_keys<'k>(
        &mut self,
        index: usize,
        mut edited: impl Iterator<Item = &'k String>,
    ) {
        let Some(working) = self.objects.get_mut(index) else {
            return;
        };
        let copied = working
            .current
            .pointer(&format!(
                "/metadata/annotations/{}",
                crate::json::escape(KEYS)
            ))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .split(',')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let marked = working
            .current
            .pointer(&format!("/metadata/labels/{}", crate::json::escape(LABEL)))
            .is_some();
        if !marked || !edited.any(|key| copied.contains(key)) {
            return;
        }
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
    }
}

/// Labels `object` a copy of `destination` whose keys are `keys`.
fn mark(object: &mut Value, destination: &str, keys: &str) {
    set(object, &["metadata", "labels", LABEL], json!(destination));
    set(object, &["metadata", "annotations", KEYS], json!(keys));
}

/// Sets `value` at `path` in `object`, making the maps on the way.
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
