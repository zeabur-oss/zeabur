---
default: patch
---

# See what a backup covered and check a restore before switching

Cluster backups show excluded projects, the schedule and the storage location. Incomplete backups and unreadable lists no longer look like a full backup or an empty list. A restore can report a failed copy or ask you to check the files or database when the operator cannot confirm the copy.

When clocks go back, you can choose either occurrence of a PostgreSQL restore time by its UTC offset. The choice stays the same through review.
