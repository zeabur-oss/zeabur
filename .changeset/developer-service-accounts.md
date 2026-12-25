---
default: patch
---

# Developers can create every kind of database

A Developer could not create a MariaDB or a Dragonfly database, because Zeabur Catalog gives each a ServiceAccount of its own and the Developer role could only read them. The role can now create, change and delete the ServiceAccounts of its project. Developers still can't give an account permissions in the cluster.

A new ServiceAccount gets what is already granted to its name. If your cloud gives rights to ServiceAccounts, by name or by annotation, limit that trust to accounts that Developers can't create, such as those in a namespace that is not a project.
