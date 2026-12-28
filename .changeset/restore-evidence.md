---
default: patch
---

# See whether a disk restore succeeded and retry a failed copy

Disk restores use restic’s result from the K8up log. Switch disks or start the service after a successful restore. If a copy fails, the page shows the reason and lets you try the same backup again. A missing log and a permission denial have separate next steps.

Project backups list the files they include and the disks they leave out. Cluster backup history shows the schedule, excluded projects and storage location. Partial backups and unreadable records stay visible. MariaDB restores show the Job result or a retained failure warning when available.

When clocks go back, you can choose either occurrence of a PostgreSQL restore time by its UTC offset. The choice stays the same through review.
