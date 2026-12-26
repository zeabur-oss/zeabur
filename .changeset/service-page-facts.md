---
default: patch
---

# Replicas by time of day, related services on Networking, and a reason when usage is missing

**Replicas** in a service's settings stays the same field when the number changes by time of day. **By time of day** under it lists the hours in words and says how many replicas run when hours overlap. If the cluster lacks KEDA, it is installed along with the first hours.

**Related services** on Networking has the evidence for each relation.

Without Metrics Server, Usage says so, offers to install it, and still shows what each replica reserves and its maximum.
