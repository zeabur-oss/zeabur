---
default: patch
---

Workloads send their kstatus `readiness` and their `status.conditions` as written, in place of `phase`. Placed objects and other resources send `readiness` in place of `state`; services, tabs and other resources send `health` for the status dot.
