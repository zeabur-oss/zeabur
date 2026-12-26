---
default: patch
---

# Only a StatefulSet's own disk can be restored over

Restore any other disk into a new disk, check the files, then switch the service to it. A disk that a StatefulSet made for itself can still be restored over while the service is stopped, because a StatefulSet can't switch to another disk.

A project's backup is restored and downloaded only from the storage location it names. If Velero no longer has that location, Zeabur OSS says so instead of using another one.
