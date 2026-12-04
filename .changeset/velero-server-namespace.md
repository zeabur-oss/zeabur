---
default: patch
---

# Backups read Velero where its server runs

Zeabur finds Velero's server Deployment by the labels of the chart or `velero install` and reads Velero in that Deployment's namespace. A Velero you installed yourself in another namespace now shows on the Backups pages. Before, Zeabur picked a namespace from the objects it could list, so a stray location in another namespace could change what the pages showed. When Velero servers run in two namespaces, the Backups page says it cannot tell which one holds the cluster's backups instead of picking one.
