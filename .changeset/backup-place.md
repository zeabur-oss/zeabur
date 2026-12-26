---
default: patch
---

# A database backup is restored from where it is stored

After you change where backups are stored, earlier MySQL, MariaDB and MongoDB backups stay in the list. Zeabur OSS restores each one from where it was saved, with the current access keys and, for MySQL, the current region. You don't have to switch back.

Earlier PostgreSQL backups leave the list within about half an hour after you change the location. Their files stay in the old location. To restore from them, switch back, back up once, then choose a time.

If the location is unknown, the list says so and you can't restore that backup. For older PostgreSQL backups, changing how long you keep backups can cause this. Once the next backup finishes, you can restore them again.
