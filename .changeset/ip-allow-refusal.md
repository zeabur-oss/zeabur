---
default: patch
---

# An address limit on an HTTPRoute is refused as `feature_unsupported`

An address limit on a domain served by an HTTPRoute is refused with the code `feature_unsupported`, like basic auth on one, in place of `ip_allow_needs_ingress`.
