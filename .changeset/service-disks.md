---
default: minor
---

# See where a service's files are kept, and add a disk without knowing storage classes

Each disk of a service is one row in **Settings** with its path, its space and the servers that have the data. Its drawer adds the use, the replicas and the latest backup, and offers only what can change on that disk. **Add disk** asks for a path and, where the cluster has a choice, whether to keep a copy on several servers or on one. It says beforehand whether the service is interrupted, that files already at the path are not moved, and that replicas sharing the disk run on one server. The new disk is added at once, with a review first when something needs a decision.

A disk on K3s's built-in local storage has no limit of its own, so its size is no longer shown as one. Deleting a disk takes a tick, says whether a backup can bring the files back, and offers a backup first when there is none.

The storage API reports whether a size is enforced (`ignoresSize`), how many copies a class keeps (`copies`), and which nodes have a healthy copy of a Longhorn volume (`nodes`).
