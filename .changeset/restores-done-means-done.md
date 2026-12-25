---
default: patch
---

# Restores no longer mix with data that is still being written

You can restore a backup into the same disk only once nothing uses it. The form names the service that still runs, with a button to stop it, and you start the service again after you check the files. Before, the restore started while the service was still shutting down, which could damage a database.

A copy of a MongoDB database shows as restored only after its restore has ended well. Before, a copy that was still empty could show as restored.

Restoring a deleted project now stops when someone has made a project of the same name after you reviewed it. Before, the old project's services and data went into the new one.

Restoring a deleted project now also needs the right to create a namespace.
