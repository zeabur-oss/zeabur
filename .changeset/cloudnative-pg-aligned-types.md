---
default: patch
---

# A PostgreSQL database with no status yet shows as starting

Zeabur now reads CloudNativePG's clusters, scheduled backups and backups, and the Barman Cloud plugin's object stores, through small types that are checked against the CRDs. A PostgreSQL database with no status yet, or with no `Ready` condition yet, shows as starting, not unknown. A backup with no status yet shows as running.

A cluster that does not read shows as one row that says why, and the other databases still show. A backup or schedule that does not read stays as a row that says why. An object store that does not read is named, and the backups of its database are shown as unknown; before, it made the whole database fail to read.
