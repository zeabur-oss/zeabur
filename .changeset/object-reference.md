---
default: patch
---

# One object reference in the API

Every reference to a Kubernetes object in the API is now `ObjectReference`, with the core/v1 fields: backup objects, what an apply wrote, and what a refused apply wrote before it. The Objects route and a `delete` change take the object's kind as well as its plural. Evidence carries the value read beside its reference, and a diagnosis's fault names its `layer`.
