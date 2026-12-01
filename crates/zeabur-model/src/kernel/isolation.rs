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

use serde_json::{Value, json};

/// The name of the project's own policy.
pub const PROJECT_POLICY: &str = "zeabur-project";

/// The label on the namespaces of the platform: the ingress controller, metrics collectors and
/// database operators.
pub const PLATFORM_LABEL: &str = "zeabur.com/platform";

/// The namespace label the API server sets to the namespace's name.
pub const NAMESPACE_NAME_LABEL: &str = "kubernetes.io/metadata.name";

/// The project's own policy in `namespace`, as the JSON body a plan creates and a fix carries: an
/// edge.
#[must_use]
pub fn project_policy(namespace: &str) -> Value {
    json!({
        "apiVersion": "networking.k8s.io/v1",
        "kind": "NetworkPolicy",
        "metadata": {
            "name": PROJECT_POLICY,
            "namespace": namespace,
            "labels": {"app.kubernetes.io/managed-by": "zeabur"},
        },
        "spec": {
            "podSelector": {},
            "policyTypes": ["Ingress"],
            "ingress": [{"from": [
                {"podSelector": {}},
                {"namespaceSelector": {"matchLabels": {PLATFORM_LABEL: "true"}}},
                {"namespaceSelector": {"matchLabels": {NAMESPACE_NAME_LABEL: "kube-system"}}},
            ]}],
        },
    })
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
/// `namespace`, on every port, as the JSON body a plan creates: an edge.
#[must_use]
pub fn allow_from(namespace: &str, from: &str) -> Value {
    json!({
        "apiVersion": "networking.k8s.io/v1",
        "kind": "NetworkPolicy",
        "metadata": {
            "name": allow_name(from),
            "namespace": namespace,
            "labels": {"app.kubernetes.io/managed-by": "zeabur"},
        },
        "spec": {
            "podSelector": {},
            "policyTypes": ["Ingress"],
            "ingress": [{"from": [
                {"namespaceSelector": {"matchLabels": {NAMESPACE_NAME_LABEL: from}}},
            ]}],
        },
    })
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
        let policy = allow_from("shop", "blog");
        assert_eq!(policy["metadata"]["namespace"], "shop");
        assert_eq!(
            policy["spec"]["ingress"][0]["from"][0]["namespaceSelector"]["matchLabels"]
                [NAMESPACE_NAME_LABEL],
            "blog"
        );
    }
}
