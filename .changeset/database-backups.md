---
default: minor
---

# Database backups say how far back you can restore, and restore from there

The **Backups** tab of a database starts with the time its data can be restored to and whether new data is still backed up. It also says when backups fail, when one is stuck and when they could not be read. If the cluster has a storage location, **Start backups** turns backups on without a form.

Databases and volumes use one restore form. It asks for the time and the place, lists what happens, and puts the data in a new database or a new volume. A volume can also be restored over the current one, after you confirm that its files are cleared. When a restore is done, the same page switches the services over, and back again if needed.

The API adds `backups.standing`, `backupAbilities` and `restored.stage` to a database and `restoredFrom` to a volume's restores, and drops `backups.recoveryWindow`. Restoring over a volume that another running service mounts is refused.
