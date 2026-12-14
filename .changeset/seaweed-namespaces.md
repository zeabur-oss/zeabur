---
default: patch
---

# Choose the projects SeaweedFS Operator handles

SeaweedFS Operator still handles every namespace by default. In **Manage**, the settings above **Values** now show a switch for each on/off setting and a project picker for each list of namespaces. Turn off `rbac.clusterWide` and tick projects under `watchNamespaces` to limit the operator to them. The plan warns when the list leaves out a project that holds object storage or names a namespace that doesn't exist. Members see a note on the object storage page when SeaweedFS isn't handling their project.
