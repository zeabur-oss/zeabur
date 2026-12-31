---
default: patch
---

# One answer about the backups of a database

A PostgreSQL database with a good daily backup and a failing log archive now appears as failing under **Cluster** → **Backups** and on the database's overview, as it already did on the project's **Backups** tab. The list of what a project's deletion takes says **Backups off** for a database whose backups are turned off, no longer **No schedule**. For the whole project, **Restore project** shows only when a complete backup can be restored.

In `GET /api/v1/projects/{project}/backups`, `coverage[].state` of a database is now the state in its `standing`, so it can also be `stalled`, `off` or `notInstalled`. The fields `cluster` and `unscheduled` are gone. The row of the namespace in `coverage` says how the whole project stands.
