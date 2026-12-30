---
default: patch
---

# Show what a deletion or a pause really reaches

Deleting a database no longer takes the backup settings of a database of another kind with the same name. The review lists the disks of a MariaDB's MaxScale and all that the MongoDB operator deletes, and names the disks that stay when you can't list them.

Pausing a service says when its scratch space is emptied. A page opened before a service, disk or database was made again no longer deletes the new one, and a new disk no longer counts the backups of an earlier disk with the same name as its own.
