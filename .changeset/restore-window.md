---
default: patch
---

# PostgreSQL offers any time only where its log is complete

The log of a PostgreSQL database can have a gap after the database moves to another replica, or after its backups were off for a while. **Any time** now starts at the first backup that finished after the last of these events, and the form says why. Earlier backups can still be restored. The server refuses a time outside the range.
