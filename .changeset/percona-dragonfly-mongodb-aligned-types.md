---
default: patch
---

# Percona MongoDB, MongoDB Community and Dragonfly are read through checked types

Zeabur now reads these three database kinds through small types that are checked against the operator CRDs. A database that does not read shows as one unreadable row, and the other databases still show. A database with no status yet shows as starting.
