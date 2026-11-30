---
default: patch
---

# A large cluster's pods and events load in full

The 30-second deadline on a cluster call now applies to each page of the cluster-wide pod and event lists, not to the whole list. A large cluster whose pages keep arriving no longer fails the read.
