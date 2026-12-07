---
default: patch
---

# One object reference in the API

Every reference to a Kubernetes object in the API is now `ObjectReference`, with the core/v1 fields: backup objects, what an apply wrote, and what a refused apply wrote before it. The Objects route and a `delete` change take the object's kind as well as its plural. Evidence carries the value read beside its reference, and a diagnosis's fault names its `layer`.

Amounts of CPU, memory and pods are a core/v1 `ResourceList`, a map of quantity strings, everywhere the API returns them: node capacity, requests, limits and usage, namespace usage, template requests and container resources. A node's capacity and allocatable list every resource the kubelet reports.
