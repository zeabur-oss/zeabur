---
default: patch
---

# Objects a service's workload controls show inside the service

A ConfigMap, Secret, volume claim, Service or Ingress whose owner references lead to a workload now belongs to that workload's service, even when the workload does not reference it. Before, such an object was listed among the project's other resources.
