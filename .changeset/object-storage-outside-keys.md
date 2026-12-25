---
default: minor
---

# See and revoke object storage keys made outside Zeabur

The access keys of an object storage now show their real access even when they were made with kubectl or GitOps, and you can revoke them on the same page. Revoking deletes the key. Its policy and user go too only when they have the same name as the key and nothing else uses them. When a key would keep working, for example because its `reclaimPolicy` is `Retain`, the page says so instead of offering to revoke it.
