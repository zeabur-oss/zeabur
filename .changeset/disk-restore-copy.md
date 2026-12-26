---
default: patch
---

# Only a StatefulSet's own disk can be restored over

Restore any other disk into a new disk, then switch the service to it and check the files. A disk that a StatefulSet made for itself can still be restored over while the service is stopped, because a StatefulSet can't switch to another disk.

A disk whose backups were stopped can be restored, with the keys and the user that they ran with. Backups of a disk can be stopped and set up again.

Backups in an earlier storage location are listed with their place. They can't be restored yet.

A project's backup is restored and downloaded only from the storage location it names. If Velero no longer has that location, Zeabur OSS says so instead of using another one.
