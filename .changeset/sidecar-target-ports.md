---
default: patch
---

# Connection checks recognize ports on native sidecars

A private address pointing to a native Kubernetes sidecar's port no longer shows an unreachable warning when the sidecar declares that port.
