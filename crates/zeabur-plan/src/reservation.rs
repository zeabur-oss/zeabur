//! Reserving a node for chosen services: a taint on the node, and a toleration on each service that
//! may use it [dedicated-nodes].
//!
//! The taint is `dedicated=<node>`. It is the only one Zeabur adds or removes: those of other
//! tools, such as `nvidia.com/gpu`, stay, and a chosen service gets a toleration for each that
//! would keep it off.
//!
//! [dedicated-nodes]: https://kubernetes.io/docs/concepts/scheduling-eviction/taint-and-toleration/#example-use-cases

use k8s_openapi::api::core::v1::{Taint, Toleration};
use serde_json::{Value, json};
use zeabur_model::tolerations::{restricts, tolerated, toleration_lists, toleration_of};

use crate::json::{read_at, test};

#[expect(clippy::disallowed_types, reason = "a JSON Patch operation is JSON")]
type PatchOperation = Value;

/// The key of the taint Zeabur writes.
pub const DEDICATED: &str = "dedicated";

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

/// Whether `taint` reserves the node: it is `own`, with an effect that keeps pods off.
#[must_use]
pub fn reserves(taint: &Taint, own: &Taint) -> bool {
    restricts(taint) && taint.key == own.key && taint.value == own.value
}

/// `taints` with the node reserved by `own` with `effect`, or not reserved without one.
#[must_use]
pub fn with_reservation(taints: &[Taint], own: &Taint, effect: Option<&str>) -> Vec<Taint> {
    let mut out: Vec<Taint> = taints
        .iter()
        .filter(|t| !reserves(t, own) || effect == Some(t.effect.as_str()))
        .cloned()
        .collect();
    if let Some(effect) = effect
        && !out.iter().any(|t| reserves(t, own))
    {
        out.push(Taint {
            effect: effect.to_owned(),
            ..own.clone()
        });
    }
    out
}

/// The patch that gives the node `node`, as read, the taints `taints`; `None` when it has them.
/// Refused when the node was replaced or its spec changed.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn taint_node(node: &Value, taints: &[Taint]) -> Option<Vec<PatchOperation>> {
    let current: Vec<Taint> = read_at(node, "/spec/taints").ok()?.unwrap_or_default();
    if current == taints {
        return None;
    }
    let mut out = Vec::new();
    if let Some(uid) = node.pointer("/metadata/uid") {
        out.push(test("/metadata/uid", uid.clone()));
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
        assert_eq!(with_reservation(&others, &own, None), others);

        let before = [own.clone(), gpu.clone()];
        assert_eq!(
            with_reservation(&before, &own, Some("NoSchedule")),
            before,
            "a node already reserved so keeps the order of its taints"
        );
        assert_eq!(with_reservation(&before, &own, None), [gpu]);
    }

    #[test]
    fn a_new_taint_keeps_the_others_and_goes_without_a_trace() {
        let own = own_taint("vps-3", "u");
        let soft = taint("spot", "true", "PreferNoSchedule");
        let node = json!({"metadata": {"uid": "u"}, "spec": {"podCIDR": "10.0.0.0/24",
                          "taints": [soft]}});
        let read = std::slice::from_ref(&soft);
        let reserved = with_reservation(read, &own, Some("NoSchedule"));
        let patched = apply_patch(&node, &taint_node(&node, &reserved).unwrap()).unwrap();
        assert_eq!(patched["spec"]["taints"], json!([soft, own]));
        assert_eq!(patched["spec"]["podCIDR"], "10.0.0.0/24");

        let open = with_reservation(&reserved, &own, None);
        let back = apply_patch(&patched, &taint_node(&patched, &open).unwrap()).unwrap();
        assert_eq!(back, node);
        assert_eq!(taint_node(&node, read), None, "nothing to write");
    }

    #[test]
    fn an_eviction_replaces_the_taint_that_only_kept_pods_off() {
        let own = own_taint("vps-3", "u");
        let now = Taint {
            effect: "NoExecute".to_owned(),
            ..own.clone()
        };
        assert_eq!(
            with_reservation(std::slice::from_ref(&own), &own, Some("NoExecute")),
            [now]
        );
    }

    #[test]
    fn a_node_whose_spec_changed_refuses_the_patch() {
        let node = json!({"metadata": {"uid": "u"}, "spec": {}});
        let operations = taint_node(&node, &[own_taint("vps-3", "u")]).unwrap();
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
        assert!(admitted(
            std::slice::from_ref(&one),
            std::slice::from_ref(&own)
        ));
        assert!(!admitted(std::slice::from_ref(&one), &[own.clone(), gpu]));
        assert!(!admitted(&[one, Vec::new()], std::slice::from_ref(&own)));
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
