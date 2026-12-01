---
default: patch
---

# Restart a PostgreSQL database, and see what deleting a database takes with it

The delete plan of any object lists every object whose owner references lead to it, of any kind, such as a PodDisruptionBudget or a custom resource.
