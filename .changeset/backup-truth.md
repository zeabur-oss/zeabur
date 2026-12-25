---
default: patch
---

# Backups say when they have stopped, and where they are

**Cluster → Backups** no longer says that backups are running as planned because of an old good backup. It says so when Velero refuses the schedule, and when the schedule has missed two of its times. The time of the last complete backup no longer counts a backup that left some items out.

A PostgreSQL backup now records the storage location it is in. After you change the location, the earlier backups stay in the list and name the location they are in. To restore one, switch the database back to that location.

A schedule set up before this version doesn't record the location yet. Open the backup settings of each PostgreSQL database and save them once, so that later backups do. You can still restore a backup without a recorded location. The restore won't find it if the storage location was changed after it was taken.

Zeabur OSS also stops saying that data is safe when it doesn't know:

- **Rewrite addresses** on a restored copy of a project stops with the reason when it can't read the services, ConfigMaps or Secrets of the copy.
- A disk no longer says that its data survives the failure of a server when only the setting of its storage class is known.
- The review of a project deletion says that a volume's data stays only when it could read the PersistentVolume, and offers a cluster backup only when it could read one that has the project.
