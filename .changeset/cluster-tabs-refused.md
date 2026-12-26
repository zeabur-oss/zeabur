---
default: patch
---

# Cluster keeps its tabs when you may not open Backups or Components

Someone without the rights for **Backups** or **Components** saw the whole **Cluster** page replaced by a note for administrators. The tabs now stay, and the page lists the missing rights with a ClusterRole to copy for an administrator.

The ClusterRole for **Backups** now also lists Deployments, which Zeabur needs to find Velero. Without it, the page stayed closed even after an administrator applied the role. **Backups** also names a single right that is missing, and storage locations you may not list no longer look like an empty list.
