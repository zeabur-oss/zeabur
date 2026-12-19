---
default: patch
---

# Plans read workload references from the same evidence as the graph

A plan that changes a ConfigMap or Secret now also names a workload that lists it in a pod volume
no container mounts: kubelet still needs the object to start the pod. Deleting a claim that a
StatefulSet's claim template made warns that the StatefulSet still uses it for every ordinal, not
only the first.
