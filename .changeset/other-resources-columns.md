---
default: patch
---

# Other resources show the columns `kubectl get` prints

The Objects page lists the objects that belong to no service, database or disk under Other resources, one table per kind. Each table has the columns its CRD declares, with the values kube-apiserver computes for `kubectl get`; a CRD with no printer columns shows its name and age. A dot gives each object's state.
