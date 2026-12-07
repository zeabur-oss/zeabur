---
default: patch
---

# Workload readiness from kstatus

A workload in the API sends its kstatus `readiness` and its `status.conditions` as the controller writes them, in place of `phase`. A placed object and an other resource send `readiness` in place of `state`. A placed root, a tab and an other resource send `health` for the status dot.
