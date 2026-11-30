---
zeabur: patch
---

A Job that failed hours ago now shows why: the diagnosis reads its `Failed` condition, the container's exit message and what the object that runs it recorded, before the Events that the cluster has already deleted. The objects page no longer shows a condition that is `True` with reason `Failed` as healthy.
