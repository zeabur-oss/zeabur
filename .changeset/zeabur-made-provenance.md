---
default: patch
---

# Deleting a service no longer selects a hand-made object only because of its label

Deleting a service selects an object by default only when its `managedFields` show that Zeabur or a template's install wrote Zeabur's label, or, for a route "Add domain" created, that Zeabur wrote the route. A ConfigMap, Secret or autoscaler made with YAML or another tool that carries `app.kubernetes.io/name: <service>` is still offered but not selected. Select it in the list to delete it with the service.
