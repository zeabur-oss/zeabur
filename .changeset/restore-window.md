---
default: patch
---

# Restoring PostgreSQL to a time says when its log may have a gap

The log of a PostgreSQL database can have a gap after the database moves to another replica, or after its backups were off for a while. When you choose a time that may be affected, the form now says so. If the restore fails, choose a backup. A restore makes a new database, so the original isn't changed.
