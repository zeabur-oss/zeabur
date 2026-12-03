---
default: patch
---

# A database's Backups tab shows the same state as the project

The Backups tab of a database shows one state and the database's own last backups, the same card a volume has. It reads them from the project's backups, so the tab and Needs attention agree, and the tab no longer says there is no backup yet above a list of backups. This holds for every engine Zeabur backs up, not only PostgreSQL.

The `target` of a database in `GET /api/v1/projects/{project}/backups` has its `engine`, so databases of two engines may share a name. A database of MongoDB, MySQL or MariaDB now has a row with its state and backups too. The rule that a database has no backup schedule is still PostgreSQL's.
