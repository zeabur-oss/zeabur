---
default: patch
---

# A Velero field Zeabur cannot read leaves out only what needs it

A Velero location, schedule, backup or restore with a field of another shape than Zeabur expects, such as one a newer Velero changed, now shows the rest of its values. Before, the whole object could not be read. The cluster backups page lists each field Zeabur could not use with the Velero version under "Zeabur cannot tell". Pausing a schedule, taking a backup now, and changing the location or the schedule keep every other field of the Velero object as it is.
