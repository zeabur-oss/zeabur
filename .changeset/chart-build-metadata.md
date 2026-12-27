---
default: patch
---

# The Helm chart makes valid labels for a version that has a `+`

A chart version such as `0.4.0+build.1` no longer makes labels that Kubernetes refuses.
