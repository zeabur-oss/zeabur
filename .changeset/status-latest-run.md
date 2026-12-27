---
default: patch
---

# Service status follows what runs now

- A scheduled task shows the health of its latest run.
- A replica that a failing init container holds back says why, and its restarts count.
- A service scaled to zero says so. Only a paused rollout shows as paused.
- A suspended build and a notification test leave the service list and its status alone.
