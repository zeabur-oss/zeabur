---
default: patch
---

# A database shows even when its backups cannot be read

When you may list a project's databases but not their backups, backup policies or backup Jobs, the databases page now lists the databases and says their backups could not be read. Before, the whole engine showed as refused. Exporting a Dragonfly database now says that Dragonfly has no dump to export, instead of that the database could not be found.
