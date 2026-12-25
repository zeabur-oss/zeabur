---
default: minor
---

# Look at services outside Zeabur before you add them

The projects page now has a section **Other services in the cluster**. It lists each namespace that is not a project, with its CPU and memory, and opens like a project: you can read the state, logs and usage of its services first. The list has every namespace you may read, even one you may not add; system namespaces show when you turn on **Show system components**.

At the top of its page, **Add to Zeabur** makes it a project, after you review the change. Nothing that runs in it changes. **Create service** and the settings appear after you add it. System namespaces open too, but cannot be added.

In the API, a namespace in `GET /projects` that is not a project has `canRead` in place of `canAdopt`. `GET /projects/{project}/namespace` still has `canAdopt`.
