---
default: patch
---

# Databases that don't read are no longer changed

When Zeabur can't read a database's definition, for example because a field has the wrong type, it now says so and refuses every change to that database. Before, some forms could start from empty values.

Restoring a backup into a new database no longer sends the original's passwords through your browser. Zeabur copies them inside the cluster, with your permissions, when you confirm.
