//! The fields of an object that other field managers own, as a server-side apply's dry run
//! finds them, and the paths kube-apiserver names them by.

#[expect(
    clippy::disallowed_types,
    reason = "a conflict names a field path into an object of any kind"
)]
use serde_json::Value;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::{
    Cluster, ClusterError, DynamicObject, FIELD_MANAGER, ObjectTarget, WriteBody, WriteRequest,
};
use zeabur_plan::FieldConflict;

use crate::error::ApiError;

/// The fields of `found` that another manager owns with another value than `body`, from a dry
/// run of an apply as `field_manager` that is not forced: kube-apiserver refuses it with `409
/// Conflict` and a `FieldManagerConflict` cause for each field [k8s-conflict-error]. None when the
/// dry run passes or fails for another reason, which the apply's own dry run reports.
///
/// [k8s-conflict-error]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apimachinery/pkg/util/managedfields/internal/conflict.go
#[expect(
    clippy::disallowed_types,
    reason = "a conflict names a field path into an object of any kind"
)]
pub(crate) async fn conflicts(
    cluster: &dyn Cluster,
    target: &ObjectTarget,
    field_manager: &'static str,
    body: &DynamicObject,
    found: Option<&DynamicObject>,
) -> Result<Vec<FieldConflict>, ApiError> {
    let body = serde_json::to_value(body)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
    let write = WriteRequest {
        target: target.clone(),
        body: if field_manager == FIELD_MANAGER {
            WriteBody::Apply(body.clone())
        } else {
            WriteBody::ApplyAs {
                field_manager,
                object: body.clone(),
                force: false,
            }
        },
        dry_run: true,
    };
    let Err(ClusterError::Status(status)) = cluster.write(&write).await else {
        return Ok(Vec::new());
    };
    // A Secret's values are not shown.
    let shown = target.kind != Secret::KIND;
    let found = found
        .filter(|_| shown)
        .and_then(|f| serde_json::to_value(f).ok());
    let body = shown.then_some(body);
    let yaml_at = |object: Option<&Value>, field: &str| {
        object
            .and_then(|o| field_value(o, field))
            .and_then(crate::writes::yaml)
    };
    Ok(status
        .causes()
        .iter()
        .filter(|c| status.code == 409 && c.reason == "FieldManagerConflict")
        .filter_map(|c| {
            let manager = conflict_manager(&c.message)?;
            Some(FieldConflict {
                field: c.field.clone(),
                now: yaml_at(found.as_ref(), &c.field),
                zeabur: yaml_at(body.as_ref(), &c.field),
                controller: zeabur_plan::fields::reapplying_tool(&manager).is_some(),
                manager,
            })
        })
        .collect())
}

/// The manager a conflict's message names, the Go-quoted string after `conflict with`, as in
/// `conflict with "kubectl" using v1` [k8s-conflict-error].
///
/// [k8s-conflict-error]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apimachinery/pkg/util/managedfields/internal/conflict.go
fn conflict_manager(message: &str) -> Option<String> {
    let quoted = message.strip_prefix("conflict with ")?;
    let mut end = None;
    let mut escaped = false;
    for (i, c) in quoted.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => {
                end = Some(i);
                break;
            }
            _ => {}
        }
    }
    serde_json::from_str(quoted.get(..=end?)?).ok()
}

/// The value at `field` of `object`, a path as kube-apiserver prints it: `.name` for a field,
/// `[key="value",…]` for the item of a list with those keys, `[="value"]` for the item of a
/// set, `[0]` for an index [smd-path]. A key an item leaves out is there with its default
/// [smd-default], as `protocol="TCP"` of a port. A field name can hold dots, as a label's does, so
/// the longest name the mapping has wins. `None` when the path is not in the object.
///
/// [smd-path]: https://github.com/kubernetes-sigs/structured-merge-diff/blob/master/fieldpath/element.go
/// [smd-default]: https://github.com/kubernetes-sigs/structured-merge-diff/blob/v6.3.0/typed/helpers.go
#[expect(
    clippy::disallowed_types,
    reason = "a conflict names a field path into an object of any kind"
)]
pub(crate) fn field_value<'a>(object: &'a Value, field: &str) -> Option<&'a Value> {
    if field.is_empty() {
        return Some(object);
    }
    if let Some(rest) = field.strip_prefix('.') {
        let map = object.as_object()?;
        let name = field_name(map, rest)?;
        return field_value(map.get(name)?, rest.get(name.len()..)?);
    }
    let rest = field.strip_prefix('[')?;
    let close = item_end(rest)?;
    let (selector, after) = (rest.get(..close)?, rest.get(close + 1..)?);
    let items = object.as_array()?;
    field_value(items.get(item_index(items, selector)?)?, after)
}

/// Takes the value at `field` out of `object`, a path as [`field_value`] reads it. A mapping or
/// list that is left empty goes too, so an apply of the rest does not claim it empty. Nothing
/// changes when the path is not in the object.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a conflict names a field path into an object of any kind"
)]
pub(crate) fn remove_field(object: &mut Value, field: &str) -> Option<()> {
    if let Some(rest) = field.strip_prefix('.') {
        let map = object.as_object_mut()?;
        let name = field_name(map, rest)?.to_owned();
        let after = rest.get(name.len()..)?;
        if after.is_empty() {
            map.remove(&name);
            return Some(());
        }
        let child = map.get_mut(&name)?;
        remove_field(child, after)?;
        let emptied = match child {
            Value::Object(o) => o.is_empty(),
            Value::Array(a) => a.is_empty(),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
        };
        if emptied {
            map.remove(&name);
        }
        return Some(());
    }
    let rest = field.strip_prefix('[')?;
    let close = item_end(rest)?;
    let (selector, after) = (rest.get(..close)?, rest.get(close + 1..)?);
    let items = object.as_array_mut()?;
    let index = item_index(items, selector)?;
    if after.is_empty() {
        items.remove(index);
        Some(())
    } else {
        remove_field(items.get_mut(index)?, after)
    }
}

/// The longest name of `map` that `rest` starts with, followed by its end or another step.
#[expect(
    clippy::disallowed_types,
    reason = "a conflict names a field path into an object of any kind"
)]
fn field_name<'a>(map: &'a serde_json::Map<String, Value>, rest: &str) -> Option<&'a str> {
    map.keys()
        .filter(|name| {
            rest.strip_prefix(name.as_str())
                .is_some_and(|after| after.is_empty() || after.starts_with(['.', '[']))
        })
        .max_by_key(|name| name.len())
        .map(String::as_str)
}

/// The index of the list item a selector names.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a conflict names a field path into an object of any kind"
)]
fn item_index(items: &[Value], selector: &str) -> Option<usize> {
    if let Some(value) = selector.strip_prefix('=') {
        let value: Value = serde_json::from_str(value).ok()?;
        items.iter().position(|i| *i == value)
    } else if let Ok(index) = selector.parse::<usize>() {
        (index < items.len()).then_some(index)
    } else {
        let keys = split_keys(selector)?;
        // `protocol` is the only key of a list in the core types with a default that is a value.
        let has = |item: &Value, key: &str, value: &Value| match item.get(key) {
            Some(own) => own == value,
            None => key == "protocol" && value == "TCP",
        };
        items
            .iter()
            .position(|i| keys.iter().all(|(k, v)| has(i, k, v)))
    }
}

/// Where the selector of a list item ends: its `]`, outside a quoted value.
fn item_end(selector: &str) -> Option<usize> {
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in selector.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ']' if !quoted => return Some(i),
            _ => {}
        }
    }
    None
}

/// The keys of a list item's selector, `name="a",port=80`.
#[expect(
    clippy::disallowed_types,
    reason = "a conflict names a field path into an object of any kind"
)]
fn split_keys(selector: &str) -> Option<Vec<(&str, Value)>> {
    let mut keys = Vec::new();
    let mut rest = selector;
    while !rest.is_empty() {
        let (key, value) = rest.split_once('=')?;
        let mut stream = serde_json::Deserializer::from_str(value).into_iter::<Value>();
        let parsed = stream.next()?.ok()?;
        let used = stream.byte_offset();
        keys.push((key, parsed));
        rest = value.get(used..)?;
        rest = rest.strip_prefix(',').unwrap_or(rest);
    }
    Some(keys)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{conflict_manager, field_value, remove_field};

    #[test]
    fn a_conflicts_field_finds_its_value_in_mappings_lists_and_dotted_names() {
        let object = json!({
            "metadata": {"labels": {"app.kubernetes.io/name": "a", "app": "b"}},
            "spec": {
                "containers": [{"name": "web", "image": "nginx"}, {"name": "x", "image": "y"}],
                "ports": [{"port": 80, "protocol": "TCP", "name": "http"}],
                "finalizers": ["one", "two"],
            },
        });
        let at = |field| field_value(&object, field).cloned();
        assert_eq!(
            at(".metadata.labels.app.kubernetes.io/name"),
            Some(json!("a"))
        );
        assert_eq!(at(".metadata.labels.app"), Some(json!("b")));
        assert_eq!(
            at(".spec.containers[name=\"web\"].image"),
            Some(json!("nginx"))
        );
        assert_eq!(
            at(".spec.ports[port=80,protocol=\"TCP\"].name"),
            Some(json!("http"))
        );
        assert_eq!(at(".spec.finalizers[=\"two\"]"), Some(json!("two")));
        assert_eq!(at(".spec.containers[1].name"), Some(json!("x")));
        assert_eq!(at(".spec.missing"), None);
    }

    /// Given a port without `protocol`, when kube-apiserver names it with the default, then it is
    /// found, and one with another protocol is not.
    #[test]
    fn a_conflicts_port_is_found_by_its_default_protocol() {
        let mut object = json!({"spec": {"ports": [
            {"port": 53, "protocol": "UDP", "name": "dns"},
            {"port": 53, "name": "dns-tcp"},
        ]}});
        let named = |protocol| format!(".spec.ports[port=53,protocol=\"{protocol}\"].name");
        assert_eq!(field_value(&object, &named("TCP")), Some(&json!("dns-tcp")));
        assert_eq!(field_value(&object, &named("UDP")), Some(&json!("dns")));
        assert_eq!(field_value(&object, &named("SCTP")), None);
        assert_eq!(remove_field(&mut object, &named("TCP")), Some(()));
        assert_eq!(object["spec"]["ports"][1], json!({"port": 53}));
    }

    #[test]
    fn a_conflicts_message_names_its_manager() {
        assert_eq!(
            conflict_manager("conflict with \"kubectl\" using v1"),
            Some("kubectl".to_owned())
        );
        assert_eq!(
            conflict_manager("conflict with \"helm-controller\""),
            Some("helm-controller".to_owned())
        );
        assert_eq!(conflict_manager("something else"), None);
    }

    #[test]
    fn a_removed_field_leaves_the_rest_and_no_empty_mapping() {
        let mut object = json!({
            "metadata": {"labels": {"app.kubernetes.io/name": "a"}},
            "spec": {"containers": [{
                "name": "web",
                "image": "nginx",
                "resources": {"limits": {"memory": "1Gi"}},
            }]},
        });
        let at = ".spec.containers[name=\"web\"].resources.limits.memory";
        assert_eq!(remove_field(&mut object, at), Some(()));
        assert_eq!(
            remove_field(&mut object, ".metadata.labels.app.kubernetes.io/name"),
            Some(())
        );
        assert_eq!(
            object,
            json!({"spec": {"containers": [{"name": "web", "image": "nginx"}]}})
        );
        assert_eq!(remove_field(&mut object, ".spec.missing"), None);
    }
}
