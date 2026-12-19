---
default: patch
---

# A StatefulSet owns the claims of its templates only when they carry its owner reference

Kubernetes keeps the PersistentVolumeClaims a StatefulSet's claim template made when the StatefulSet is deleted, unless its retention policy is `Delete` and the claims carry its owner reference. The graph now shows such a claim as made from the claim template, and as owned by the StatefulSet only when the owner reference is there.
