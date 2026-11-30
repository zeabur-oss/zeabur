---
default: patch
---

# Object storage files in Zeabur Desktop and `zeaburctl ui`

The **Files** tab of object storage now works in Zeabur Desktop and `zeaburctl ui` with a cluster on another machine. Zeabur reaches the store's S3 gateway through a port-forward to one of its ready pods, with your rights, like `kubectl port-forward`. Without `create pods/portforward` in the project, the tab says that this right is missing.
