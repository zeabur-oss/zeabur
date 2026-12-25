---
default: patch
---

# A new schedule for cluster backups starts at 02:00 in your time zone

**Cluster > Backups** suggested 03:00 UTC, which is the middle of the working day in much of the world. It now suggests 02:00 in your browser's time zone, as databases and disks already do. Schedules you already have stay as they are.

Backup times are kept in UTC. Where clocks change for daylight saving time, the form now says that backups then run an hour later or earlier.
