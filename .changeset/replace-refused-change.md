---
default: patch
---

# A change Kubernetes cannot make in place is planned as a replace

A change Kubernetes refuses to make to an existing object, such as a new selector for a StatefulSet, no longer stops the plan. The plan deletes the object and creates it again, and the preview shows both steps, with the warning for data that goes with the deletion. Apply waits for the deletion to finish before it creates the object. The deletion is refused as any other: an object Helm, Argo CD or Flux manages, or one a controller owns, is not replaced. A Secret is not replaced.
