---
default: patch
---

# A CloudNativePG field Zeabur cannot read leaves out only what needs it

A CloudNativePG database whose object has a field of another shape than Zeabur expects, such as one a newer operator version changed, now shows the rest of its values. Before, the whole database could not be read. The instance count and the conditions decide the state, and the plugin and store fields decide the backups. When one of them does not read, the database page lists the field and the operator version under "Zeabur cannot tell", and the backups answer lists the same.
