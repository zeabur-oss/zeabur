---
default: patch
---

# A database backup is restored from where it is stored

After you change where backups are stored, you can still restore earlier MySQL, MariaDB and MongoDB backups from the list, without switching back. The current access keys must be able to read the old location. For MySQL, the current region is used too.

Earlier PostgreSQL backups leave the list within about half an hour after you change the location. Their files stay in the old location. To restore from them, switch back, back up once, then choose a time.

If the location is unknown, the list says so and you can't restore that backup. For older PostgreSQL backups, changing how long you keep backups can cause this. Once the next backup finishes, you can restore them again.
