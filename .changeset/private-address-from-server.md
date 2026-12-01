---
default: patch
---

# The server builds the private address Service

The Networking tab asks the server for the Service of a workload's private address, and the review and the "Use kubectl instead" box show that same Service. The box now always shows `kubectl apply` with the Service as YAML, never `kubectl expose`, and it appears once the port is valid.
