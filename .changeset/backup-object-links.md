---
default: patch
---

# Backup rows name their object

Each K8up, Velero and CloudNativePG schedule and backup in the project backups answer, and each Velero schedule and backup in the cluster backups answer, carries `object`: the namespace, API group, version, resource and name of the object it comes from, for the Objects page to open.
