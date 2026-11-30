//! The keys of an S3 destination copied into a project's Secret ([`Change::CopyS3Keys`]).
//!
//! The plan writes the Secret with [`FILLED_AT_APPLY`] under the two keys and the [`Fill`] that
//! names the destination; the apply reads the destination's keys as the person and writes them.
//! A new Secret is created; an existing one gets a merge patch of the two keys and the other
//! `stringData` the change gives, so its other keys are not read. Either way the Secret is
//! labelled [`LABEL`] with the destination and names its keys in [`KEYS`], so a plan that changes
//! the destination's keys can update the copy.
//!
//! [`Change::CopyS3Keys`]: crate::Change::CopyS3Keys

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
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
        let named = keys.join(",");
        let at = if let Some(existing) = self.input.snapshot.secret(name) {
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
            let mut values: Vec<(String, String)> = object
                .get("stringData")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter(|(key, _)| !keys.contains(&key.as_str()))
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect();
            values.extend(keys.map(|key| (key.to_owned(), FILLED_AT_APPLY.to_owned())));
            let edited = self.merges.get(&at).map(|m| &m.data);
            if values
                .iter()
                .any(|(key, _)| edited.is_some_and(|data| data.contains_key(key)))
            {
                return Err(copied_and_edited(name));
            }
            for (key, _) in &values {
                self.claim(
                    at,
                    &[Step::field("data"), Step::field(key)],
                    &format!("data.{key}"),
                )?;
            }
            if let Some(working) = self.objects.get_mut(at) {
                mark(&mut working.current, destination, &named);
                for (key, value) in &values {
                    set(
                        &mut working.current,
                        &["data", key],
                        json!(BASE64.encode(value)),
                    );
                }
            }
            let merge = self.merges.entry(at).or_default();
            merge.labels.insert(LABEL.to_owned(), json!(destination));
            merge.annotations.insert(KEYS.to_owned(), json!(named));
            merge
                .string_data
                .extend(values.into_iter().map(|(key, value)| (key, json!(value))));
            at
        } else {
            let mut object = object.clone();
            mark(&mut object, destination, &named);
            for key in keys {
                set(&mut object, &["stringData", key], json!(FILLED_AT_APPLY));
            }
            self.create_object(&object, index)?;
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

    /// Drops the marks of a copy at `index` when `edited` sets or removes a copied key: those
    /// keys are the person's own from now on, so a later rotation leaves them.
    ///
    /// # Errors
    ///
    /// When the request also copies keys into the Secret: the copy would overwrite the edit.
    pub(crate) fn detach_s3_keys<'k>(
        &mut self,
        index: usize,
        mut edited: impl Iterator<Item = &'k String>,
    ) -> Result<(), PlanError> {
        let copying = matches!(self.fills.get(&index), Some(Fill::S3Keys(_)));
        let Some(working) = self.objects.get_mut(index) else {
            return Ok(());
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
            return Ok(());
        }
        if copying {
            return Err(copied_and_edited(&working.target.name));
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
        Ok(())
    }
}

fn copied_and_edited(name: &str) -> PlanError {
    error(
        ErrorKind::Invalid,
        "s3_keys_copied_and_edited",
        format!("Secret {name} gets an S3 destination's keys and edits to them; plan them apart."),
    )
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
