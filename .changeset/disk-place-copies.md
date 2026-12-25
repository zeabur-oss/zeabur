---
default: minor
---

# A new disk is kept on several servers when the cluster can

A new disk went on the cluster's default storage, which on K3s keeps it on one server. When the cluster also offers a disk with a copy on several servers, such as Longhorn, and has more than one server, that one is now picked first, both for a service's disk and for a database with one replica. A database with several replicas stays on fast local disks, because it already copies its own data.

Each choice now says in one line how fast it is, how much space it takes, and what happens when a server fails. The form for a new database shows the choice without opening **More settings**. Disks you already have stay where they are.
