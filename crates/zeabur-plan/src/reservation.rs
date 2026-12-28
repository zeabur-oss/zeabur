//! Keeping a node for chosen services or for builds: a taint on the node, and a toleration on what
//! may use it [dedicated-nodes].
//!
//! The taint is `dedicated=<node>` for services and [`BUILDS`] for builds. Zeabur adds and removes
//! only these two: those of other tools, such as `nvidia.com/gpu`, stay, and what may use the node
//! gets a toleration for each that would keep it off.
//!
//! A node for builds also has a label of the same name, and the values of Zeabur Builder select it
//! [build-nodes].
//!
//! [dedicated-nodes]: https://kubernetes.io/docs/concepts/scheduling-eviction/taint-and-toleration/#example-use-cases
//! [build-nodes]: https://github.com/zeabur-oss/builder/blob/main/docs/builds/build-nodes.mdx

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{Taint, Toleration};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use zeabur_model::tolerations::{restricts, tolerated, toleration_lists, toleration_of};

use crate::json::{ReadError, pointer, read_at, test};

#[expect(clippy::disallowed_types, reason = "a JSON Patch operation is JSON")]
type PatchOperation = Value;

/// The key of the taint Zeabur writes.
pub const DEDICATED: &str = "dedicated";

/// The key of the label and of the taint of a node for builds; the value is `true`.
pub const BUILDS: &str = "builder.zeabur.com/builds";

const ON: &str = "true";

/// What may start on a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Every service.
    All,
    /// The services with a toleration for [`own_taint`].
    Chosen,
    /// Builds.
    Builds,
}

/// The longest value of a taint, as of a label.
const MAX_VALUE: usize = 63;

/// The taint that reserves the node `name`: `dedicated=<name>`, or with its `uid` when the name is
/// too long for a value.
#[must_use]
pub fn own_taint(name: &str, uid: &str) -> Taint {
    let value = if name.len() <= MAX_VALUE { name } else { uid };
    Taint {
        key: DEDICATED.to_owned(),
        value: Some(value.to_owned()),
        effect: "NoSchedule".to_owned(),
        ..Taint::default()
    }
}

/// The taint of a node for builds.
#[must_use]
pub fn builds_taint() -> Taint {
    Taint {
        key: BUILDS.to_owned(),
        value: Some(ON.to_owned()),
        effect: "NoSchedule".to_owned(),
        ..Taint::default()
    }
}

/// Whether a node with `taints` takes only builds.
#[must_use]
pub fn is_for_builds(taints: &[Taint]) -> bool {
    let builds = builds_taint();
    taints.iter().any(|t| reserves(t, &builds))
}

/// Whether Zeabur Builder's node selector picks a node with `labels`.
#[must_use]
pub fn has_builds_label(labels: Option<&BTreeMap<String, String>>) -> bool {
    labels.is_some_and(|l| l.get(BUILDS).is_some_and(|value| value == ON))
}

/// Whether `taint` reserves the node: it is `own`, with an effect that keeps pods off.
#[must_use]
pub fn reserves(taint: &Taint, own: &Taint) -> bool {
    restricts(taint) && taint.key == own.key && taint.value == own.value
}

/// `taints` with the one that `now` needs, and without the other of the two Zeabur writes; `own`
/// is the node's [`own_taint`]. `keep_builds` leaves the taint for builds, which another tool set.
#[must_use]
pub fn taints_for(taints: &[Taint], own: &Taint, now: Use, keep_builds: bool) -> Vec<Taint> {
    let builds = builds_taint();
    let (wanted, own_goes, builds_go) = match now {
        Use::All => (None, true, !keep_builds),
        Use::Chosen => (Some(own), false, !keep_builds),
        Use::Builds => (Some(&builds), true, false),
    };
    let missing = wanted.filter(|w| !taints.iter().any(|t| reserves(t, w)));
    taints
        .iter()
        .filter(|t| !(own_goes && reserves(t, own) || builds_go && reserves(t, &builds)))
        .chain(missing)
        .cloned()
        .collect()
}

/// The patch that gives the node `node`, as read, the taints `taints`, and the label of a node for
/// builds or not; `None` when it is so already.
///
/// Refused when the node was replaced, or its spec or
/// that label changed.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn change_node(node: &Value, taints: &[Taint], builds: bool) -> Option<Vec<PatchOperation>> {
    let current: Vec<Taint> = read_at(node, "/spec/taints").ok()?.unwrap_or_default();
    let labels: Option<BTreeMap<String, String>> = read_at(node, "/metadata/labels").ok()?;
    let relabel = has_builds_label(labels.as_ref()) != builds;
    if current == taints && !relabel {
        return None;
    }
    let mut out = Vec::new();
    if let Some(uid) = node.pointer("/metadata/uid") {
        out.push(test("/metadata/uid", uid.clone()));
    }
    if relabel {
        let at = pointer(&["metadata", "labels", BUILDS]);
        match labels.as_ref().map(|l| l.get(BUILDS)) {
            Some(Some(value)) => out.push(test(&at, json!(value))),
            Some(None) => {}
            None => out.push(json!({"op": "add", "path": "/metadata/labels", "value": {}})),
        }
        out.push(if builds {
            json!({"op": "add", "path": at, "value": ON})
        } else {
            json!({"op": "remove", "path": at})
        });
    }
    if current == taints {
        return Some(out);
    }
    match node.pointer("/spec") {
        Some(spec) => {
            out.push(test("/spec", spec.clone()));
            out.push(if taints.is_empty() {
                json!({"op": "remove", "path": "/spec/taints"})
            } else {
                json!({"op": "add", "path": "/spec/taints", "value": taints})
            });
        }
        None => out.push(json!({"op": "add", "path": "/spec", "value": {"taints": taints}})),
    }
    Some(out)
}

/// Whether the values of Zeabur Builder send every build to a node for builds.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "Helm values, whose schema the chart owns"
)]
pub fn selects_build_nodes(node_selector: Option<&Value>) -> bool {
    let labels: Option<BTreeMap<String, String>> =
        node_selector.and_then(|v| Deserialize::deserialize(v).ok());
    has_builds_label(labels.as_ref())
}

/// A label besides [`BUILDS`] that the values of Zeabur Builder select and a node with `labels`
/// does not have, as `key=value`: with it, no build starts there.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "Helm values, whose schema the chart owns"
)]
pub fn missing_build_label(
    node_selector: Option<&Value>,
    labels: Option<&BTreeMap<String, String>>,
) -> Option<String> {
    let selected: BTreeMap<String, String> =
        node_selector.and_then(|v| Deserialize::deserialize(v).ok())?;
    selected
        .iter()
        .filter(|(key, _)| *key != BUILDS)
        .find(|(key, value)| labels.and_then(|l| l.get(*key)) != Some(value))
        .map(|(key, value)| format!("{key}={value}"))
}

/// The values of Zeabur Builder, `values`, that send every build to a node for builds, or no
/// longer.
///
/// `node` is the taints of a node that builds are sent to: they get a toleration for each. Without
/// it, only the toleration for [`BUILDS`] goes. Those for taints of other tools stay, as on
/// services: an administrator may have set them before.
///
/// # Errors
///
/// `builds.tolerations` is no list of tolerations.
#[expect(
    clippy::disallowed_types,
    reason = "Helm values, whose schema the chart owns"
)]
pub fn with_build_nodes(
    values: Map<String, Value>,
    node: Option<&[Taint]>,
) -> Result<Map<String, Value>, ReadError> {
    const SELECTOR: &str = "/builds/nodeSelector";
    const TOLERATIONS: &str = "/builds/tolerations";
    let mut out = Value::Object(values);
    let mut selector: BTreeMap<String, String> = read_at(&out, SELECTOR)?.unwrap_or_default();
    let list: Vec<Toleration> = read_at(&out, TOLERATIONS)?.unwrap_or_default();
    let list = if let Some(taints) = node {
        selector.insert(BUILDS.to_owned(), ON.to_owned());
        adjusted(&list, &[], taints)
    } else {
        selector.remove(BUILDS);
        adjusted(&list, &[builds_taint()], &[])
    };
    let selector = if selector.is_empty() {
        Value::Null
    } else {
        json!(selector)
    };
    set(&mut out, SELECTOR, selector);
    set(&mut out, TOLERATIONS, json!(list));
    let builds: Option<BTreeMap<String, Value>> = read_at(&out, "/builds")?;
    if builds.is_some_and(|b| b.is_empty()) {
        set(&mut out, "/builds", Value::Null);
    }
    if let Value::Object(values) = out {
        Ok(values)
    } else {
        Ok(Map::new())
    }
}

/// Whether pods with `lists` of tolerations may run on a node with `taints`.
#[must_use]
pub fn admitted(lists: &[Vec<Toleration>], taints: &[Taint]) -> bool {
    !lists.is_empty()
        && lists.iter().all(|list| {
            taints
                .iter()
                .filter(|t| restricts(t))
                .all(|taint| tolerated(list, taint))
        })
}

/// `list` without the tolerations made for `drop`, and first in it one for each of `taints` that
/// restricts and that it does not match yet.
#[must_use]
pub fn adjusted(list: &[Toleration], drop: &[Taint], taints: &[Taint]) -> Vec<Toleration> {
    let made_for = |t: &Toleration, taint: &Taint| {
        t.key.as_deref() == Some(taint.key.as_str())
            && (t.operator.as_deref() == Some("Exists")
                || t.value.as_deref().unwrap_or_default()
                    == taint.value.as_deref().unwrap_or_default())
    };
    let kept: Vec<Toleration> = list
        .iter()
        .filter(|t| !drop.iter().any(|taint| made_for(t, taint)))
        .cloned()
        .collect();
    taints
        .iter()
        .filter(|taint| restricts(taint) && !tolerated(&kept, taint))
        .map(toleration_of)
        .chain(kept.iter().cloned())
        .collect()
}

/// `object` with every list of its pods' tolerations [`adjusted`].
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn with_tolerations(
    object: &Value,
    api_version: &str,
    kind: &str,
    drop: &[Taint],
    taints: &[Taint],
) -> Value {
    let mut out = object.clone();
    for at in toleration_lists(api_version, kind, object) {
        let list: Vec<Toleration> = read_at(object, &at).ok().flatten().unwrap_or_default();
        let wanted = adjusted(&list, drop, taints);
        if wanted != list {
            set(&mut out, &at, json!(wanted));
        }
    }
    out
}

/// Sets the field at `pointer`, making the objects on the way; an empty value removes it.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn set(object: &mut Value, pointer: &str, value: Value) {
    let Some((parent, field)) = pointer.rsplit_once('/') else {
        return;
    };
    let empty = match &value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
    };
    if empty {
        if let Some(map) = object.pointer_mut(parent).and_then(Value::as_object_mut) {
            map.remove(field);
        }
        return;
    }
    let mut at = object;
    for token in parent.split('/').skip(1) {
        let next = match at {
            Value::Array(items) => token.parse().ok().and_then(|i: usize| items.get_mut(i)),
            Value::Object(map) => Some(map.entry(token).or_insert_with(|| json!({}))),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => None,
        };
        let Some(next) = next else { return };
        at = next;
    }
    if let Some(map) = at.as_object_mut() {
        map.insert(field.to_owned(), value);
    }
}

/// Whether some or all running pods of `object` stay when its pod template changes.
///
/// It is paused, or its update strategy leaves pods for a person to replace. The fields are those
/// of the built-in workloads and of the database operators.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn keeps_running_pods(object: &Value) -> bool {
    let is_set = |at: &str| object.pointer(at) == Some(&Value::Bool(true));
    let is_one_of = |at: &str, values: &[&str]| {
        let text = object.pointer(at).and_then(Value::as_str);
        text.is_some_and(|text| values.contains(&text))
    };
    let partition = object.pointer("/spec/updateStrategy/rollingUpdate/partition");
    is_set("/spec/paused")
        || is_set("/spec/suspend")
        || is_set("/spec/unmanaged")
        || is_one_of("/spec/updateStrategy/type", &["OnDelete", "Never"])
        || is_one_of("/spec/updateStrategy", &["OnDelete"])
        || is_one_of("/spec/statefulSetUpdateStrategy", &["OnDelete"])
        || is_one_of("/spec/primaryUpdateStrategy", &["supervised"])
        || partition.and_then(Value::as_i64).unwrap_or_default() > 0
}

/// Whether a database stops for a short time when its operator replaces its pods in place: it does
/// with one replica. `None` when it runs no pod.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn database_stops(object: &Value) -> Option<bool> {
    let number = |at: &str| object.pointer(at).and_then(Value::as_i64);
    let replicas = number("/spec/instances")
        .or_else(|| number("/spec/replicas"))
        .or_else(|| {
            let sets = object.pointer("/spec/replsets")?.as_array()?;
            sets.iter()
                .filter_map(|set| set.pointer("/size").and_then(Value::as_i64))
                .min()
        })
        .unwrap_or(1);
    (replicas != 0).then_some(replicas == 1)
}

#[cfg(test)]
mod tests {
    use std::slice;

    use super::*;
    use crate::json::apply_patch;

    fn taint(key: &str, value: &str, effect: &str) -> Taint {
        Taint {
            key: key.to_owned(),
            value: Some(value.to_owned()),
            effect: effect.to_owned(),
            ..Taint::default()
        }
    }

    #[test]
    fn a_long_node_name_is_marked_by_its_uid() {
        assert_eq!(own_taint("vps-3", "u-3").value.as_deref(), Some("vps-3"));
        let long = "a".repeat(64);
        assert_eq!(own_taint(&long, "u-3").value.as_deref(), Some("u-3"));
    }

    #[test]
    fn only_the_taint_zeabur_wrote_changes() {
        let own = own_taint("vps-3", "u");
        let role = taint("node-role.kubernetes.io/control-plane", "", "NoSchedule");
        let gpu = taint("nvidia.com/gpu", "present", "NoSchedule");
        let team = taint("dedicated", "team", "NoExecute");
        let others = [role, gpu.clone(), team];
        assert_eq!(taints_for(&others, &own, Use::All, false), others);

        let before = [own.clone(), gpu.clone()];
        assert_eq!(
            taints_for(&before, &own, Use::Chosen, false),
            before,
            "a node already reserved so keeps the order of its taints"
        );
        assert_eq!(taints_for(&before, &own, Use::All, false), [gpu]);
    }

    #[test]
    fn a_new_taint_keeps_the_others_and_goes_without_a_trace() {
        let own = own_taint("vps-3", "u");
        let soft = taint("spot", "true", "PreferNoSchedule");
        let node = json!({"metadata": {"uid": "u"}, "spec": {"podCIDR": "10.0.0.0/24",
                          "taints": [soft]}});
        let read = slice::from_ref(&soft);
        let reserved = taints_for(read, &own, Use::Chosen, false);
        let patched = apply_patch(&node, &change_node(&node, &reserved, false).unwrap()).unwrap();
        assert_eq!(patched["spec"]["taints"], json!([soft, own]));
        assert_eq!(patched["spec"]["podCIDR"], "10.0.0.0/24");

        let open = taints_for(&reserved, &own, Use::All, false);
        let back = apply_patch(&patched, &change_node(&patched, &open, false).unwrap()).unwrap();
        assert_eq!(back, node);
        assert_eq!(change_node(&node, read, false), None, "nothing to write");
    }

    #[test]
    fn a_node_for_builds_has_the_taint_and_the_label_of_the_guide_and_loses_both() {
        let own = own_taint("vps-3", "u");
        for labels in [json!(null), json!({"disk": "ssd"})] {
            let mut node = json!({"metadata": {"uid": "u"}, "spec": {"taints": [own]}});
            if !labels.is_null() {
                node["metadata"]["labels"] = labels;
            }
            let taints = taints_for(slice::from_ref(&own), &own, Use::Builds, false);
            assert_eq!(taints, [builds_taint()], "no longer for chosen services");
            let patched = apply_patch(&node, &change_node(&node, &taints, true).unwrap()).unwrap();
            assert_eq!(patched["metadata"]["labels"][BUILDS], "true");
            assert_eq!(
                patched["spec"]["taints"],
                json!([{"key": BUILDS, "value": "true", "effect": "NoSchedule"}])
            );
            assert_eq!(change_node(&patched, &taints, true), None);

            let open = taints_for(&taints, &own, Use::All, false);
            let back = change_node(&patched, &open, false).unwrap();
            let back = apply_patch(&patched, &back).unwrap();
            assert_eq!(back["metadata"]["labels"].get(BUILDS), None);
            assert_eq!(back["spec"].get("taints"), None);
        }
    }

    #[test]
    fn a_label_that_changed_since_refuses_the_patch() {
        let node = json!({"metadata": {"uid": "u", "labels": {BUILDS: "true"}},
                          "spec": {"taints": [builds_taint()]}});
        let operations = change_node(&node, &[], false).unwrap();
        let mut changed = node;
        changed["metadata"]["labels"][BUILDS] = json!("later");
        assert!(apply_patch(&changed, &operations).is_err());
    }

    #[test]
    fn builds_are_sent_to_the_nodes_for_builds_and_every_other_value_stays() {
        let taints = [builds_taint()];
        for before in [
            json!({}),
            json!({"buildkitd": {"cacheSize": "20Gi"}}),
            json!({"builds": {"nodeSelector": {"disk": "ssd"},
                              "tolerations": [{"key": "spot", "operator": "Exists"}]}}),
        ] {
            let change = |values: &Value, on: Option<&[Taint]>| {
                let values = serde_json::from_value(values.clone()).unwrap();
                Value::Object(with_build_nodes(values, on).unwrap())
            };
            let on = change(&before, Some(&taints));
            assert!(selects_build_nodes(on.pointer("/builds/nodeSelector")));
            let list: Vec<Toleration> = read_at(&on, "/builds/tolerations").unwrap().unwrap();
            assert!(admitted(&[list], &taints), "{on}");
            assert_eq!(change(&on, Some(&taints)), on);
            assert_eq!(change(&on, None), before);
        }
        assert!(!selects_build_nodes(None));
        assert!(!selects_build_nodes(Some(&json!({"disk": "ssd"}))));
    }

    #[test]
    fn a_label_that_builds_select_and_the_node_lacks_is_named() {
        let selector = json!({"disk": "ssd", BUILDS: "true"});
        let labels = |disk: &str| BTreeMap::from([("disk".to_owned(), disk.to_owned())]);
        let missing = |disk| missing_build_label(Some(&selector), Some(&labels(disk)));
        assert_eq!(missing("ssd"), None);
        assert_eq!(missing("hdd").as_deref(), Some("disk=ssd"));
        assert_eq!(
            missing_build_label(Some(&selector), None).as_deref(),
            Some("disk=ssd")
        );
        assert_eq!(missing_build_label(None, None), None);
    }

    #[test]
    fn opening_a_node_for_builds_keeps_the_tolerations_for_taints_of_other_tools() {
        let gpu = taint("nvidia.com/gpu", "present", "NoSchedule");
        let before = json!({"builds": {"tolerations": [
            {"key": "nvidia.com/gpu", "operator": "Exists", "effect": "NoSchedule"}]}});
        let values = serde_json::from_value(before.clone()).unwrap();
        let on = with_build_nodes(values, Some(&[gpu, builds_taint()])).unwrap();
        assert_eq!(Value::Object(with_build_nodes(on, None).unwrap()), before);
    }

    #[test]
    fn a_node_whose_spec_changed_refuses_the_patch() {
        let node = json!({"metadata": {"uid": "u"}, "spec": {}});
        let operations = change_node(&node, &[own_taint("vps-3", "u")], false).unwrap();
        let changed = json!({"metadata": {"uid": "u"}, "spec": {"unschedulable": true}});
        assert!(apply_patch(&changed, &operations).is_err());
    }

    #[test]
    fn a_chosen_service_gets_what_every_taint_asks_and_loses_it_when_it_is_left_out() {
        let own = own_taint("vps-3", "u");
        let gpu = taint("nvidia.com/gpu", "present", "NoSchedule");
        let taints = [own.clone(), gpu];
        let service = json!({"spec": {"template": {"spec": {"containers": []}}}});
        let chosen = with_tolerations(&service, "apps/v1", "Deployment", &[], &taints);
        assert_eq!(
            chosen["spec"]["template"]["spec"]["tolerations"],
            json!([{"key": "dedicated", "operator": "Equal", "value": "vps-3"},
                   {"key": "nvidia.com/gpu", "operator": "Equal", "value": "present"}])
        );
        let left = with_tolerations(&chosen, "apps/v1", "Deployment", slice::from_ref(&own), &[]);
        assert_eq!(
            left["spec"]["template"]["spec"]["tolerations"],
            json!([{"key": "nvidia.com/gpu", "operator": "Equal", "value": "present"}]),
            "only what was made for the reservation goes"
        );
    }

    #[test]
    fn a_database_gets_them_where_its_operator_reads_them() {
        let own = [own_taint("vps-3", "u")];
        let cluster = json!({"spec": {"instances": 1}});
        let out = with_tolerations(&cluster, "postgresql.cnpg.io/v1", "Cluster", &[], &own);
        assert_eq!(out["spec"]["affinity"]["tolerations"][0]["value"], "vps-3");

        let mongo = json!({"spec": {"replsets": [{"name": "rs0"}, {"name": "rs1"}]}});
        let out = with_tolerations(
            &mongo,
            "psmdb.percona.com/v1",
            "PerconaServerMongoDB",
            &[],
            &own,
        );
        for set in ["/spec/replsets/0", "/spec/replsets/1"] {
            assert!(
                out.pointer(&format!("{set}/tolerations/0")).is_some(),
                "{set}"
            );
        }
        let back = with_tolerations(
            &out,
            "psmdb.percona.com/v1",
            "PerconaServerMongoDB",
            &own,
            &[],
        );
        assert_eq!(back, mongo);
    }

    #[test]
    fn a_service_is_admitted_only_when_every_list_matches_every_taint() {
        let own = own_taint("vps-3", "u");
        let gpu = taint("nvidia.com/gpu", "present", "NoSchedule");
        let one = vec![toleration_of(&own)];
        assert!(admitted(slice::from_ref(&one), slice::from_ref(&own)));
        assert!(!admitted(slice::from_ref(&one), &[own.clone(), gpu]));
        assert!(!admitted(&[one, Vec::new()], slice::from_ref(&own)));
        assert!(!admitted(&[], &[own]), "a kind without the field is not");
    }

    #[test]
    fn a_paused_workload_and_one_updated_by_hand_keep_their_pods() {
        for (spec, keeps) in [
            (json!({"replicas": 1}), false),
            (json!({"paused": true}), true),
            (json!({"paused": false}), false),
            (json!({"suspend": true}), true),
            (json!({"updateStrategy": {"type": "OnDelete"}}), true),
            (json!({"updateStrategy": {"type": "RollingUpdate"}}), false),
            (
                json!({"updateStrategy": {"rollingUpdate": {"partition": 1}}}),
                true,
            ),
            (
                json!({"updateStrategy": {"rollingUpdate": {"partition": 0}}}),
                false,
            ),
            (json!({"updateStrategy": "OnDelete"}), true),
            (json!({"updateStrategy": "SmartUpdate"}), false),
            (json!({"primaryUpdateStrategy": "supervised"}), true),
        ] {
            assert_eq!(keeps_running_pods(&json!({"spec": spec})), keeps, "{spec}");
        }
    }

    #[test]
    fn a_database_with_one_replica_stops() {
        for (spec, stops) in [
            (json!({}), Some(true)),
            (json!({"instances": 1}), Some(true)),
            (json!({"replicas": 3}), Some(false)),
            (json!({"replicas": 0}), None),
            (json!({"replsets": [{"size": 3}]}), Some(false)),
        ] {
            assert_eq!(database_stops(&json!({"spec": spec})), stops, "{spec}");
        }
    }
}
