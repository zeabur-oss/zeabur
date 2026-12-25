---
default: patch
---

# Pages no longer promise that data is safe when it isn't

**Pause all services** and **Restart all services** now list the data that gets lost, such as disks that Kubernetes deletes when a service scales down. "Data and settings stay" shows only when nothing is lost.

A disk shows a restore point only when a snapshot of it is in the backup storage, and deleting a disk offers a restore only from a backup that is there.

The page of a restored database now names every service that still reads the original, including services that import its Secret whole and services that another tool manages. When Zeabur can't read the services, the page says so and no longer says that no service reads it.
