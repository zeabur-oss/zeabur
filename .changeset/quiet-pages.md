---
default: patch
---

# Pages ask the cluster less often

The **Backups** tab asks about restores again only while one runs, and the runs of a scheduled task no longer read the whole project. A service or database that hasn't come up after 10 minutes is read every 30 seconds instead of every 5. The domains on the **Networking** tab are checked again only while that tab is open.
