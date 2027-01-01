---
default: patch
---

# Workloads of other extensions are no longer taken for Kubernetes workloads

Volcano has a `Job` of its own, and OpenKruise a `StatefulSet`. Zeabur OSS took their pods for those of the Kubernetes workload with the same name, so a server's service list and the cluster's events could link to the wrong service. They now link only to workloads of Kubernetes itself. When you delete a service whose TLS Secret Knative made, the review now says that the Secret stays.
