---
default: patch
---

# Backups read Velero where Zeabur installs it

Zeabur reads Velero only in the namespace its catalog component installs it in. A Velero installed in another namespace is not Zeabur's: its locations, schedules and backups no longer appear on the Backups pages or count when a project is deleted. Before, Zeabur picked a namespace from the objects it could list, so a second install could change what the pages showed.
