---
default: patch
---

# One refusal code for a domain feature a route cannot carry

- A plan that asks for a chosen certificate on a domain of a Gateway API `HTTPRoute` is refused with `feature_unsupported`. Before, the code was `parent_with_certificate` when adding the domain and `certificate_needs_ingress` when changing its certificate.
