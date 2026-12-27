---
default: minor
---

# Look at services outside Zeabur before you add them

The projects page now has a section **Other services in the cluster**. It lists each namespace that is not a project, with its CPU and memory, and opens like a project: you can read the state, logs and usage of its services first. The list has every namespace you may read, even one you may not add; the namespaces of Kubernetes, of Zeabur itself and of platform components show when you turn on **Show system components**.

At the top of its page, **Add to Zeabur OSS** makes it a project, after you review the change. Nothing that runs in it changes. **Create service** and the settings appear after you add it. Those of system components open too, without that button. `zeabur-s3-destinations`, which holds the keys of the storage locations, can no longer be a project.

In the API, `system` is true for all of these namespaces, not only for those of Kubernetes, and a namespace in `GET /projects` that is not a project has `canRead` in place of `canAdopt`. `GET /projects/{project}/namespace` still has `canAdopt`.
