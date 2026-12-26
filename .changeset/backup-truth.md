---
default: patch
---

# Backups say when they have stopped, and where they are

**Cluster → Backups** no longer says that backups are running as planned because of an old good backup. It says so when Velero refuses the schedule, and when the schedule has missed two of its times. The time of the last complete backup no longer counts a backup that left some items out.

MySQL, MariaDB and MongoDB backups can be restored from their original location without switching back. PostgreSQL backups now record their location. Earlier PostgreSQL backups leave the list within about half an hour after a move. The files stay there. To restore from them, switch back, back up once, then choose a time.

Zeabur OSS also stops saying that data is safe when it doesn't know:

- A disk no longer says that its data survives the failure of a server when only the setting of its storage class is known.
- The review of a project deletion says that a volume's data stays only when it could read the PersistentVolume, and offers a cluster backup only when it could read one that has the project.
