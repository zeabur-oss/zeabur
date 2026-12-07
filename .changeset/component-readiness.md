---
default: patch
---

# Issuer, certificate, builder, node and Reloader readiness from kstatus

A cert-manager issuer, a domain's certificate, a Zeabur Builder build and builder, a node and the Reloader Deployment send `readiness` by kstatus and `conditions` as their controller writes them, in place of their own readiness fields. An issuer, a certificate, the builder and Reloader also send `health` for their status dot. A Velero location sends `phase` as Velero writes it, `Available` or `Unavailable`, and no `phase` when Velero has not checked it.
