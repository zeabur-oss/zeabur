---
default: patch
---

# ClusterIssuers and HTTPRoutes are read against their CRDs

Zeabur reads cert-manager's `ClusterIssuer` and the Gateway API `HTTPRoute` through types that a test checks against the CRDs the catalogue installs. A `ClusterIssuer` that does not read no longer stops the cluster page from listing the other issuers: it shows with what could not be read. An issuer with no status yet shows as not reported. A route whose spec or status does not read names that part as a gap, and the other part still reads.
