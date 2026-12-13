---
default: patch
---

# Keep project object storage running with scoped SeaweedFS permissions

When you upgrade SeaweedFS Operator to chart 0.2.0 or later, review the namespaces in the component plan. The operator can read and write every Secret in those namespaces. Creating a store or bucket adds the project automatically. Deleting the namespace removes its access.
