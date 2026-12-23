---
default: patch
---

# Delete a project with one deletion of its namespace

Deleting a project now deletes its namespace and nothing else first. Kubernetes deletes what is in it. Zeabur no longer deletes the databases first and waits up to a minute for them, so the page answers at once, and a deletion cannot stop halfway. The review says that everything in the project goes, also what is added after you opened it.

An empty project with a MySQL or MongoDB database can stay listed as **Deleting…** for a few minutes longer than before. You no longer need the right to delete its database objects, only the namespace.

**Force delete** now appears only when an object still waits for its finalizer five minutes after the deletion started. Until then the operator is usually still cleaning up.
