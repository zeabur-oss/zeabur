---
default: patch
---

# Basic auth on an HTTPRoute is refused as `feature_unsupported`

Basic auth on a domain served by an HTTPRoute is refused with the code `feature_unsupported`, like a chosen certificate on one, in place of `basic_auth_needs_ingress`.
