---
default: patch
---

# A database backup is restored from where it is stored

Zeabur OSS now reads where a database backup is stored from the backup itself, for PostgreSQL, MySQL, MariaDB and MongoDB. If you changed the storage location after a backup was taken, the backup stays in the list with the place it is in. A MySQL, MariaDB or MongoDB backup is restored from there, with the access keys the database uses now. To restore a PostgreSQL backup, switch the database back to that location.

If nothing records where a backup is stored, the list says so and the backup can't be restored. This can happen to a PostgreSQL backup from an earlier version if its storage settings were changed later.
