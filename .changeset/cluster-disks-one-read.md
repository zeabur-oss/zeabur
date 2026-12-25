---
default: patch
---

# Cluster → Disks opens quickly in a cluster with many projects

The page now lists every disk with one request, however many projects there are. It no longer marks a disk as unused while the KEDA ScaledJob that uses it is idle, and marks none when something that can use a disk can't be read. Without permission to list every disk in the cluster, it links to the disks of each project.
