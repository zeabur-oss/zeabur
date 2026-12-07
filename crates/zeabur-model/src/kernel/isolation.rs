//! The `NetworkPolicy` every new project namespace gets: CIS Kubernetes Benchmark 5.3.2
//! [cis-rke2] asks for a policy in every namespace.
//!
//! The policy isolates every pod of the namespace for ingress. Pods of the same namespace, of
//! `kube-system` and of the namespaces labelled [`PLATFORM_LABEL`] may connect. Egress stays open.
//! A namespace that another project must reach gets one more policy per allowed namespace,
//! selected by `kubernetes.io/metadata.name` [k8s-ns-label]: rules of all policies add up
//! [k8s-netpol].
//!
//! [cis-rke2]: https://docs.rke2.io/security/cis_self_assessment112
//! [k8s-netpol]: https://kubernetes.io/docs/concepts/services-networking/network-policies/
//! [k8s-ns-label]: https://kubernetes.io/docs/reference/labels-annotations-taints/#kubernetes-io-metadata-name

use std::collections::BTreeMap;

use k8s_openapi::api::networking::v1::{
    NetworkPolicy, NetworkPolicyIngressRule, NetworkPolicyPeer, NetworkPolicySpec,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};

/// The name of the project's own policy.
pub const PROJECT_POLICY: &str = "zeabur-project";

/// The label on the namespaces of the platform: the ingress controller, metrics collectors and
/// database operators.
pub const PLATFORM_LABEL: &str = "zeabur.com/platform";

/// The namespace label the API server sets to the namespace's name.
pub const NAMESPACE_NAME_LABEL: &str = "kubernetes.io/metadata.name";

/// The project's own policy in `namespace`, which a plan creates and a fix carries.
#[must_use]
pub fn project_policy(namespace: &str) -> NetworkPolicy {
    policy(
        PROJECT_POLICY,
        namespace,
        vec![
            NetworkPolicyPeer {
                pod_selector: Some(LabelSelector::default()),
                ..NetworkPolicyPeer::default()
            },
            namespace_with(PLATFORM_LABEL, "true"),
            namespace_with(NAMESPACE_NAME_LABEL, "kube-system"),
        ],
    )
}

/// The name of the policy that lets `from` reach the project: a name is at most 63 characters and
/// ends with a letter or a digit.
#[must_use]
pub fn allow_name(from: &str) -> String {
    let name: String = format!("zeabur-allow-from-{from}")
        .chars()
        .take(63)
        .collect();
    name.trim_end_matches('-').to_owned()
}

/// The policy in `namespace` that lets every pod of the namespace `from` reach every pod of
/// `namespace`, on every port, which a plan creates.
#[must_use]
pub fn allow_from(namespace: &str, from: &str) -> NetworkPolicy {
    policy(
        &allow_name(from),
        namespace,
        vec![namespace_with(NAMESPACE_NAME_LABEL, from)],
    )
}

/// A policy that isolates every pod of `namespace` for ingress, except from `from`.
fn policy(name: &str, namespace: &str, from: Vec<NetworkPolicyPeer>) -> NetworkPolicy {
    NetworkPolicy {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(namespace.to_owned()),
            labels: Some(BTreeMap::from([(
                "app.kubernetes.io/managed-by".to_owned(),
                "zeabur".to_owned(),
            )])),
            ..ObjectMeta::default()
        },
        spec: Some(NetworkPolicySpec {
            pod_selector: Some(LabelSelector::default()),
            policy_types: Some(vec!["Ingress".to_owned()]),
            ingress: Some(vec![NetworkPolicyIngressRule {
                from: Some(from),
                ..NetworkPolicyIngressRule::default()
            }]),
            ..NetworkPolicySpec::default()
        }),
    }
}

/// The namespaces whose label `key` is `value`.
fn namespace_with(key: &str, value: &str) -> NetworkPolicyPeer {
    NetworkPolicyPeer {
        namespace_selector: Some(LabelSelector {
            match_labels: Some(BTreeMap::from([(key.to_owned(), value.to_owned())])),
            ..LabelSelector::default()
        }),
        ..NetworkPolicyPeer::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_policy_name_fits_a_name_and_ends_with_a_letter_or_digit() {
        assert_eq!(allow_name("blog"), "zeabur-allow-from-blog");
        let long = allow_name(&"a".repeat(80));
        assert_eq!(long.len(), 63);
        let dashed = allow_name(&format!("{}-b", "a".repeat(44)));
        assert_eq!(dashed.len(), 62);
        assert!(!dashed.ends_with('-'));
    }

    #[test]
    fn the_policy_that_lets_a_namespace_in_selects_it_by_name() {
        let policy = serde_json::to_value(allow_from("shop", "blog")).unwrap();
        assert_eq!(policy["metadata"]["namespace"], "shop");
        assert_eq!(
            policy["spec"]["ingress"][0]["from"][0]["namespaceSelector"]["matchLabels"]
                [NAMESPACE_NAME_LABEL],
            "blog"
        );
    }
}
