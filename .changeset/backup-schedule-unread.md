---
default: patch
---

# Backing a disk up now no longer uses another schedule's storage

When a K8up Schedule of the project can't be read, backing a disk up now stops and names it. Before, the backup could go to the storage of another schedule. Stopping the backups of a disk and restoring one also name the Schedule or Snapshot that can't be read, instead of saying that there is none.
