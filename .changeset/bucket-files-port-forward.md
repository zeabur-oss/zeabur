---
default: minor
---

# Object storage files are read with your own permission to forward a port

The **Files** tab of object storage reaches the store's S3 gateway through the Kubernetes API with your own permissions, like `kubectl port-forward`. It needs `create pods/portforward` in the project, which Developers have. People with a role of their own that lacks it see which permission is missing.
