---
default: patch
---

# Clearer warnings before you remove a server, restore data or change an exception

- Removing Local Path Provisioner shows which disks use it and leaves out disks managed by K3s.
- If unblocking an address again fails, Zeabur OSS tries to put back the old CrowdSec exception and tells you if you need to unblock the address again.
- When part of the PostgreSQL log may be missing, you can only choose restore times outside that gap. You can still restore a backup.
- If a scheduled database backup stops running, you see when it stopped even if another schedule still works.
- Removing a server asks for confirmation if too few of the remaining servers are ready to keep the cluster running.
- Zeabur OSS warns when a database image keeps its files outside your disk even though you mounted the disk on a parent folder.
