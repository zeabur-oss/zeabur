---
default: patch
---

# Backups read Velero where its server works

Zeabur finds Velero's server Deployment and reads the namespace it works in, the way Velero itself decides it: the `--namespace` argument, else `VELERO_NAMESPACE`, else `velero`. A Velero you installed yourself in another namespace now shows on the Backups pages and counts when a project is deleted. Before, Zeabur picked a namespace from the objects it could list, so a stray location in another namespace could change what the pages showed. When two Velero servers work in different namespaces, the Backups page says it cannot tell which one holds the cluster's backups instead of picking one.
