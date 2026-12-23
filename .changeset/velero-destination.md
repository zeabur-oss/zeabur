---
default: patch
---

# Backups warns when the Velero component manages the default location

Change the destination in the component settings or clear its list of backup storage locations and wait for Helm to finish before editing the destination in Backups. This prevents Helm from writing an old bucket back over the selected destination.
