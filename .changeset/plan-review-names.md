---
default: patch
---

# Reviews name the right disk path, restart and object

- When a container uses one disk at two paths, the review says which path changes.
- After you change a config file or a Secret, the review also names services that use it through `subPath`. They see the change only after a restart.
- If an object you reviewed was replaced by another one with the same name, the new review says so, even when their YAML is the same.
