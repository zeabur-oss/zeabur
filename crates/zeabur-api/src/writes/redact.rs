//! Keeps what a Secret holds out of a problem: a message from kube-apiserver or a policy may quote
//! the object, as a `422` to a patch does.

use std::collections::BTreeMap;

use json_patch::PatchOperation;
use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_core::problem::Problem;
use zeabur_kube::WriteBody;

/// `problem` with each of `values` in it hidden.
pub(crate) fn scrubbed(problem: Problem, mut values: Vec<String>) -> Problem {
    values.retain(|v| !v.is_empty());
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    if values.is_empty() {
        return problem;
    }
    let Ok(mut json) = serde_json::to_value(&problem) else {
        return problem;
    };
    scrub(&mut json, &values);
    serde_json::from_value(json).unwrap_or(problem)
}

/// Whether an object of `kind` in `api_version` is a Secret.
pub(crate) fn is_secret(api_version: &str, kind: &str) -> bool {
    api_version == "v1" && kind == "Secret"
}

/// The values `body` puts in a Secret: in a body's `data` and `stringData`, and in the value of
/// an `add`, `replace` or `test` operation on either.
pub(crate) fn written_values(body: &WriteBody, values: &mut Vec<String>) {
    match body {
        WriteBody::Create(object)
        | WriteBody::CreateAs { object, .. }
        | WriteBody::MergePatch(object)
        | WriteBody::Apply(object)
        | WriteBody::ApplyAs { object, .. } => body_values(object, values),
        WriteBody::JsonPatch(operations) => {
            for operation in operations.as_array().into_iter().flatten() {
                let (path, value) = match PatchOperation::deserialize(operation) {
                    Ok(PatchOperation::Add(op)) => (op.path, op.value),
                    Ok(PatchOperation::Replace(op)) => (op.path, op.value),
                    Ok(PatchOperation::Test(op)) => (op.path, op.value),
                    Ok(_) | Err(_) => continue,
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
                        map_values(key, &value, values);
                    } else if rest.starts_with('/') {
                        item_values(key, &value, values);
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
pub(crate) fn body_values(body: &Value, values: &mut Vec<String>) {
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

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn scrub(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(text) => scrub_text(text, secrets),
        Value::Array(items) => items.iter_mut().for_each(|v| scrub(v, secrets)),
        Value::Object(map) => map.values_mut().for_each(|v| scrub(v, secrets)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// `text` with each of `secrets` in it hidden.
pub(crate) fn scrub_text(text: &mut String, secrets: &[String]) {
    for secret in secrets {
        if text.contains(secret.as_str()) {
            *text = text.replace(secret.as_str(), zeabur_graph::manifest::HIDDEN);
        }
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
    use zeabur_core::problem::Kind;

    use super::*;

    #[test]
    fn a_value_of_several_lines_is_hidden_where_a_refusal_quotes_it_as_json() {
        let body = json!({"stringData": {"cloud": "[default]\naws_secret_access_key=hunter22"}});
        let quoted = Problem::new(Kind::PolicyDenied, format!("denied: {body}"));
        let mut values = Vec::new();
        written_values(&WriteBody::Create(body), &mut values);
        let problem = scrubbed(quoted, values);
        assert!(!problem.detail.contains("hunter22"), "{}", problem.detail);
    }
}
