---
default: patch
---

# Backups show where each Velero schedule writes and whether that location's status is current

Each schedule on the Backups page names the location its backups go to (the one it names, else the default one), with that location's status, its last run and its last complete backup. A location Velero has not checked for a while shows as not checked lately instead of reachable, and a failed check shows only its kind (keys refused, bucket missing, storage unreachable), never Velero's raw message with the endpoint or bucket.
