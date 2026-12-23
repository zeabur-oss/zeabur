---
default: minor
---

# See and filter the events of the whole cluster

**Cluster** has a new **Events** tab with the Kubernetes events of every namespace, so you can find out why something outside your projects is stuck, such as a system replica that waits for a node. It shows warnings by default and filters by namespace, kind, reason and text. An event about a service links to that service. Kubernetes keeps events for one hour by default, so older ones aren't listed.

`GET /api/v1/cluster/events` takes the new filters `kind`, `reason` and `text`, and names the service an event is about. The `scope` parameter is gone, and events from before a replica became ready are no longer left out.
