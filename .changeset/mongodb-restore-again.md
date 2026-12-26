---
default: patch
---

# A failed MongoDB restore says why and can be tried again

When a MongoDB backup couldn't be restored into a new database, the original database's **Backups** tab and the new database's **Overview** show the operator's reason, with **Try again**. It restores the same backup into the same database, without YAML. Percona Operator for MongoDB 1.23.1 often starts the first restore too early and gives up, which leaves the new database empty.

The API adds `restored.failure` to a database, and `POST /api/v1/projects/{project}/databases/{engine}/{name}/restore/again/plan`.
