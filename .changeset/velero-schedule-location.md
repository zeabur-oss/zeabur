---
default: patch
---

# Backups show where each Velero schedule writes and whether Velero is running

Each schedule on the Backups page names the location its backups go to (the one it names, else the default one), with that location's status, its last run and its last complete backup, next to when it runs. A failed check of a location shows only its kind (keys refused, bucket missing, storage unreachable), never Velero's raw message with the endpoint or bucket. When Velero's server isn't available, the page says that no schedule will run.
