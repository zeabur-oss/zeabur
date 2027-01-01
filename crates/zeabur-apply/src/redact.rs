//! Keeps what a Secret holds out of a problem.
//!
//! A message from kube-apiserver or a policy may quote the object, as a `422` to a patch does.
//! Values are hidden in the cluster's text before a problem
//! is made of it, so a value that is a common word changes none of Zeabur's own text.

use std::collections::BTreeMap;

use json_patch::PatchOperation;
use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_core::problem::Kind;
use zeabur_graph::manifest::HIDDEN;
use zeabur_kube::{ClusterError, ObjectTarget, WriteBody};

/// What the Secrets of a plan hold, in every form a message may quote it.
#[derive(Debug, Default)]
pub struct SecretValues(Vec<String>);

impl SecretValues {
    /// Adds the values `body` writes, when the object of `kind` in `api_version` is a Secret.
    pub fn add_written(&mut self, api_version: &str, kind: &str, body: &WriteBody) {
        if is_secret(api_version, kind) {
            written_values(body, &mut self.0);
        }
    }

    /// Adds the values `object` holds, when it is a Secret.
    #[expect(
        clippy::disallowed_types,
        reason = "an object as the plan read it, any shape"
    )]
    pub fn add_held(&mut self, api_version: &str, kind: &str, object: &Value) {
        if is_secret(api_version, kind) {
            body_values(object, &mut self.0);
        }
    }

    /// Hides each value in `text`, which came from the cluster. Values that overlap in it are
    /// hidden as one.
    pub fn hide(&self, text: &mut String) {
        let mut hidden = vec![false; text.len()];
        for value in &self.0 {
            for (at, _) in text.match_indices(value.as_str()) {
                hidden
                    .iter_mut()
                    .skip(at)
                    .take(value.len())
                    .for_each(|h| *h = true);
            }
        }
        if !hidden.contains(&true) {
            return;
        }
        let mut out = String::with_capacity(text.len());
        let mut inside = false;
        for (c, hide) in text
            .char_indices()
            .map(|(at, c)| (c, hidden.get(at) == Some(&true)))
        {
            if !hide {
                out.push(c);
            } else if !inside {
                out.push_str(HIDDEN);
            }
            inside = hide;
        }
        *text = out;
    }

    /// `error`, the answer to a write of `target`, with each value hidden in what the cluster
    /// wrote. Its code, a reason of Kubernetes' own and the object that was sent stay.
    #[must_use]
    pub fn hidden_in(&self, mut error: ClusterError, target: &ObjectTarget) -> ClusterError {
        match &mut error {
            ClusterError::Status(status) => {
                self.hide(&mut status.message);
                if Kind::from_reason(&status.reason).is_none() {
                    self.hide(&mut status.reason);
                }
                if let Some(details) = &mut status.details {
                    let sent = [
                        &target.resource.kind,
                        &target.resource.resource,
                        &target.name,
                        &target.resource.group,
                    ];
                    for text in [&mut details.kind, &mut details.name, &mut details.group] {
                        if !sent.contains(&&*text) {
                            self.hide(text);
                        }
                    }
                    for cause in &mut details.causes {
                        self.hide(&mut cause.field);
                        self.hide(&mut cause.reason);
                        self.hide(&mut cause.message);
                    }
                }
            }
            ClusterError::Transport(message) | ClusterError::Decode(message) => self.hide(message),
            ClusterError::InvalidName(_) => {}
        }
        error
    }
}

fn is_secret(api_version: &str, kind: &str) -> bool {
    api_version == "v1" && kind == "Secret"
}

/// The values `body` puts in a Secret: in a body's `data` and `stringData`, and in the value of
/// an `add`, `replace` or `test` operation on either.
fn written_values(body: &WriteBody, values: &mut Vec<String>) {
    match body {
        WriteBody::Create(object)
        | WriteBody::CreateAs { object, .. }
        | WriteBody::MergePatch(object)
        | WriteBody::Apply(object)
        | WriteBody::ApplyAs { object, .. } => body_values(object, values),
        WriteBody::JsonPatch(operations) => {
            for operation in operations {
                let (path, value) = match operation {
                    PatchOperation::Add(op) => (&op.path, &op.value),
                    PatchOperation::Replace(op) => (&op.path, &op.value),
                    PatchOperation::Test(op) => (&op.path, &op.value),
                    PatchOperation::Remove(_)
                    | PatchOperation::Move(_)
                    | PatchOperation::Copy(_) => continue,
                };
                for key in ["data", "stringData"] {
                    let Some(rest) = path
                        .as_str()
                        .strip_prefix('/')
                        .and_then(|p| p.strip_prefix(key))
                    else {
                        continue;
                    };
                    if rest.is_empty() {
                        map_values(key, value, values);
                    } else if rest.starts_with('/') {
                        item_values(key, value, values);
                    }
                }
            }
        }
        WriteBody::Delete(_) | WriteBody::EphemeralContainers(_) => {}
    }
}

/// The values of `body`'s `data` and `stringData`. Edge: a body as the plan carries and sends
/// it, any shape.
#[expect(
    clippy::disallowed_types,
    reason = "a body as the plan carries and sends it, any shape"
)]
fn body_values(body: &Value, values: &mut Vec<String>) {
    /// A Secret's `data` and `stringData` as a body holds them, any shape.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SecretMaps {
        #[serde(default)]
        data: Option<Value>,
        #[serde(default)]
        string_data: Option<Value>,
    }
    let Ok(maps) = SecretMaps::deserialize(body) else {
        return;
    };
    if let Some(data) = &maps.data {
        map_values("data", data, values);
    }
    if let Some(string_data) = &maps.string_data {
        map_values("stringData", string_data, values);
    }
}

/// The values of the `data` or `stringData` map `map`. A map that does not read as strings is
/// hidden whole: kube-apiserver refuses it, and its answer may quote any of it.
#[expect(
    clippy::disallowed_types,
    reason = "a body as the plan carries and sends it, any shape"
)]
fn map_values(key: &str, map: &Value, values: &mut Vec<String>) {
    match BTreeMap::<String, String>::deserialize(map) {
        Ok(read) => {
            for value in read.values() {
                push_value(key, value, values);
            }
        }
        Err(_) => item_values(key, map, values),
    }
}

/// One value of `data` or `stringData`: a string as it is, and each string, number and boolean
/// of another shape as its JSON text.
#[expect(
    clippy::disallowed_types,
    reason = "a body as the plan carries and sends it, any shape"
)]
fn item_values(key: &str, value: &Value, values: &mut Vec<String>) {
    match value {
        Value::String(text) => push_value(key, text, values),
        Value::Number(_) | Value::Bool(_) => push_value(key, &value.to_string(), values),
        Value::Array(items) => items.iter().for_each(|v| item_values(key, v, values)),
        Value::Object(map) => map.values().for_each(|v| item_values(key, v, values)),
        Value::Null => {}
    }
}

fn push_value(key: &str, value: &str, values: &mut Vec<String>) {
    push_text(value, values);
    if key == "data" {
        if let Some(decoded) = decode(value) {
            push_text(&decoded, values);
        }
    } else {
        values.push(encode(value));
    }
}

/// `text` as it is, and as a JSON string holds it: a refusal may quote the object as JSON, where a
/// value of several lines has `\n` for each line break.
fn push_text(text: &str, values: &mut Vec<String>) {
    values.push(text.to_owned());
    if let Ok(json) = serde_json::to_string(text) {
        let escaped = json.strip_prefix('"').and_then(|j| j.strip_suffix('"'));
        values.extend(escaped.filter(|e| *e != text).map(str::to_owned));
    }
}

fn decode(value: &str) -> Option<String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(value)
        .ok()?;
    String::from_utf8(bytes).ok()
}

fn encode(value: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(value)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn hidden(values: &[&str], text: &str) -> String {
        let mut text = text.to_owned();
        SecretValues(values.iter().map(|v| (*v).to_owned()).collect()).hide(&mut text);
        text
    }

    #[test]
    fn a_value_of_several_lines_is_hidden_where_a_refusal_quotes_it_as_json() {
        let body = json!({"stringData": {"cloud": "[default]\naws_secret_access_key=hunter22"}});
        let mut text = format!("denied: {body}");
        let mut values = SecretValues::default();
        values.add_written("v1", "Secret", &WriteBody::Create(body));
        values.hide(&mut text);
        assert!(!text.contains("hunter22"), "{text}");
    }

    #[test]
    fn values_that_overlap_leave_no_part_of_each_other() {
        for (values, text, shown) in [
            (
                &["is-hunt", "hunter22"][..],
                "is-hunter22 is weak",
                "(hidden) is weak",
            ),
            (
                &["hunter22", "hunter"],
                "hunter22 or hunter",
                "(hidden) or (hidden)",
            ),
            (&["hunter22", "hidden", "d"], "hunter22", "(hidden)"),
            (&["", "密碼"], "TOKEN 密碼 é", "TOKEN (hidden) é"),
        ] {
            assert_eq!(hidden(values, text), shown);
        }
    }
}
