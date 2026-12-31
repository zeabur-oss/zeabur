---
default: patch
---

# Plans and Jobs are read once

- A **Deploy** with a warning shows the plan that raised it, without planning again.
- A Job is completed or failed only when Kubernetes says so. Between two tries it is in progress, and a volume restore keeps waiting for it.
