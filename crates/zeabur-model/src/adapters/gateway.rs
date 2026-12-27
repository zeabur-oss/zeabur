//! Which Gateway API `Gateway` listeners accept an `HTTPRoute` from a namespace [gw-listener].
//!
//! A listener accepts a route when its `allowedRoutes.namespaces` admits the route's namespace
//! (`Same` by default, `All`, or a `Selector` of namespace labels) and its `allowedRoutes.kinds`
//! lists `HTTPRoute` or is empty. Its protocol decides too: a `TCP`, `UDP` or `TLS` listener takes
//! no `HTTPRoute` [gw-protocols]. An `HTTPRoute` hostname that does not match the listener's
//! hostname is ignored [gw-hostnames].
//!
//! [gw-listener]: https://gateway-api.sigs.k8s.io/reference/spec/#allowedroutes
//! [gw-protocols]: https://github.com/kubernetes-sigs/gateway-api/blob/v1.4.0/apis/v1/gateway_types.go
//! [gw-hostnames]: https://gateway-api.sigs.k8s.io/reference/spec/#httproutespec

use std::collections::BTreeMap;

use crate::adapters::selector;
use crate::gateway::{FromNamespaces as From, Gateway, GatewayListener};

const GATEWAY_GROUP: &str = "gateway.networking.k8s.io";

/// A Gateway with the listeners that accept an `HTTPRoute` from one namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachable {
    /// The Gateway's namespace.
    pub namespace: String,
    /// The Gateway's name.
    pub name: String,
    /// The listeners that accept the route, in the Gateway's order.
    pub listeners: Vec<Listener>,
}

/// A Gateway listener: its name (a parent's `sectionName`) and its hostname.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    /// The listener's name.
    pub name: String,
    /// The listener's port.
    pub port: i32,
    /// The listener's hostname; `None` accepts every hostname.
    pub hostname: Option<String>,
}

impl Attachable {
    /// Whether listener `section` (any listener when `None`) serves `hostname`.
    #[must_use]
    pub fn serves(&self, section: Option<&str>, port: Option<i32>, hostname: &str) -> bool {
        self.listeners
            .iter()
            .filter(|l| section.is_none_or(|s| s == l.name) && port.is_none_or(|p| p == l.port))
            .any(|l| {
                l.hostname
                    .as_deref()
                    .is_none_or(|h| intersects(h, hostname))
            })
    }
}

/// The Gateways among `gateways` that accept an `HTTPRoute` from `namespace`, whose labels are
/// `labels`. A Gateway with no such listener is left out.
#[must_use]
pub fn attachable(
    gateways: &[Gateway],
    namespace: &str,
    labels: &BTreeMap<String, String>,
) -> Vec<Attachable> {
    let mut out: Vec<Attachable> = gateways
        .iter()
        .filter_map(|gateway| {
            let own = gateway.metadata.namespace.as_deref()?;
            let listeners: Vec<Listener> = gateway
                .spec
                .listeners
                .iter()
                .filter(|l| {
                    !matches!(l.protocol.as_str(), "TCP" | "UDP" | "TLS")
                        && admits_namespace(l, own, namespace, labels)
                        && admits_kind(l)
                })
                .map(|l| Listener {
                    name: l.name.clone(),
                    port: l.port,
                    hostname: l.hostname.clone(),
                })
                .collect();
            (!listeners.is_empty()).then(|| Attachable {
                namespace: own.to_owned(),
                name: gateway.metadata.name.clone().unwrap_or_default(),
                listeners,
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    out
}

fn admits_namespace(
    listener: &GatewayListener,
    gateway_namespace: &str,
    namespace: &str,
    labels: &BTreeMap<String, String>,
) -> bool {
    let namespaces = listener
        .allowed_routes
        .as_ref()
        .and_then(|a| a.namespaces.as_ref());
    match namespaces
        .and_then(|n| n.from.as_ref())
        .unwrap_or(&From::Same)
    {
        From::All => true,
        From::Same => gateway_namespace == namespace,
        From::Selector => namespaces
            .and_then(|n| n.selector.as_ref())
            .is_some_and(|s| selector::matches(s, labels)),
        From::Unknown => false,
    }
}

fn admits_kind(listener: &GatewayListener) -> bool {
    let kinds = listener
        .allowed_routes
        .as_ref()
        .and_then(|a| a.kinds.as_deref())
        .unwrap_or_default();
    kinds.is_empty()
        || kinds.iter().any(|k| {
            k.kind == "HTTPRoute" && k.group.as_deref().unwrap_or(GATEWAY_GROUP) == GATEWAY_GROUP
        })
}

/// Whether two hostnames, each possibly a wildcard such as `*.example.com`, match a common host.
/// A wildcard label matches one or more labels and not the bare suffix.
#[must_use]
pub fn intersects(a: &str, b: &str) -> bool {
    let covers = |wild: &str, other: &str| {
        wild.strip_prefix('*').is_some_and(|suffix| {
            other.ends_with(suffix) && other.len() > suffix.len()
                || other.strip_prefix('*').is_some_and(|o| o.ends_with(suffix))
        })
    };
    a == b || covers(a, b) || covers(b, a)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn listeners_accept_by_protocol_namespace_kind_and_hostname() {
        let gateways: [Gateway; 1] = [serde_json::from_value(json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "Gateway",
            "metadata": {"namespace": "gateway", "name": "public"},
            "spec": {"gatewayClassName": "traefik", "listeners": [
                {"name": "same", "port": 80, "protocol": "HTTP"},
                {"name": "all", "port": 80, "protocol": "HTTP", "hostname": "*.example.com",
                 "allowedRoutes": {"namespaces": {"from": "All"}}},
                {"name": "tcp", "port": 9000, "protocol": "HTTP",
                 "allowedRoutes": {"namespaces": {"from": "All"}, "kinds": [{"kind": "TCPRoute"}]}},
                {"name": "projects", "port": 443, "protocol": "HTTP",
                 "allowedRoutes": {"namespaces": {"from": "Selector",
                   "selector": {"matchLabels": {"zeabur.com/project": "true"}}}}},
                {"name": "https", "port": 443, "protocol": "HTTPS",
                 "allowedRoutes": {"namespaces": {"from": "All"}}},
                {"name": "postgres", "port": 5432, "protocol": "TCP",
                 "allowedRoutes": {"namespaces": {"from": "All"}}},
                {"name": "dns", "port": 53, "protocol": "UDP",
                 "allowedRoutes": {"namespaces": {"from": "All"}}},
                {"name": "passthrough", "port": 8443, "protocol": "TLS", "tls": {"mode": "Passthrough"},
                 "allowedRoutes": {"namespaces": {"from": "All"}}}
            ]}
        }))
        .unwrap()];
        let labels = BTreeMap::from([("zeabur.com/project".to_owned(), "true".to_owned())]);
        let found = attachable(&gateways, "shop", &labels);
        let names: Vec<&str> = found[0].listeners.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["all", "projects", "https"]);
        assert!(attachable(&gateways, "shop", &BTreeMap::new())[0].serves(
            Some("all"),
            Some(80),
            "a.example.com"
        ));
        assert!(!found[0].serves(Some("all"), None, "example.com"));
        assert!(found[0].serves(None, None, "example.org"));
        let own = attachable(&gateways, "gateway", &BTreeMap::new());
        let names: Vec<&str> = own[0].listeners.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["same", "all", "https"]);
    }

    #[test]
    fn wildcards_match_one_or_more_labels() {
        for (a, b, both) in [
            ("*.example.com", "a.example.com", true),
            ("*.example.com", "a.b.example.com", true),
            ("*.example.com", "example.com", false),
            ("*.example.com", "*.a.example.com", true),
            ("a.example.com", "b.example.com", false),
        ] {
            assert_eq!(intersects(a, b), both, "{a} {b}");
            assert_eq!(intersects(b, a), both, "{b} {a}");
        }
    }
}
