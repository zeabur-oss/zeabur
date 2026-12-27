---
default: patch
---

# Zeabur OSS says when it can't read an object instead of going on without it

- When you remove a domain or delete a service with everything it made, and its uptime check or autoscaler can't be read, the review stops and names that object. Before, the object was left behind without a word, and the alert of the uptime check kept firing.
- When an update of Dragonfly or PostgreSQL would restart databases and one of them can't be read, the review stops and names it. Before, that database was missing from the list of databases that restart.
- A MongoDB database made from a backup no longer says that the restore failed when a newer restore can't be read. It says that the state isn't known.
