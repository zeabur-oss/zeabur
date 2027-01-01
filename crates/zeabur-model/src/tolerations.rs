//! Taints and tolerations: which pods a tainted node takes, and where each kind of workload keeps
//! the tolerations of its pods.
//!
//! A pod goes to a node only when its tolerations match every taint of the node whose effect is
//! `NoSchedule` or `NoExecute`, and `NoExecute` also evicts the running pods that do not match
//! [taints].
//!
//! [taints]: https://kubernetes.io/docs/concepts/scheduling-eviction/taint-and-toleration/

use k8s_openapi::api::core::v1::{Taint, Toleration};
#[expect(
    clippy::disallowed_types,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
use serde_json::Value;

use crate::kernel::object::api_group;
use crate::workload::pod_template_path;

/// Whether `taint` keeps pods off a node because someone chose which may run there.
///
/// The taints Kubernetes sets for a condition or a cordon start with `node.kubernetes.io/`
/// (<https://kubernetes.io/docs/reference/labels-annotations-taints/>).
#[must_use]
pub fn restricts(taint: &Taint) -> bool {
    taint.effect != "PreferNoSchedule" && !taint.key.starts_with("node.kubernetes.io/")
}

fn text(field: Option<&String>) -> &str {
    field.map_or("", String::as_str)
}

/// Whether a pod with `tolerations` stays on a node with `taint` for as long as it runs.
///
/// Kubernetes uses the first toleration that matches a taint. One with `tolerationSeconds` only
/// delays the eviction, also when a later one has no limit
/// (`GetMatchingTolerations` in `pkg/apis/core/v1/helper/helpers.go`, Kubernetes 1.34).
#[must_use]
pub fn tolerated(tolerations: &[Toleration], taint: &Taint) -> bool {
    tolerations
        .iter()
        .find(|toleration| matches(toleration, taint))
        .is_some_and(|t| taint.effect != "NoExecute" || t.toleration_seconds.is_none())
}

/// An empty key with `Exists` matches every taint, and an empty effect every effect.
fn matches(toleration: &Toleration, taint: &Taint) -> bool {
    let effect = text(toleration.effect.as_ref());
    let key = text(toleration.key.as_ref());
    let exists = toleration.operator.as_deref() == Some("Exists");
    let equal = matches!(toleration.operator.as_deref(), None | Some("" | "Equal"));
    (effect.is_empty() || effect == taint.effect)
        && (key == taint.key || (key.is_empty() && exists))
        && (exists || (equal && text(toleration.value.as_ref()) == text(taint.value.as_ref())))
}

/// Whether a pod with `tolerations` stays on every node, whatever taint someone gives it.
///
/// An earlier toleration that only delays an eviction counts, because the first match does
/// ([`tolerated`]).
#[must_use]
pub fn goes_everywhere(tolerations: &[Toleration]) -> bool {
    let delays = |t: &Toleration| {
        t.toleration_seconds.is_some() && !text(t.key.as_ref()).starts_with("node.kubernetes.io/")
    };
    tolerations
        .iter()
        .find(|t| delays(t) || tolerates_everything(t))
        .is_some_and(tolerates_everything)
}

fn tolerates_everything(toleration: &Toleration) -> bool {
    text(toleration.key.as_ref()).is_empty()
        && text(toleration.effect.as_ref()).is_empty()
        && toleration.operator.as_deref() == Some("Exists")
        && toleration.toleration_seconds.is_none()
}

/// The toleration that matches `taint` with any effect, so a change of the effect needs no other
/// one. It goes before the others, because the first match counts ([`tolerated`]).
#[must_use]
pub fn toleration_of(taint: &Taint) -> Toleration {
    let value = taint.value.clone().filter(|v| !v.is_empty());
    let operator = if value.is_some() { "Equal" } else { "Exists" };
    Toleration {
        key: Some(taint.key.clone()),
        operator: Some(operator.to_owned()),
        value,
        ..Toleration::default()
    }
}

/// The pointers to the lists of tolerations of `object`, of `api_version` and `kind`.
///
/// One, or one for each part of a database that runs pods of its own. Empty for a kind that has no
/// such field. A list may be absent in `object`.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
pub fn toleration_lists(api_version: &str, kind: &str, object: &Value) -> Vec<String> {
    if let Some(template) = pod_template_path(api_version, kind) {
        return vec![format!("/{}/spec/tolerations", template.join("/"))];
    }
    let group = api_group(api_version);
    let parts = match (group, kind) {
        ("postgresql.cnpg.io", "Cluster") => vec!["/spec/affinity".to_owned()],
        ("k8s.mariadb.com", "MariaDB") | ("dragonflydb.io", "Dragonfly") => {
            vec!["/spec".to_owned()]
        }
        ("moco.cybozu.com", "MySQLCluster") => vec!["/spec/podTemplate/spec".to_owned()],
        ("psmdb.percona.com", "PerconaServerMongoDB") => mongodb_parts(object),
        ("seaweed.seaweedfs.com", "Seaweed") => seaweed_parts(object),
        _ => Vec::new(),
    };
    parts
        .into_iter()
        .map(|part| format!("{part}/tolerations"))
        .collect()
}

#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
fn enabled(object: &Value, part: &str) -> bool {
    object.pointer(&format!("{part}/enabled")) == Some(&Value::Bool(true))
}

/// Whether `part` has a list of its own, which its operator uses in place of the shared one.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
fn has_own(object: &Value, part: &str) -> bool {
    object
        .pointer(&format!("{part}/tolerations"))
        .and_then(Value::as_array)
        .is_some_and(|list| !list.is_empty())
}

/// The replica sets, those of a sharded cluster included, with the members that have settings of
/// their own; then the routers and the search nodes.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
fn mongodb_parts(object: &Value) -> Vec<String> {
    let sharded = enabled(object, "/spec/sharding");
    let sets = object.pointer("/spec/replsets").and_then(Value::as_array);
    let sets = (0..sets.map_or(0, Vec::len))
        .map(|i| format!("/spec/replsets/{i}"))
        .chain(sharded.then(|| "/spec/sharding/configsvrReplSet".to_owned()));
    let mut parts = Vec::new();
    for set in sets {
        let members = ["arbiter", "hidden", "nonvoting"]
            .map(|member| format!("{set}/{member}"))
            .into_iter()
            .filter(|member| enabled(object, member));
        let search = Some(format!("{set}/search")).filter(|search| has_own(object, search));
        parts.extend(members.chain(search));
        parts.push(set);
    }
    parts.extend(sharded.then(|| "/spec/sharding/mongos".to_owned()));
    parts.extend(enabled(object, "/spec/search").then(|| "/spec/search".to_owned()));
    parts
}

/// The shared settings, and each component and volume group with a list of its own.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
fn seaweed_parts(object: &Value) -> Vec<String> {
    let under = |parent: &str| {
        let fields = object.pointer(parent).and_then(Value::as_object);
        let parts = fields.into_iter().flat_map(|fields| fields.keys());
        parts
            .map(|name| format!("{parent}/{name}"))
            .filter(|part| has_own(object, part))
            .collect::<Vec<_>>()
    };
    let mut parts = vec!["/spec".to_owned()];
    parts.extend(under("/spec"));
    parts.extend(under("/spec/volumeTopology"));
    parts
}

#[cfg(test)]
mod tests {
    use std::slice;

    use serde_json::json;

    use super::*;

    fn taint(key: &str, value: &str, effect: &str) -> Taint {
        Taint {
            key: key.to_owned(),
            value: Some(value.to_owned()),
            effect: effect.to_owned(),
            ..Taint::default()
        }
    }

    fn toleration(value: Value) -> Toleration {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_pod_goes_everywhere_unless_an_earlier_toleration_ends() {
        let all = json!({"operator": "Exists"});
        let ends = json!({"operator": "Exists", "effect": "NoExecute", "tolerationSeconds": 30});
        let not_ready = json!({"key": "node.kubernetes.io/not-ready", "operator": "Exists",
            "effect": "NoExecute", "tolerationSeconds": 300});
        for (list, everywhere) in [
            (vec![], false),
            (vec![all.clone()], true),
            (vec![ends.clone(), all.clone()], false),
            (vec![all.clone(), ends], true),
            (vec![not_ready, all], true),
        ] {
            let list: Vec<Toleration> = list.into_iter().map(toleration).collect();
            assert_eq!(goes_everywhere(&list), everywhere, "{list:?}");
        }
    }

    #[test]
    fn a_toleration_matches_as_the_scheduler_matches_it() {
        let gpu = taint("nvidia.com/gpu", "present", "NoSchedule");
        for (given, matches) in [
            (json!({"key": "nvidia.com/gpu", "operator": "Exists"}), true),
            (json!({"key": "nvidia.com/gpu", "value": "present"}), true),
            (json!({"key": "nvidia.com/gpu", "value": "absent"}), false),
            (
                json!({"key": "nvidia.com/gpu", "operator": "Exists", "effect": "NoExecute"}),
                false,
            ),
            (json!({"key": "other", "operator": "Exists"}), false),
            (json!({"operator": "Exists"}), true),
            (json!({"operator": "Equal"}), false),
        ] {
            let list = [toleration(given.clone())];
            assert_eq!(tolerated(&list, &gpu), matches, "{given}");
        }
    }

    #[test]
    fn a_toleration_that_ends_delays_an_eviction_unless_one_before_it_has_no_limit() {
        let brief = toleration(json!({"key": "a", "operator": "Exists", "tolerationSeconds": 300}));
        let evicts = taint("a", "", "NoExecute");
        let always = toleration_of(&evicts);
        assert!(tolerated(
            slice::from_ref(&brief),
            &taint("a", "", "NoSchedule")
        ));
        assert!(!tolerated(&[brief.clone(), always.clone()], &evicts));
        assert!(tolerated(&[always, brief], &evicts));
    }

    #[test]
    fn the_toleration_of_a_taint_matches_it_with_either_effect() {
        for (value, effect) in [("", "NoSchedule"), ("x", "NoSchedule"), ("x", "NoExecute")] {
            let taint = taint("a", value, effect);
            assert!(tolerated(&[toleration_of(&taint)], &taint), "{taint:?}");
        }
    }

    #[test]
    fn a_condition_and_a_preference_restrict_nothing() {
        assert!(restricts(&taint("dedicated", "a", "NoExecute")));
        assert!(!restricts(&taint("dedicated", "a", "PreferNoSchedule")));
        assert!(!restricts(&taint(
            "node.kubernetes.io/unschedulable",
            "",
            "NoSchedule"
        )));
    }

    #[test]
    fn every_kind_names_where_its_pods_get_their_tolerations() {
        let none = json!({});
        for (api_version, kind, at) in [
            ("apps/v1", "Deployment", "/spec/template/spec/tolerations"),
            (
                "batch/v1",
                "CronJob",
                "/spec/jobTemplate/spec/template/spec/tolerations",
            ),
            (
                "postgresql.cnpg.io/v1",
                "Cluster",
                "/spec/affinity/tolerations",
            ),
            ("k8s.mariadb.com/v1alpha1", "MariaDB", "/spec/tolerations"),
        ] {
            assert_eq!(toleration_lists(api_version, kind, &none), [at]);
        }
        assert_eq!(
            toleration_lists("keda.sh/v1alpha1", "ScaledObject", &none),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_database_names_each_part_that_runs_pods_of_its_own() {
        let mongodb = json!({"spec": {
            "replsets": [
                {"name": "rs0", "arbiter": {"enabled": true}, "hidden": {"enabled": false}},
                {"name": "rs1", "search": {"tolerations": [{"operator": "Exists"}]}},
            ],
            "sharding": {"enabled": true, "configsvrReplSet": {"size": 3}, "mongos": {"size": 3}},
            "search": {"enabled": true},
        }});
        assert_eq!(
            toleration_lists("psmdb.percona.com/v1", "PerconaServerMongoDB", &mongodb),
            [
                "/spec/replsets/0/arbiter/tolerations",
                "/spec/replsets/0/tolerations",
                "/spec/replsets/1/search/tolerations",
                "/spec/replsets/1/tolerations",
                "/spec/sharding/configsvrReplSet/tolerations",
                "/spec/sharding/mongos/tolerations",
                "/spec/search/tolerations",
            ]
        );
        let seaweed = json!({"spec": {
            "master": {"replicas": 1},
            "filer": {"tolerations": [{"operator": "Exists"}]},
            "volumeTopology": {"rack1": {"tolerations": [{"operator": "Exists"}]}},
        }});
        assert_eq!(
            toleration_lists("seaweed.seaweedfs.com/v1", "Seaweed", &seaweed),
            [
                "/spec/tolerations",
                "/spec/filer/tolerations",
                "/spec/volumeTopology/rack1/tolerations",
            ]
        );
    }
}
