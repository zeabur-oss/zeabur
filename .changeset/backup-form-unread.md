---
default: patch
---

# Backups no longer offers to set up what it couldn't read

When you weren't allowed to read Velero's storage locations or schedules, **Cluster > Backups** showed an empty setup form, as if none existed. The page now says that the location or schedule couldn't be read, and your backups stay above the settings. The same applies to a location or schedule whose definition isn't valid.
