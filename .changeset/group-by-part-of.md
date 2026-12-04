---
default: patch
---

# Services group by app.kubernetes.io/part-of, and the sidebar has no role sections

A workload with no `zeabur.com/group` label is now in the group its `app.kubernetes.io/part-of` label names, so the services of a Helm chart that sets `part-of` are listed together. An empty `zeabur.com/group` label keeps a workload in no group. When you move such a workload to **Ungrouped**, Zeabur sets that empty label. When you move it back to the group `part-of` names, Zeabur removes the label, so the workload follows the chart again.

The project sidebar no longer sorts services into role sections such as **Web** and **Data**. With no groups, it lists all services in one list. Each service still shows its role icon.
