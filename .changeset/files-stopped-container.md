---
default: patch
---

# The Files tab shows a stopped container's mounts

When a container is not running, for example in `CrashLoopBackOff`, the Files tab no longer shows an error. It names the container's state, lists its mounts from the replica spec with each mount's `subPath` key, and opens the ConfigMap or Secret behind a mount, so a broken configuration can be fixed. Browsing files still waits until the container runs. The Files API answers such a container with the reader `notRunning` and its `reason`, and a mount's `part` flag is replaced by its `subPath`.
