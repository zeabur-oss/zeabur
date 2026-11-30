---
default: patch
---

# Usage views show the replicas that ran out of memory, not the ones near the limit

The **Usage** tab, the project's services table and **Cluster** → **Usage** no longer warn at 90% of a memory maximum, and a replica is no longer marked **At CPU max**. They mark a replica whose container last stopped with `OOMKilled`, as Kubernetes reports it, and say when it stopped. The API drops `nearLimit` from a project's usage and `nearMaximum` from the cluster usage.
