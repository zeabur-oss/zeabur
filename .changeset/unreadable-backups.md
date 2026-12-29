---
default: patch
---

# Backups that need an earlier backup key say so

If a Velero backup was made with another backup key, restoring from it now says so before anything changes, and tells you where to put the earlier key back. **Cluster** → **Backups** no longer says that all is well when the bucket holds backups Velero can't read, and **History** says how many there are.
