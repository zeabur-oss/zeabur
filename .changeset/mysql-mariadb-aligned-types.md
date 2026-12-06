---
default: patch
---

# A MariaDB server with no status yet shows as starting

Zeabur now reads mariadb-operator's servers and backups, and MOCO's MySQL clusters and backup policies, through small types that are checked against the CRDs. A MariaDB server with no status yet, or with no `Ready` condition yet, shows as starting, not unknown.

A server or cluster that does not read shows as one row that says why, and the other databases still show. A backup or backup policy that does not read is named, and the backups of its database are shown as unknown. The backup Jobs of a MariaDB backup that does not read still show.
