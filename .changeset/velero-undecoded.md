---
default: patch
---

# A Velero object that does not match its definition is named, not shown as a default

The cluster backups answer now lists a Velero schedule, backup, location, restore or volume backup that does not match its definition in `undecoded`, with the object and the reason, and leaves it out of the lists. Before, it showed as a row with default values.
