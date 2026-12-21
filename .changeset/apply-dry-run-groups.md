---
default: patch
---

# Apply checks same-named objects in different Kubernetes API groups

When two objects share a resource name, namespace and plural in different API groups, Zeabur now dry-runs both before writing either. If admission rules change after preview, a refusal of the second object stops the batch before the first write.
