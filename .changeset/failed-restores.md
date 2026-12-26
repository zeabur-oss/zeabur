---
default: patch
---

# Check the data after a MariaDB restore

Zeabur OSS v0.3.x could show a failed MariaDB restore as successful even when the new database was empty. **Check the data in the new database before you delete the old one.** Zeabur OSS now shows a failed MariaDB restore for about an hour, and otherwise asks you to check the data.

When PostgreSQL or MySQL can't restore a backup into the new database, the **Backups** tab now says that the restore failed. Before, it said that the restore was running.

For MongoDB, **Back up now** waits until the database is ready for backups.
