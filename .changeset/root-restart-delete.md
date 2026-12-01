---
default: patch
---

# Restart a PostgreSQL database, and see what deleting a database takes with it

A PostgreSQL database page has a Restart button. It sets the restart annotation on the CloudNativePG `Cluster`, as `kubectl cnpg restart` does, and the operator restarts the instances one at a time. Other engines do not show the button yet.

The delete plan of any object lists every object whose owner references lead to it, of any kind, such as a PodDisruptionBudget or a custom resource. Deleting a database now also lists the objects Zeabur made for it (passwords, backup settings and schedules), which the server finds, and names a Secret that another database still uses, which stays.
