---
default: patch
---

# Error pages on an HTTPRoute are refused as `feature_unsupported`

Error pages on a domain served by an HTTPRoute are refused with the code `feature_unsupported`, like basic auth on one, in place of `error_pages_need_ingress`.
