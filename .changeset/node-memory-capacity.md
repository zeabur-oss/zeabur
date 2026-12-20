---
default: patch
---

# Node memory use is measured against the whole machine

The Nodes page measured a node's memory use against what is allocatable to replicas, but the figure counts the system's processes too. On a server with a large system reserve, a healthy node could show more than 100% used and 0 free. Memory use, its parts and the cluster total are now measured against the machine's memory, as the node's health already was. The hatched end of the bar is the system reserve, and the mark for what replicas reserve is on the same scale, so a mark past the hatched edge means replicas reserve more than they can get. Hover the bar to see how much is left to reserve. **Free** is now **Not in use**.
