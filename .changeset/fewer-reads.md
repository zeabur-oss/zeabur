---
default: patch
---

# Open pages ask the cluster for less

- **Backups** refreshes while a backup or restore runs, after a change you make, and when you come back to the tab. While nothing runs, it no longer reads every project once a minute.
- A project's backups page checks its disks together instead of one by one.
- A server without problems opens without checking every project first.
- A domain's details stop checking while you look at another tab of the service.
- A build that runs for more than ten minutes updates every 30 seconds.
