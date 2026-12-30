---
default: patch
---

# A project shows its databases together with its services

The databases of a project used to load after its services. Now they come in the same answer, so the map, the list and the sidebar are complete when they appear. If a database operator doesn't answer within 3 seconds, the page shows the rest and says which databases may be missing.

If you use the API, `GET /api/v1/projects/{project}` now has `databases`. `GET /api/v1/projects/{project}/databases` still gives the backups, restores and settings of each database. In `GET /api/v1/projects/{project}/backups`, each database in `coverage` now has its `standing` and `store`, the same as there.
