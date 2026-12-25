---
default: minor
---

# See and revoke object storage keys made outside Zeabur

The access keys of an object storage now show their real access even when they were made with kubectl or GitOps, and you can revoke them on the same page. Revoking deletes the key and only the policies and users that no other key uses. When a key would keep working, for example because its `reclaimPolicy` is `Retain`, the page says so instead of offering to revoke it.
