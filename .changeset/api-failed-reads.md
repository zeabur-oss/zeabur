---
default: patch
---

# A project that could not be read is never shown as healthy

The home page and the projects list say when a project's services, builds or databases could not be read, and no longer count that project as fine. Settings that could not be read say so, and a change to them is refused until they can be read again. In the API, a project in the list has `workloads`, with its health and services or the error, in place of `health`, `services` and `read`.
