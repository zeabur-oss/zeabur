---
default: patch
---

# New services request 20m CPU

The Small size, which new services get by default, and the resources fix for a container that sets none now request 20m CPU instead of 100m. No CPU limit is set, so a service can still use idle CPU; a node now has room for more small services. Memory is unchanged.
