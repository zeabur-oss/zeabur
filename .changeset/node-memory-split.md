---
default: patch
---

# The Nodes page splits each node's memory by who uses it

With metrics-server installed, each node on **Cluster** → **Nodes** shows its memory in four parts: the system, Zeabur components, services and free. Below the split, a line says how much memory the node's replicas reserve of its allocatable memory, and **Out of memory** shows there when the kubelet reports memory pressure.
