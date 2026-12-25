---
default: patch
---

# Pages act only on what you chose

- Deleting a service no longer deletes the build of another service that uses the same image repository. The review lists the service's own build, so you can keep it.
