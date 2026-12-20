---
default: patch
---

# Node memory use is measured against the whole machine

The Nodes page measured a node's memory use against what is allocatable to replicas, but the figure counts the system's processes too. On a server with a large system reserve, a healthy node could show more than 100% used and 0 free. Memory use, its parts and the cluster total are now measured against the machine's memory, as the node's health already was. Hover the memory bar to see what replicas reserve of what is allocatable, how much is left to reserve, and whether the kubelet reports memory pressure. **Free** is now **Not in use**, because it is the machine's memory less what the node uses, not the memory the host reports available.
