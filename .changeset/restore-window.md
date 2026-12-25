---
default: patch
---

# Restoring PostgreSQL to a time says when that time may not be reachable

Some changes may not be backed up right after a PostgreSQL database moves to another replica, or after its backups were off for a while. When you choose a time from then, the form now says so. If the restore fails, choose a backup. A restore makes a new database, so the original isn't changed.
