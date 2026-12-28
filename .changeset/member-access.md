---
default: patch
---

# Member access and API token lists match what Kubernetes allows

- Resetting a member deletes their setup links first, then all of their passkeys and sessions.
- A member or API token has a role in a project only when the RoleBinding names them. Saving their access replaces a RoleBinding that doesn't.
- The API token list shows when the last valid token of a name expires, even after you renew it for a shorter time.
- A live log stops when you sign out.
