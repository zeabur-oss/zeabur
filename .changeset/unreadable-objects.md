---
default: patch
---

# Fields that do not read are reported

A plan, its preview, a project's gaps and an object's page now name a field that does not read
as its kind. Before, Zeabur read such a field as absent: a plan could skip a mount, a claim or a
route, and an object page showed no readiness.
