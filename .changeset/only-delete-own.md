---
default: patch
---

# Keep shared routes and certificates when changing a service

Deleting a service now keeps routes that also send traffic to resources such as storage buckets, even when you continue an interrupted deletion. When you use your own certificate for one domain, other domains keep their shared certificate.

If you delete a service and create another with the same name, you can only roll back to releases of the new service.

**Close** now deletes a public port only when its Service carries the `zeabur.com/service` label for that workload. For ports opened before v0.3.14, follow the upgrade notes to delete the Service with kubectl or label it to restore **Close**.
