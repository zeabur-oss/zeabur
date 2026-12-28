---
default: patch
---

# The backup list has every database backup you can restore

The list used to stop at the newest 20 runs, failed ones included. Now every finished PostgreSQL, MongoDB and MariaDB backup stays in it as long as you keep the backup.

MariaDB's list had only the latest 3 backups, however long you kept them. To change that for a database you already back up, open **Backup settings**, select **Change backups** and apply. New backups then stay in the list for the days you keep them, up to 100 backups. MySQL still lists the latest 3.
