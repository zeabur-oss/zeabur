---
default: patch
---

# New databases with two or more replicas go on a local disk

A Longhorn storage class with one replica and `dataLocality: strict-local`, such as Longhorn's `longhorn-local`, now shows as **Local disk**, and a volume on it shows the node it is kept on.

When you create a database with two or more replicas, the form picks a local disk: `longhorn-local` when the cluster has Longhorn, else `local-path` on K3s. The database already copies its data to its other replicas, so Longhorn no longer copies each write to other nodes again. A database with one replica keeps the cluster's default storage class. You can still pick another class. Databases that already exist keep their storage class.
