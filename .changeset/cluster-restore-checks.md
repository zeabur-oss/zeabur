---
default: patch
---

# Restoring a project from a cluster backup says what it can bring back

- Zeabur OSS reads the list of what the backup holds when the backup's own settings leave it unclear, and refuses one that can't hold the whole project.
- It says that it can't confirm which disks were copied, even when file backup was on.
- A copy of a project leaves the disk backup schedules behind, so it doesn't write into the original's backups. Set up its backups separately.
- A failed backup keeps the reason that was recorded, whatever the backup location says today.
- A schedule keeps a retention that isn't in whole days until you enter a number, and its five fields are checked before the review.
