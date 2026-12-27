---
default: minor
---

# Object storage files open with your own permissions

The **Files** tab of object storage reaches the store's S3 gateway through the Kubernetes API with your own permissions, like `kubectl port-forward`. It needs `get` and `create` on `pods/portforward` in the project, which Developers have. People with a role of their own that lacks them see which permission is missing.
