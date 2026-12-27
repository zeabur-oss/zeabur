---
default: patch
---

# Server pages no longer promise what they could not check

Before you reserve or drain a server, Zeabur now names the services that can't start anywhere else, because their disk is only on that server or because no other server can take them. Reserving the server then asks you to confirm. The drain preview also lists the replicas whose scratch space is deleted.

When Zeabur can't read the servers, the disks or the projects, removing a server, the Cluster page and the Backups page say so. The Cluster page also shows a server that went down without waiting for the list of problems.

A change that the cluster refuses keeps its reason when a secret value is a common word.
