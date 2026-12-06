---
default: patch
---

# Backups of a database to an S3 destination save again

Saving a database's backups with an S3 destination failed with "The keys of an S3 destination go into a Secret given by its name, type and stringData only." Zeabur refused the label that marks the keys' Secret as the database's. It now keeps the label, so the backups save, and deleting the database also deletes that Secret.
