---
default: patch
---

# A change that stops partway says exactly what was written

Every change you apply, in a project, the cluster, or members, now goes through one path. When it stops, the answer names what Kubernetes confirmed, the step it stopped at, and a write whose answer was lost.

A template upgrade that stops partway no longer blocks the next one. It stays in the deployment history as a version, so upgrade again or restore an earlier version.
