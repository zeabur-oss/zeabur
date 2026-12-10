---
default: patch
---

# The server builds changes to running databases and object storage

Setting up, changing or turning off a database's backups, backing up now, removing a stalled backup, resizing a database, the MongoDB 8 memory setting, and adding or deleting a bucket or growing an object storage send one change each to `plan`. The server reads the database and builds the writes for its operator.
