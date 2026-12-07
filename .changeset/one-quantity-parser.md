---
default: patch
---

# One quantity reader in the interface

The interface reads every Kubernetes quantity with one parser, so a size, a limit or an amount the API sends reads the same everywhere. Storage and volume sizes accept every quantity form Kubernetes accepts, such as `5G` and `1e9`.
