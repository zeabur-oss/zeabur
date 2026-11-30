---
default: patch
---

# The project document names the owners of its objects

The project document now lists, in `owners`, the objects that its objects name as their controller, of any kind, up to the roots: a CronJob, a K8up `Schedule` and its `Backup` and `Prune` objects, a database operator's cluster. Each owner has its kstatus readiness, absent when you may not read it, and a `rollup`: the worst health of the owner and the objects below it, where only the newest run of each kind counts. Every workload names its `ownerReferences`. Jobs that another object controls are in the document, and the project's service list, health counts and project list leave them out, as they did for a CronJob's runs.
