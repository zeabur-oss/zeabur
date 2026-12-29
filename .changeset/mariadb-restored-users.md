---
default: patch
---

# A restored MariaDB accepts the app user's password

A new database restored from a MariaDB backup could refuse the app user's password until it restarted. The restored users now work as soon as the restore ends, also with backups you already have.
