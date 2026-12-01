---
default: patch
---

# CloudNativePG objects are read by their own schemas

Zeabur now reads CloudNativePG clusters, scheduled backups, backups and Barman Cloud object stores with types made from the CRDs of CloudNativePG v1.30.1 and plugin-barman-cloud v0.15.1. An object that does not match its definition, such as a cluster without `spec.instances` or a condition without a reason, shows only its name, labels and annotations, without the details read from its spec or status.
