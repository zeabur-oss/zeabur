---
default: patch
---

# A Velero object that does not match its definition is shown as unreadable

On the cluster Backups tab, a Velero location, schedule, backup or restore that does not match its definition now shows as a row with the reason, instead of a row with default values. The tab says it cannot tell how backups are doing, and the row counts for no backup total, no main location, no schedule and no latest backup. A backup whose volume backup does not match its definition shows its size as unknown, not as the sum of the others.
