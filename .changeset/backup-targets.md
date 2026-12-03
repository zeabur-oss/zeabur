---
default: patch
---

# Each backed-up object shows one state on every screen

A project's backups now give each volume, database cluster and namespace one state (ok, failing, waiting for its first backup, no schedule, or unknown) and its own last ten backups, newest first. A volume's card lists only its own backups, with the schedule, the backup tool and the keys behind "Backup settings". When the project's Velero backup also copies the volume, one line says so. A failing backup shows in the project's Needs attention.

The `runs` list of `GET /api/v1/projects/{project}/backups` is gone, and each coverage row now has `state` and `points` in place of `lastRun`.
