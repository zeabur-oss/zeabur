---
default: patch
---

# Removing a member no longer depends on reading each of their sessions

Removing a member deletes their role bindings and their account. Their sessions, passkeys, linked accounts and setup links stop working with the account, and Kubernetes deletes them. A session or passkey that Zeabur OSS can't read no longer blocks the removal.

API tokens now share one ClusterRoleBinding, `zeabur-api-tokens`, which the chart creates and removes. Their rights stay the same. The ClusterRoleBinding that an earlier version made for each token gives the same rights and can stay.
