---
default: patch
---

# The components page shows the real state of each component

**Cluster** → **Components** lists the installed components with what they are for, their state and memory. A component is shown as running only when its pods are ready. One that stopped comes first, with the name of what has no ready replica and a link to its logs. The search finds a component by its name or by what it is for.
