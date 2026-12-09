---
default: patch
---

# Component removal survives a status write

Removing a component no longer fails with a conflict when a controller, such as cert-manager on its ClusterIssuer, updates an object's status while the removal runs.
