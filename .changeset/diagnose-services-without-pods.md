---
default: minor
---

# The diagnosis reports a Service that selects no pod, and replicas that can't find each other

- A Kubernetes Service with the name of a workload whose selector matches no pod is now a problem of that service, with the selector and what to change.
- A StatefulSet with more than one replica whose `serviceName` names a missing Service, or one that doesn't select its pods, is a warning on that service.

The rule `stateful-service` is gone from the project's gaps. `service-selector` stays for a Service that belongs to no workload. `zeaburctl lint` prints both cases as problems now.
