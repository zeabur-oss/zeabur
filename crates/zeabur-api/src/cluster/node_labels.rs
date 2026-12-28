//! The labels people give a node, which services choose nodes by.
//!
//! The labels that Kubernetes, K3s, RKE2 and their tools write are left out of the form, and a
//! plan keeps them. Everything is read and written as the person.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_model::kernel::dns::is_dns_subdomain;
use zeabur_plan::Write;
use zeabur_plan::json::{apply_patch, pointer};

use super::maintenance::{find_node, node_target};
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::writes::{self, ClusterWrite};

/// The domains whose labels Kubernetes and its distributions write
/// (<https://kubernetes.io/docs/reference/labels-annotations-taints/> for the first two), and that
/// of the label that keeps a node for builds, which **Who can use it** sets.
const SYSTEM: [&str; 6] = [
    "kubernetes.io",
    "k8s.io",
    "k3s.io",
    "rke2.io",
    "cattle.io",
    "builder.zeabur.com",
];

fn is_system(key: &str) -> bool {
    key.split_once('/').is_some_and(|(domain, _)| {
        SYSTEM.iter().any(|system| {
            domain
                .strip_suffix(system)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        })
    })
}

/// The labels people gave a node.
pub(super) fn of_people(labels: Option<&BTreeMap<String, String>>) -> BTreeMap<String, String> {
    labels
        .into_iter()
        .flatten()
        .filter(|(key, _)| !is_system(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Whether `text` is the name part of a key, or a value that is not empty: at most 63 letters,
/// digits, `-`, `_` and `.`, with a letter or digit at each end [labels].
///
/// [labels]: https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/#syntax-and-character-set
fn is_word(text: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric();
    text.len() <= 63
        && text.starts_with(plain)
        && text.ends_with(plain)
        && text
            .chars()
            .all(|c| plain(c) || matches!(c, '-' | '_' | '.'))
}

/// Refuses a key or value that Kubernetes does not accept for a label or a taint.
///
/// # Errors
///
/// `400` naming the key or the value.
fn checked(key: &str, value: &str) -> Result<(), ApiError> {
    let is_key = key.split_once('/').map_or_else(
        || is_word(key),
        |(domain, name)| is_dns_subdomain(domain) && is_word(name),
    );
    let wrong = if !is_key {
        format!("{key:?} is not a name")
    } else if value.is_empty() || is_word(value) {
        return Ok(());
    } else {
        format!("{value:?} is not a value")
    };
    Err(ApiError::from(Problem::new(
        Kind::BadRequest,
        format!(
            "{wrong}: use at most 63 letters, digits, -, _ and ., and begin and end with a \
             letter or digit."
        ),
    )))
}

/// A change of the labels people gave a node. It keeps every label it does not name.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NodeLabelsRequest {
    /// The labels to set, by name.
    #[serde(default)]
    pub set: BTreeMap<String, String>,
    /// The names of the labels to remove.
    #[serde(default)]
    pub remove: BTreeSet<String>,
}

/// The write that changes the labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct NodeLabelsPlan {
    /// The write; empty when the node already has the labels as asked.
    pub writes: Vec<ClusterWrite>,
}

/// The writes of a plan.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NodeLabelsApply {
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// The patch that makes `change` to `current`, every label of the node.
#[expect(
    clippy::disallowed_types,
    reason = "JSON Patch operations are raw JSON"
)]
fn patch(current: Option<&BTreeMap<String, String>>, change: &NodeLabelsRequest) -> Vec<Value> {
    let now = |key: &str| current.and_then(|labels| labels.get(key));
    let at = |key: &str| pointer(&["metadata", "labels", key]);
    let removed = change
        .remove
        .iter()
        .filter(|key| now(key).is_some() && !change.set.contains_key(*key))
        .map(|key| json!({"op": "remove", "path": at(key)}));
    let set = change
        .set
        .iter()
        .filter(|(key, value)| now(key) != Some(*value))
        .map(|(key, value)| json!({"op": "add", "path": at(key), "value": value}));
    let changes: Vec<Value> = removed.chain(set).collect();
    if changes.is_empty() {
        return changes;
    }
    let first = current.map_or_else(
        || json!({"op": "add", "path": "/metadata/labels", "value": {}}),
        |labels| json!({"op": "test", "path": "/metadata/labels", "value": labels}),
    );
    std::iter::once(first).chain(changes).collect()
}

/// Works out the write that changes the labels of the node; writes nothing.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/labels/plan", tag = "cluster",
    operation_id = "planNodeLabels", request_body = NodeLabelsRequest,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 200, body = NodeLabelsPlan),
              Problems<400>,
              Problems<403>,
              Problems<404>))]
pub(crate) async fn plan(
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(request): Json<NodeLabelsRequest>,
) -> Result<Json<NodeLabelsPlan>, ApiError> {
    for (key, value) in &request.set {
        checked(key, value)?;
    }
    if let Some(key) = request
        .set
        .keys()
        .chain(&request.remove)
        .find(|key| is_system(key))
    {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("Kubernetes and its tools use the label {key}, so it is not changed here."),
        )));
    }
    let node = find_node(cluster.as_ref(), &name).await?;
    let operations = patch(node.metadata.labels.as_ref(), &request);
    if operations.is_empty() {
        return Ok(Json(NodeLabelsPlan { writes: Vec::new() }));
    }
    let before = json!(node);
    let after = apply_patch(&before, &operations).ok();
    Ok(Json(NodeLabelsPlan {
        writes: vec![ClusterWrite::new(
            node_target(&name),
            Write::patch(node.metadata.uid.as_deref(), operations),
            Some(&before),
            after.as_ref(),
        )],
    }))
}

/// Sends the write of a plan.
#[utoipa::path(post, path = "/api/v1/cluster/nodes/{node}/labels/apply", tag = "cluster",
    operation_id = "applyNodeLabels", request_body = NodeLabelsApply,
    params(("node" = String, Path, description = "The node's name")),
    responses((status = 204, description = "The labels were changed."),
              Problems<400>,
              Problems<403>,
              Problems<409>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
    Json(apply): Json<NodeLabelsApply>,
) -> Result<axum::http::StatusCode, ApiError> {
    writes::in_scope(&apply.writes, |write| {
        let target = &write.target;
        let made = target.is("", "nodes")
            && target.name == name
            && matches!(write.write, Write::Patch { .. });
        (!made).then_some("a change of labels only patches the node")
    })?;
    writes::apply(&state, &cluster, apply.writes).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn only_the_labels_of_people_are_shown() {
        let all = labels(&[
            ("kubernetes.io/hostname", "vps-1"),
            ("node-role.kubernetes.io/etcd", "true"),
            ("p2p.k3s.cattle.io/enabled", "true"),
            ("disk", "ssd"),
            ("example.com/rack", "7"),
            ("notkubernetes.io/a", "b"),
        ]);
        assert_eq!(
            of_people(Some(&all)),
            labels(&[
                ("disk", "ssd"),
                ("example.com/rack", "7"),
                ("notkubernetes.io/a", "b")
            ])
        );
    }

    #[test]
    fn a_change_keeps_the_labels_it_does_not_name() {
        let node = labels(&[
            ("kubernetes.io/hostname", "vps-1"),
            ("disk", "hdd"),
            ("old", ""),
            ("rack", "7"),
        ]);
        let change = |set: &[(&str, &str)], remove: &[&str]| NodeLabelsRequest {
            set: labels(set),
            remove: remove.iter().map(|key| (*key).to_owned()).collect(),
        };
        let operations = patch(
            Some(&node),
            &change(&[("disk", "ssd"), ("a.io/b", "")], &["old", "gone"]),
        );
        let after = apply_patch(&json!({"metadata": {"labels": node}}), &operations).unwrap();
        assert_eq!(
            after["metadata"]["labels"],
            json!({"kubernetes.io/hostname": "vps-1", "disk": "ssd", "a.io/b": "", "rack": "7"})
        );
        let same = patch(Some(&node), &change(&[("disk", "hdd")], &["gone"]));
        assert_eq!(same, Vec::<Value>::new());
    }

    #[test]
    fn a_name_or_value_kubernetes_refuses_is_refused() {
        for (key, value) in [("disk", "ssd"), ("nvidia.com/gpu", ""), ("a_b.c-d", "1.0")] {
            assert!(checked(key, value).is_ok(), "{key}={value}");
        }
        for (key, value) in [
            ("", ""),
            ("-disk", ""),
            ("a/b/c", ""),
            ("Example.com/a", ""),
            ("disk", "a b"),
            ("disk", "."),
        ] {
            assert!(checked(key, value).is_err(), "{key}={value}");
        }
        assert!(checked(&"a".repeat(64), "").is_err());
    }
}
