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

/// Whether `toleration` matches `taint` for as long as the pod runs.
///
/// An empty key with `Exists` matches every taint, and an empty effect every effect. One with
/// `tolerationSeconds` only delays the eviction, so it does not match `NoExecute` here.
#[must_use]
pub fn tolerates(toleration: &Toleration, taint: &Taint) -> bool {
    let effect = text(toleration.effect.as_ref());
    let key = text(toleration.key.as_ref());
    let exists = toleration.operator.as_deref() == Some("Exists");
    let equal = matches!(toleration.operator.as_deref(), None | Some("" | "Equal"));
    (effect.is_empty() || effect == taint.effect)
        && (key == taint.key || (key.is_empty() && exists))
        && (exists || (equal && text(toleration.value.as_ref()) == text(taint.value.as_ref())))
        && !(taint.effect == "NoExecute" && toleration.toleration_seconds.is_some())
}

/// Whether `toleration` matches every taint.
#[must_use]
pub fn tolerates_everything(toleration: &Toleration) -> bool {
    text(toleration.key.as_ref()).is_empty()
        && text(toleration.effect.as_ref()).is_empty()
        && toleration.operator.as_deref() == Some("Exists")
        && toleration.toleration_seconds.is_none()
}

/// The toleration that matches `taint` with any effect, so a change of the effect needs no other
/// one.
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

/// Stands for each entry of a list in a path.
const EACH: &str = "*";

/// The databases of an operator that have a field for tolerations, by API group and kind, and the
/// fields down to it, as each `CustomResourceDefinition` has them.
const DATABASES: [(&str, &str, &[&str]); 6] = [
    ("postgresql.cnpg.io", "Cluster", &["spec", "affinity"]),
    ("k8s.mariadb.com", "MariaDB", &["spec"]),
    ("dragonflydb.io", "Dragonfly", &["spec"]),
    (
        "moco.cybozu.com",
        "MySQLCluster",
        &["spec", "podTemplate", "spec"],
    ),
    (
        "psmdb.percona.com",
        "PerconaServerMongoDB",
        &["spec", "replsets", EACH],
    ),
    ("seaweed.seaweedfs.com", "Seaweed", &["spec"]),
];

/// The pointers to the lists of tolerations of `object`, of `api_version` and `kind`.
///
/// One, or one for each replica set of a `PerconaServerMongoDB`. Empty for a kind that has no such
/// field. A list may be absent in `object`.
#[must_use]
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
pub fn toleration_lists(api_version: &str, kind: &str, object: &Value) -> Vec<String> {
    let group = api_version.rsplit_once('/').map_or("", |(group, _)| group);
    if let Some(template) = pod_template_path(api_version, kind) {
        return vec![format!("/{}/spec/tolerations", template.join("/"))];
    }
    let Some((.., path)) = DATABASES.iter().find(|(g, k, _)| *g == group && *k == kind) else {
        return Vec::new();
    };
    path.iter()
        .fold(vec![String::new()], |parents, field| {
            parents
                .into_iter()
                .flat_map(|parent| {
                    if *field != EACH {
                        return vec![format!("{parent}/{field}")];
                    }
                    let entries = object.pointer(&parent).and_then(Value::as_array);
                    (0..entries.map_or(0, Vec::len))
                        .map(|i| format!("{parent}/{i}"))
                        .collect()
                })
                .collect()
        })
        .into_iter()
        .map(|parent| format!("{parent}/tolerations"))
        .collect()
}

#[cfg(test)]
mod tests {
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
            assert_eq!(
                tolerates(&toleration(given.clone()), &gpu),
                matches,
                "{given}"
            );
        }
    }

    #[test]
    fn a_toleration_that_ends_does_not_match_an_eviction() {
        let brief = toleration(json!({"key": "a", "operator": "Exists", "tolerationSeconds": 300}));
        assert!(tolerates(&brief, &taint("a", "", "NoSchedule")));
        assert!(!tolerates(&brief, &taint("a", "", "NoExecute")));
    }

    #[test]
    fn the_toleration_of_a_taint_matches_it_with_either_effect() {
        for (value, effect) in [("", "NoSchedule"), ("x", "NoSchedule"), ("x", "NoExecute")] {
            let taint = taint("a", value, effect);
            assert!(tolerates(&toleration_of(&taint), &taint), "{taint:?}");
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
            toleration_lists(
                "psmdb.percona.com/v1",
                "PerconaServerMongoDB",
                &json!({"spec": {"replsets": [{"name": "rs0"}, {"name": "rs1"}]}})
            ),
            [
                "/spec/replsets/0/tolerations",
                "/spec/replsets/1/tolerations"
            ]
        );
        assert_eq!(
            toleration_lists("keda.sh/v1alpha1", "ScaledObject", &none),
            Vec::<String>::new()
        );
    }
}
