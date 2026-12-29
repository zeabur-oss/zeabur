---
default: patch
---

# Backups that need an earlier backup key say so

If a Velero backup was made with another backup key, the review before a restore now says so and tells you where to put the earlier key back. **Cluster** → **Backups** no longer says that all is well when the bucket holds backups Velero can't read, and **History** says how many there are.
