---
default: minor
---

# A service's settings are one page of rows

The **Settings** tab lists every setting in groups: **Source and version**, **Replicas and resources**, **Health checks**, **Volumes and schedules**, **Backups**, **How it runs**, and **Name and deletion**. Replicas, the version of an image and the memory limit are changed on the page; a health check, a volume, a registry login or the reserved resources open in a drawer. The bar at the bottom names each edit, such as "Replicas 2 → 3", and now also holds the permissions at run time and the restart on changed config files. YAML opens from its own row.

When Argo CD, Flux or Helm manages the service, the page shows the current values as text and says where to change them.

A volume whose size the cluster doesn't report can now change its path or turn read-only.
