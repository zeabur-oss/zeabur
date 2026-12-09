---
default: patch
---

# Zeabur keeps its domain when an HTTPRoute serves it

With `httpRoute.enabled` and no Ingress, the `zeabur-system-hosts` policy found no domain of Zeabur OSS to keep, so a project's route could use it. The policy now also reads the HTTPRoutes of Zeabur's namespace. A project's Ingress can no longer set `spec.defaultBackend`, which takes every domain that no rule names.
