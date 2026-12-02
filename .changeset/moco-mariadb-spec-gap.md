---
default: patch
---

# A MOCO or mariadb-operator object without a spec is unknown

A MOCO cluster or backup policy, or a mariadb-operator server, with a missing or null `spec` no longer shows as a database with no backups. Its state, connection and backups are unknown, and the database page names the missing `spec`.
