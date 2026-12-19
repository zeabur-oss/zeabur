---
default: minor
---

# Services use the workload's `app.kubernetes.io/name` label as their default display name

Set a different name in the service's Settings, or clear it to use the label again. Without either, Zeabur shows the workload name. Changing the display name keeps the workload, its pods and its addresses in place.
