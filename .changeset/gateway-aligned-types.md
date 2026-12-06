---
default: patch
---

# Gateways and GatewayClasses are read against their CRDs

Zeabur reads the Gateway API `Gateway` and `GatewayClass` through types that a test checks against the CRDs the catalogue installs, in place of the generated types of the `gateway-api` crate. A Gateway listener that chooses namespaces in a way a later Gateway API release adds no longer hides the Gateway's other listeners when you attach a route: that listener accepts no route, and the others still show.
