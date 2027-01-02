---
default: minor
---

# Changes apply at once, and only the risky ones ask

A change that stops nothing, deletes nothing and takes nobody's access away is now applied at once, and the message offers **Undo** when the change can be taken back. Everything else asks in one kind of dialog, which says what goes, who is affected and when each disk was last backed up. You type a name only when a disk, a database, a bucket, an object storage or a project goes, so deleting a service that keeps its disk needs no name any more. **Make public** works from its own form.

`zeaburctl up` follows the same answer. When the plan needs a decision, it asks in the terminal, and in a script it writes nothing and exits with `4`.
