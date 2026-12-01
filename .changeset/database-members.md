---
default: patch
---

# A database lists every pod and volume its operator made for it

A database's members are now the pods and volume claims whose owner references lead to the database's object, whatever their labels. Click the instance count on the database's overview to see each pod with its logs and YAML, and the database's volumes. Before, Zeabur found them by each operator's naming convention and missed the ones that did not follow it.
