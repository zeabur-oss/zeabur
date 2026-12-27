---
default: patch
---

# Clearer warnings before you remove a server, restore data or change an exception

- Removing Local Path Provisioner shows which disks use it even across storage classes. Disk settings show that these disks share the server's space.
- If unblocking an address again fails, Zeabur OSS tries to put back the old CrowdSec exception and tells you if you need to unblock the address again.
- When part of the PostgreSQL log may be missing, you can only choose restore times before the first possible break or after backups resume following the last one. You can still restore a backup.
- If a scheduled database backup stops running, Overview and Backups show when it stopped, even if a manual backup or another schedule succeeds.
- Removing a server asks for confirmation if too few of the remaining servers are ready to keep the cluster running.
- Zeabur OSS warns when a database image keeps its files outside your disk because an image volume or scratch space hides the disk mounted on a parent folder.
