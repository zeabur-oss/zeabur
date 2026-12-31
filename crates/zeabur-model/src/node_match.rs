//! Which nodes a node selector matches, as the scheduler decides it [k8s-affinity].
//!
//! [k8s-affinity]: https://kubernetes.io/docs/concepts/scheduling-eviction/assign-pod-node/#node-affinity

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{
    Node, NodeSelector, NodeSelectorRequirement, NodeSelectorTerm, PersistentVolume,
};

/// The label that names a node's host. It can differ from the node's name.
pub const HOSTNAME: &str = "kubernetes.io/hostname";

/// Whether the node `name` with `labels` matches any one of the terms of `selector`.
#[must_use]
pub fn selector_matches(
    selector: &NodeSelector,
    labels: &BTreeMap<String, String>,
    name: &str,
) -> bool {
    selector
        .node_selector_terms
        .iter()
        .any(|term| term_matches(term, labels, name))
}

/// Whether pods on `node` can use `volume`, by the volume's required node affinity.
#[must_use]
pub fn usable_on(volume: &PersistentVolume, node: &Node) -> bool {
    let required = volume
        .spec
        .as_ref()
        .and_then(|s| s.node_affinity.as_ref()?.required.as_ref());
    required.is_none_or(|selector| {
        let empty = BTreeMap::new();
        let labels = node.metadata.labels.as_ref().unwrap_or(&empty);
        let name = node.metadata.name.as_deref().unwrap_or_default();
        selector_matches(selector, labels, name)
    })
}

/// The one host that has `volume`: every term of its required node affinity asks for that hostname
/// and no other.
#[must_use]
pub fn only_host(volume: &PersistentVolume) -> Option<&str> {
    let affinity = volume.spec.as_ref()?.node_affinity.as_ref()?;
    let mut hosts = affinity
        .required
        .as_ref()?
        .node_selector_terms
        .iter()
        .map(|term| {
            let mut expressions = term.match_expressions.iter().flatten();
            expressions.find_map(|e| match e.values.as_deref() {
                Some([only]) if e.key == HOSTNAME && e.operator == "In" => Some(only.as_str()),
                _ => None,
            })
        });
    let host = hosts.next()??;
    hosts.all(|other| other == Some(host)).then_some(host)
}

/// A term matches when it has a requirement and meets every one; an empty term matches no node.
fn term_matches(term: &NodeSelectorTerm, labels: &BTreeMap<String, String>, name: &str) -> bool {
    let expressions = term.match_expressions.as_deref().unwrap_or_default();
    let fields = term.match_fields.as_deref().unwrap_or_default();
    if expressions.is_empty() && fields.is_empty() {
        return false;
    }
    expressions
        .iter()
        .all(|r| requirement_matches(r, labels.get(&r.key).map(String::as_str)))
        && fields
            .iter()
            .all(|r| r.key == "metadata.name" && requirement_matches(r, Some(name)))
}

fn requirement_matches(requirement: &NodeSelectorRequirement, value: Option<&str>) -> bool {
    let values = requirement.values.as_deref().unwrap_or_default();
    let number = |v: Option<&str>| v.and_then(|v| v.parse::<i64>().ok());
    match requirement.operator.as_str() {
        "In" => value.is_some_and(|v| values.iter().any(|x| x == v)),
        "NotIn" => value.is_none_or(|v| values.iter().all(|x| x != v)),
        "Exists" => value.is_some(),
        "DoesNotExist" => value.is_none(),
        "Gt" | "Lt" => match (number(value), number(values.first().map(String::as_str))) {
            (Some(v), Some(bound)) if requirement.operator == "Gt" => v > bound,
            (Some(v), Some(bound)) => v < bound,
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn requirements_compare_numbers_for_gt_and_lt_and_names_for_fields() {
        let req = |op: &str, values: &[&str]| NodeSelectorRequirement {
            key: "k".to_owned(),
            operator: op.to_owned(),
            values: Some(values.iter().map(|v| (*v).to_owned()).collect()),
        };
        assert!(requirement_matches(&req("Gt", &["5"]), Some("10")));
        assert!(!requirement_matches(&req("Lt", &["5"]), Some("10")));
        assert!(!requirement_matches(&req("Gt", &["5"]), None));
        assert!(requirement_matches(&req("NotIn", &["a"]), None));
        let term: NodeSelectorTerm = serde_json::from_value(json!({"matchFields": [
            {"key": "metadata.name", "operator": "In", "values": ["vps-1"]}]}))
        .unwrap();
        assert!(term_matches(&term, &BTreeMap::new(), "vps-1"));
        assert!(!term_matches(&term, &BTreeMap::new(), "vps-3"));
        assert!(!term_matches(
            &NodeSelectorTerm::default(),
            &BTreeMap::new(),
            "vps-1"
        ));
    }
}
