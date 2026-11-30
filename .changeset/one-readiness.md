---
default: patch
---

# Objects and diagnosis read one readiness answer

An object's page now shows the failure that the server's readiness answer names, and the diagnosis of a failed task reads the same answer for the object that runs it. A `Completed` condition that is `True` with reason `Failed` (a failed K8up `Prune`) now also marks the owner as failed in the project page.
