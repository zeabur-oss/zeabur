---
default: patch
---

# A service shows only the pods its controller made

Health, rollout, restart and timeline views tie a pod to a workload by its controller's uid, as deletion already did. A pod of another Deployment that matches the same labels, a pod left by an older workload of the same name, and a pod made on its own no longer count toward a service. When the ReplicaSets cannot be read, a Deployment's pods are not shown rather than guessed from labels.
