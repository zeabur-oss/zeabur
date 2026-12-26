//! A Gateway API `Gateway`, with only the fields Zeabur reads (`gateway.networking.k8s.io/v1`)
//! [gateway-spec].
//!
//! A field the reading needs is required, so an object without it does not read. A test checks
//! the types against the CRD of the Gateway API release the catalogue installs
//! (`fixtures/crds/traefik.yaml`).
//!
//! [gateway-spec]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#gateway

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A `Gateway`: the listeners a controller serves.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Gateway {
    /// `metadata`.
    pub metadata: ObjectMeta,
    /// `spec`.
    pub spec: GatewaySpec,
    /// `status`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<GatewayStatus>,
}

/// `status` of a `Gateway`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct GatewayStatus {
    /// The addresses bound to the Gateway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addresses: Option<Vec<GatewayStatusAddress>>,
}

/// An address bound to a `Gateway`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct GatewayStatusAddress {
    /// `IPAddress`, `Hostname` or a type of an implementation; absent is `IPAddress`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    /// The address or name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl Gateway {
    /// The IP addresses and host names that the status says it is served on.
    pub fn served_on(&self) -> impl Iterator<Item = &str> {
        self.status
            .iter()
            .flat_map(|status| status.addresses.iter().flatten())
            .filter(|a| matches!(a.r#type.as_deref(), None | Some("IPAddress" | "Hostname")))
            .filter_map(|a| a.value.as_deref())
    }
}

/// `spec` of a `Gateway`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GatewaySpec {
    /// The `GatewayClass` that serves it.
    pub gateway_class_name: String,
    /// Its listeners.
    pub listeners: Vec<GatewayListener>,
}

/// A listener of a `Gateway`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GatewayListener {
    /// Its name, which a route's `sectionName` names.
    pub name: String,
    /// The port it listens on.
    pub port: i32,
    /// The hostname it serves; absent serves every hostname.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    /// Its protocol, such as `HTTPS`; an implementation can add its own.
    pub protocol: String,
    /// Which routes may attach; absent is routes of the Gateway's namespace, of any kind the
    /// protocol allows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_routes: Option<AllowedRoutes>,
}

/// Which routes may attach to a listener.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AllowedRoutes {
    /// The namespaces of the routes; absent is the Gateway's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespaces: Option<RouteNamespaces>,
    /// The kinds of the routes; absent or empty is every kind the protocol allows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<RouteGroupKind>>,
}

/// The namespaces whose routes may attach.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RouteNamespaces {
    /// How they are chosen; absent is `Same`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<FromNamespaces>,
    /// The namespaces' labels, when `from` is `Selector`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<LabelSelector>,
}

/// How a listener chooses namespaces. A later release may add a way, which reads as `Unknown`
/// and admits no namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the Gateway API names them")]
pub enum FromNamespaces {
    All,
    Same,
    Selector,
    /// A way of a later release.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// A kind of route.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct RouteGroupKind {
    /// Its API group; absent is `gateway.networking.k8s.io`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Its kind, such as `HTTPRoute`.
    pub kind: String,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;
    use crate::adapters::gateway::attachable;

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let gateway: Gateway = serde_saphyr::from_str(include_str!(
            "../fixtures/upstream/gateway-api-v1.6.3/shared-gateway.yaml"
        ))
        .unwrap();
        assert_eq!(gateway.spec.gateway_class_name, "shared-gateway-class");
        let labels = BTreeMap::from([("shared-gateway-access".to_owned(), "true".to_owned())]);
        let found = attachable(&[gateway], "site-ns", &labels);
        assert_eq!(found[0].listeners[0].name, "https");
        assert_eq!(
            found[0].listeners[0].hostname.as_deref(),
            Some("foo.example.com")
        );
    }

    #[test]
    fn extra_fields_and_a_new_way_to_choose_namespaces_still_read() {
        let gateway: Gateway = serde_json::from_value(json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "Gateway",
            "metadata": {"namespace": "gateway", "name": "public"},
            "spec": {"gatewayClassName": "traefik", "futureSpec": 1, "listeners": [
                {"name": "later", "port": 80, "protocol": "HTTP", "futureListener": true,
                 "allowedRoutes": {"namespaces": {"from": "AWayALaterReleaseAdds"},
                                   "futureAllowed": 1}},
                {"name": "all", "port": 80, "protocol": "HTTP",
                 "allowedRoutes": {"namespaces": {"from": "All", "futureNamespaces": 1},
                                   "kinds": [{"kind": "HTTPRoute", "futureKind": 1}]}}
            ]},
            "status": {"futureStatus": 1}
        }))
        .unwrap();
        let listener = &gateway.spec.listeners[0];
        assert_eq!(
            listener
                .allowed_routes
                .as_ref()
                .and_then(|a| a.namespaces.as_ref())
                .and_then(|n| n.from),
            Some(FromNamespaces::Unknown)
        );
        let found = attachable(&[gateway], "shop", &BTreeMap::new());
        let names: Vec<&str> = found[0].listeners.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["all"]);
    }
}
