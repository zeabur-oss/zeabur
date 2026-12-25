---
default: patch
---

# Cluster → Disks opens quickly in a cluster with many projects

The page now lists every disk with one request, however many projects there are. Without permission to list every disk in the cluster, it links to the disks of each project.

This page and a project's **Data** page no longer call a disk **Unused**. They say **No Pod using it** when no known service or database has the disk and no Pod mounts it now. The review before you delete such a disk says that a stopped service or a scheduled job has no Pod, but may still need it.
