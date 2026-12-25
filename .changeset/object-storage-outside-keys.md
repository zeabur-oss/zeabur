---
default: minor
---

# See and revoke object storage keys made outside Zeabur

The access keys of an object storage now include the ones made with kubectl or GitOps, and you can revoke them on the same page. For a key whose access is set outside Zeabur, the page says so and links to its YAML. Revoking deletes the key. Its policy and user go too only when they have the same name as the key and nothing else uses them. When a key would keep working, for example because it is set to keep working after it is deleted, the page says so instead of offering to revoke it.
