---
default: patch
---

# A Job that failed hours ago says why

The diagnosis of a failed task now reads the Job's `Failed` condition, what the container printed when it stopped and what the object that runs it (a K8up `Prune`, for example) recorded, before the cluster's events, which the cluster deletes after an hour. Objects shows a condition that is `True` with reason `Failed` as a problem, not as healthy.
