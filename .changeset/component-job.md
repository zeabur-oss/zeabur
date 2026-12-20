---
default: patch
---

# Components install through one Job each

When the catalog names a Job image, installing a component writes one Job in the `zeabur-components` namespace. The Job runs `helm` and `kubectl` as `cluster-admin`, and the Components page shows its steps, the objects that are not ready yet, and its raw log. The chart adds the namespace, its ServiceAccount and the ClusterRoleBinding.
