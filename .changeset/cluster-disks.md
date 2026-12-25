---
default: patch
---

# A Disks tab in Cluster

**Cluster** → **Disks** names the server that is running out of space, shows the room left on each server, and lists every disk you can read with its project and place. Search it, filter it by server or by disks that no Pod uses, and change or delete a disk there. The warning about a full server on the cluster's Overview now opens this tab with that server selected. New endpoint: `GET /api/v1/cluster/disks`.
