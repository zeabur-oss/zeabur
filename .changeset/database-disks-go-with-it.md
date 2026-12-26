---
default: patch
---

# Deleting a database takes its disks with it

Deleting a MariaDB, Dragonfly or MongoDB Community database left its disks in the project, and the review didn't mention them. The disks kept taking space, and a new database with the same name could start on the old data. The review now lists these disks, and they are deleted with the database.

A disk that only has a matching name, such as one left by an older database, stays unless you select it.

- When one backup schedule of a database stops, its backups show as failing even if another schedule still runs.
- When you can restore a database to any time, the last time offered is where its log ends, even if a later backup exists.
- You can download a cluster backup without the right to list backup schedules.
- When a cluster backup is too large to read, Zeabur OSS says so instead of using only a part of it.
