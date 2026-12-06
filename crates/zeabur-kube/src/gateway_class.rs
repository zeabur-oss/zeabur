//! The Gateway API `GatewayClass`, with only the field Zeabur reads
//! (`gateway.networking.k8s.io/v1`) [gateway-class].
//!
//! A test checks the type against the CRD of the Gateway API release the catalogue installs
//! (`fixtures/crds/traefik.yaml`).
//!
//! [gateway-class]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#gatewayclass

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A `GatewayClass`: a kind of Gateway, served by one controller.
#[derive(CustomResource, Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "gateway.networking.k8s.io",
    version = "v1",
    kind = "GatewayClass"
)]
#[serde(rename_all = "camelCase")]
pub struct GatewayClassSpec {
    /// The controller that serves the class's Gateways, such as
    /// `traefik.io/gateway-controller`.
    pub controller_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let class: GatewayClass = serde_saphyr::from_str(include_str!(
            "../fixtures/upstream/gateway-api-v1.6.3/basic-http-gatewayclass.yaml"
        ))
        .unwrap();
        assert_eq!(class.spec.controller_name, "acme.io/gateway-controller");
    }

    #[test]
    fn extra_fields_still_read() {
        let class: GatewayClass = serde_json::from_value(serde_json::json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "GatewayClass",
            "metadata": {"name": "traefik"},
            "spec": {"controllerName": "traefik.io/gateway-controller", "futureSpec": 1},
            "status": {"conditions": [], "futureStatus": 1}
        }))
        .unwrap();
        assert_eq!(class.spec.controller_name, "traefik.io/gateway-controller");
    }
}
