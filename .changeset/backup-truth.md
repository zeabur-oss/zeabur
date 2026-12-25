---
default: patch
---

# Backups say when they have stopped, and where they are

**Cluster → Backups** no longer says that backups are running as planned because of an old good backup. It says so when Velero refuses the schedule, and when the schedule has missed two of its times. The time of the last complete backup no longer counts a backup that left some items out.

A PostgreSQL backup is restored only from the storage location it is in. After you change the location, the earlier backups stay in the list and name the location they are in. To restore one, switch the database back to that location. When Zeabur OSS can't tell where a backup is stored, it doesn't offer to restore it.

Backups taken before this version don't record their location. Zeabur OSS still restores those taken after the last change to the database's backup settings. If you changed the settings later than that, run **Back up now** to get a new backup you can restore.
