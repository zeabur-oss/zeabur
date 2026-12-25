---
default: patch
---

# Pages no longer promise that data is safe when it isn't

**Pause all services** and **Restart all services** now list the data that gets lost, such as disks that Kubernetes deletes when a service scales down. "Data and settings stay" shows only when nothing is lost.
