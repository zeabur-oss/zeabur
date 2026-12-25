---
default: patch
---

# Replicas by time of day, related services in the status card, and a reason when usage is missing

**Replicas** in a service's settings stays the same field when the number changes by time of day. **By time of day** under it lists the hours in words and says how many replicas run when hours overlap. If the cluster lacks KEDA, it is installed along with the first hours.

Overview names what a service connects to and what uses it, with the state of a service it needs that has a problem. **Related services** on Networking has the evidence for each relation.

Without Metrics Server, Overview and Usage say so, offer to install it, and still show what each replica reserves and its maximum.
