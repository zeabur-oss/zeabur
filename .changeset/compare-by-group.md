---
default: patch
---

# Two workloads with one name are told apart by their API group

A project can have an OpenKruise `StatefulSet` `web` next to the one of Kubernetes. When you delete the OpenKruise one together with a ConfigMap, the review now says that the other `web` still uses the ConfigMap, and no longer lists that service as affected. It also warns about a service that has a second owner, because Kubernetes keeps the service until the last owner is gone. A server's list of services shows the API group when two rows have the same kind and name. A deletion that stopped can continue while the pods of an OpenKruise or database workload that it deleted are still stopping. An event of another extension's `ReplicaSet` no longer links to the service whose `ReplicaSet` has the same name.
