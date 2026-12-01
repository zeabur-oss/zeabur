---
default: patch
---

# A K8up schedule that cannot be copied is refused, not run without its backend

When Zeabur builds a K8up Backup or Restore from a Schedule and cannot copy the backend, Pod security context or Pod config, it now names the field and refuses the request. The volume restore shows the problem, and the schedule shows as unreadable with no run-now action. Before, the Backup or Restore was written without the schedule's backend.
