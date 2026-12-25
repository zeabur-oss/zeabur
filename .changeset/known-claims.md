---
default: patch
---

# Reviews of a deletion or a restore say only what is known

The review of a deletion no longer promises that something can be restored, or that nothing else uses it.

- Deleting a disk names the time of its last backup. It says that the disk has no backup only when every backup could be read.
- Deleting a project names when its last cluster backup ended. When the settings of a disk can't be read, the review says so.
- Deleting a database or a service lists what Zeabur OSS made for it.
- Restoring a disk or a database no longer says that no service uses the original. When none was found, it says what to change if you have one.
- A component's page says when the services that use it couldn't be read.
