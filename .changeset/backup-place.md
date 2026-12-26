---
default: patch
---

# A database backup is restored only from where it is stored

Zeabur OSS now reads where a database backup is stored from the backup itself. If you changed the storage location after a MySQL, MariaDB or MongoDB backup was taken, the backup stays in the list with its location. To restore it, switch the database back to that location.

Earlier PostgreSQL backups leave the list within about half an hour after you change the location. Their files stay in the old location. To restore from them, switch back, back up once, then choose a time.

If nothing records where a backup is stored, the list says so and the backup can't be restored. A PostgreSQL backup from an earlier version can also wait for the next backup: if its backup settings were changed later, such as how many days backups are kept, it can be restored again once the next backup has finished.
