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
    NetworkPolicy, NetworkPolicyIngressRule, NetworkPolicyPeer, NetworkPolicyPort,
    NetworkPolicySpec,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;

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

/// The name of the policy that lets `from` reach the project. A namespace has at most 63
/// characters and a policy 253, so the whole of `from` fits.
#[must_use]
pub fn allow_name(from: &str) -> String {
    format!("zeabur-allow-from-{from}")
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

/// A store from Zeabur Catalog that every pod can query until a policy admits only its own
/// components and Zeabur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreFence {
    /// The policy's name, which also names the fence in the API.
    pub policy: &'static str,
    /// The store's namespace.
    pub namespace: &'static str,
    /// The store's Service.
    pub service: &'static str,
    /// The `app.kubernetes.io/name` and `app.kubernetes.io/instance` of the store's pods.
    pub pods: (&'static str, &'static str),
    /// The port the store serves on.
    pub port: i32,
    /// The `app.kubernetes.io/name` of the pods in the store's namespace that write or read it.
    pub peers: &'static [&'static str],
}

/// VictoriaMetrics from Zeabur Catalog: vmagent writes and scrapes it, vmalert reads it and
/// writes its rules' results.
pub const METRICS_STORE: StoreFence = StoreFence {
    policy: "zeabur-metrics-store",
    namespace: "observability",
    service: "vmsingle-vm-victoria-metrics-k8s-stack",
    pods: ("vmsingle", "vm-victoria-metrics-k8s-stack"),
    port: 8428,
    peers: &["vmagent", "vmalert"],
};

/// The log store of Zeabur Catalog's VictoriaLogs: the collector writes to it, vmagent scrapes it,
/// and the vmalert of Zeabur Catalog's request metrics counts requests from it.
pub const LOG_STORE: StoreFence = StoreFence {
    policy: "zeabur-log-store",
    namespace: "observability",
    service: "vlsingle-victoria-logs",
    pods: ("vlsingle", "victoria-logs"),
    port: 9428,
    peers: &["vlagent", "vmagent", "vmalert"],
};

/// The fences a cluster suggestion offers.
pub const STORE_FENCES: [StoreFence; 2] = [METRICS_STORE, LOG_STORE];

/// The policy that admits to `fence`'s store only its peers and Zeabur.
///
/// Zeabur's pods are held to `zeabur_namespace` by a namespace selector, as anyone can label a
/// pod in their own namespace.
#[must_use]
pub fn store_policy(fence: &StoreFence, zeabur_namespace: &str) -> NetworkPolicy {
    store_policy_for(fence, zeabur_namespace, &["zeabur"])
}

/// An upgrade can leave the installed store policy in place.
#[must_use]
pub fn matches_store_policy(
    fence: &StoreFence,
    namespace: &str,
    spec: Option<&NetworkPolicySpec>,
) -> bool {
    spec == store_policy(fence, namespace).spec.as_ref()
        || spec
            == store_policy_for(fence, namespace, &["zeabur", "zeabur-proxy"])
                .spec
                .as_ref()
}

fn store_policy_for(fence: &StoreFence, zeabur_namespace: &str, servers: &[&str]) -> NetworkPolicy {
    let named = |name: &str| LabelSelector {
        match_labels: Some(BTreeMap::from([(
            "app.kubernetes.io/name".to_owned(),
            name.to_owned(),
        )])),
        ..LabelSelector::default()
    };
    let zeabur = servers.iter().map(|name| NetworkPolicyPeer {
        pod_selector: Some(named(name)),
        ..namespace_with(NAMESPACE_NAME_LABEL, zeabur_namespace)
    });
    let peers = fence
        .peers
        .iter()
        .map(|name| NetworkPolicyPeer {
            pod_selector: Some(named(name)),
            ..NetworkPolicyPeer::default()
        })
        .chain(zeabur)
        .collect();
    let mut store = named(fence.pods.0);
    if let Some(labels) = store.match_labels.as_mut() {
        labels.insert(
            "app.kubernetes.io/instance".to_owned(),
            fence.pods.1.to_owned(),
        );
    }
    let mut policy = policy(fence.policy, fence.namespace, peers);
    if let Some(spec) = policy.spec.as_mut() {
        spec.pod_selector = Some(store);
        if let Some(rule) = spec.ingress.as_mut().and_then(|rules| rules.first_mut()) {
            rule.ports = Some(vec![NetworkPolicyPort {
                port: Some(IntOrString::Int(fence.port)),
                protocol: Some("TCP".to_owned()),
                ..NetworkPolicyPort::default()
            }]);
        }
    }
    policy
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
    fn each_namespace_let_in_has_a_policy_of_its_own() {
        assert_eq!(allow_name("blog"), "zeabur-allow-from-blog");
        let long = "a".repeat(60);
        assert_ne!(
            allow_name(&format!("{long}-b")),
            allow_name(&format!("{long}-c"))
        );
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

    #[test]
    fn the_log_store_policy_admits_the_vmalert_that_counts_requests() {
        let policy = serde_json::to_value(store_policy(&LOG_STORE, "zeabur")).unwrap();
        let rule = &policy["spec"]["ingress"][0];
        assert_eq!(rule["ports"][0]["port"], 9428);
        let vmalert = serde_json::json!({
            "podSelector": {"matchLabels": {"app.kubernetes.io/name": "vmalert"}}
        });
        assert!(
            rule["from"].as_array().unwrap().contains(&vmalert),
            "{rule}"
        );
    }

    #[test]
    fn the_store_policy_admits_its_peers_and_zeaburs_pods_in_zeaburs_namespace() {
        let policy = serde_json::to_value(store_policy(&METRICS_STORE, "zeabur")).unwrap();
        assert_eq!(policy["metadata"]["namespace"], "observability");
        assert_eq!(
            policy["spec"]["podSelector"]["matchLabels"]["app.kubernetes.io/instance"],
            "vm-victoria-metrics-k8s-stack"
        );
        let rule = &policy["spec"]["ingress"][0];
        assert_eq!(rule["ports"][0]["port"], 8428);
        let from = rule["from"].as_array().unwrap();
        let zeabur: Vec<_> = from
            .iter()
            .filter(|peer| peer.get("namespaceSelector").is_some())
            .map(|peer| {
                assert_eq!(
                    peer["namespaceSelector"]["matchLabels"][NAMESPACE_NAME_LABEL],
                    "zeabur"
                );
                peer["podSelector"]["matchLabels"]["app.kubernetes.io/name"].clone()
            })
            .collect();
        assert_eq!(zeabur, ["zeabur"]);
        assert!(
            from.iter()
                .filter(|peer| peer.get("namespaceSelector").is_none())
                .all(|peer| peer.get("podSelector").is_some()),
            "every other peer is a pod of the store's namespace"
        );
    }
}
