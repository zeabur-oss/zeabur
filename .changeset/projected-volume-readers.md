---
default: patch
---

# A plan names workloads that read a ConfigMap or Secret through a projected volume

A plan that changes a ConfigMap or Secret now lists a workload that mounts it only as a source of a
projected volume. Deleting the object, rolling back a workload and the connections between services
count these readers too.
