---
default: patch
---

# Since when no Pod uses a disk

On Kubernetes v1.37 and later, the disks marked **No Pod using it** also say since which date, in **Cluster** → **Disks** and in a project's **Data**. The API gives it as `unusedSince` on each claim.
