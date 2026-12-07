//! The checks of a release's `settings`, a JSON Schema (draft 2020-12) over the values a person
//! may set [component-format].
//!
//! Zeabur checks the keywords that the catalog's settings use: `type`, `properties`, `required`,
//! `items`, `prefixItems`, `enum` and `const`. It ignores the other keywords, so a value that this
//! check passes can still fail the chart's own schema.
//!
//! [component-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/component-format.mdx

use serde_json::{Map, Value};

/// The problems of `values` against `schema`, each as `<dotted path>: <what is wrong>`. Empty
/// when the values pass.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "the catalog's JSON Schema checks values the person owns"
)]
pub fn problems(schema: &Map<String, Value>, values: &Map<String, Value>) -> Vec<String> {
    let mut found = Vec::new();
    check(schema, &Value::Object(values.clone()), "", &mut found);
    found
}

#[expect(
    clippy::disallowed_types,
    reason = "the catalog's JSON Schema checks values the person owns"
)]
fn check(schema: &Map<String, Value>, value: &Value, at: &str, found: &mut Vec<String>) {
    let name = if at.is_empty() { "the values" } else { at };
    if let Some(want) = schema.get("const")
        && want != value
    {
        found.push(format!("{name}: must be {want}"));
        return;
    }
    if let Some(Value::Array(allowed)) = schema.get("enum")
        && !allowed.contains(value)
    {
        found.push(format!(
            "{name}: must be one of {}",
            Value::Array(allowed.clone())
        ));
        return;
    }
    if let Some(kind) = schema.get("type")
        && !type_admits(kind, value)
    {
        found.push(format!("{name}: must be of type {kind}"));
        return;
    }
    match value {
        Value::Object(fields) => {
            if let Some(Value::Array(required)) = schema.get("required") {
                for key in required.iter().filter_map(Value::as_str) {
                    if fields.get(key).is_none_or(Value::is_null) {
                        found.push(format!("{}: needs a value", join(at, key)));
                    }
                }
            }
            if let Some(Value::Object(properties)) = schema.get("properties") {
                for (key, sub) in properties {
                    if let (Some(v), Value::Object(sub)) = (fields.get(key), sub) {
                        check(sub, v, &join(at, key), found);
                    }
                }
            }
        }
        Value::Array(list) => {
            let prefix = match schema.get("prefixItems") {
                Some(Value::Array(prefix)) => prefix.as_slice(),
                _ => &[],
            };
            for (index, item) in list.iter().enumerate() {
                let sub = prefix.get(index).or_else(|| schema.get("items"));
                if let Some(Value::Object(sub)) = sub {
                    check(sub, item, &join(at, &index.to_string()), found);
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn join(at: &str, key: &str) -> String {
    if at.is_empty() {
        key.to_owned()
    } else {
        format!("{at}.{key}")
    }
}

/// Whether `value` is of the JSON Schema `type` `kind`: one name or a list of names.
#[expect(
    clippy::disallowed_types,
    reason = "the catalog's JSON Schema checks values the person owns"
)]
fn type_admits(kind: &Value, value: &Value) -> bool {
    let one = |name: &str| match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "integer" => value.as_f64().is_some_and(|n| n.fract() == 0.0),
        "null" => value.is_null(),
        _ => true,
    };
    match kind {
        Value::String(name) => one(name),
        Value::Array(names) => names.iter().filter_map(Value::as_str).any(one),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Object(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        let Value::Object(m) = value else {
            unreachable!()
        };
        m
    }

    #[test]
    fn a_required_value_inside_a_list_item_is_named_by_its_path() {
        let schema = map(json!({
            "type": "object",
            "required": ["store"],
            "properties": {"store": {"type": "array", "items": {
                "type": "object",
                "required": ["bucket"],
                "properties": {"bucket": {"type": "string"}, "provider": {"const": "aws"}}
            }}}
        }));
        assert_eq!(problems(&schema, &Map::new()), ["store: needs a value"]);
        assert_eq!(
            problems(&schema, &map(json!({"store": [{"provider": "gcp"}]}))),
            [
                "store.0.bucket: needs a value",
                "store.0.provider: must be \"aws\""
            ]
        );
        let set = map(json!({"store": [{"bucket": "b", "provider": "aws"}]}));
        assert_eq!(problems(&schema, &set), Vec::<String>::new());
    }

    #[test]
    fn a_value_of_another_type_or_outside_the_enum_is_a_problem() {
        let schema = map(json!({"properties": {
            "on": {"type": "boolean"},
            "mode": {"enum": ["a", "b"]},
            "n": {"type": ["integer", "null"]}
        }}));
        assert_eq!(
            problems(&schema, &map(json!({"on": "yes", "mode": "c", "n": 1.5}))),
            [
                "mode: must be one of [\"a\",\"b\"]",
                "n: must be of type [\"integer\",\"null\"]",
                "on: must be of type \"boolean\""
            ]
        );
        assert_eq!(
            problems(&schema, &map(json!({"on": true, "n": null}))),
            Vec::<String>::new()
        );
    }
}
