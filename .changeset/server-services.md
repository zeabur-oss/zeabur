---
default: patch
---

# Find and restart busy services on a server

Sort running services by CPU, memory, replicas, or name. See which replicas are close to their memory limit, open logs or resource settings, and review a restart across projects. The review points out replicas on other servers.

The list replaces **Memory by part**, and `GET /cluster/nodes` no longer has `memory`.
