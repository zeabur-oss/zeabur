---
default: patch
---

# The service overview shares simultaneous project reads

When you open a service, its project, rollout and route trace can use one fresh project snapshot. Each request still uses your cluster connection. Route checks run independently of rollout progress.
