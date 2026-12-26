---
default: patch
---

# A disk is restored into a new disk

Restoring a disk now writes the files to a new disk, and the original stays as it is. Check the files, then switch the service to the new disk. Only a disk that a StatefulSet made for itself is restored over, with the service stopped first, because a StatefulSet can't switch to another disk.

If you changed the storage location of a disk's backups, the earlier backups stay in the list with the place they are in. They can't be restored from Zeabur OSS yet.

A project's backup is restored and downloaded only from the storage location it names. If Velero no longer has that location, Zeabur OSS says so instead of using another one.
