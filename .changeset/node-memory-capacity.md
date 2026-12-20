---
default: patch
---

# Node memory use is measured against the whole machine

The Nodes page measured a node's memory use against what is allocatable to replicas, but the figure counts the system's processes too. On a server with a large system reserve, a healthy node could show more than 100% used and 0 free. Memory use, its parts and the cluster total are now measured against the machine's memory, as the node's health already was. The hatched start of the bar is the system reserve, with the system's own use drawn inside it, so the bar shows when the system uses more than its reserve. The mark for what replicas reserve starts after the hatch. Hover the bar to see how much is left to reserve. **Free** is now **Not in use**.
