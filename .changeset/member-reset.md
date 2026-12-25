---
default: patch
---

# Reset sign-in and Remove stop when a member's sign-ins could not all be read

**Reset sign-in** and **Remove** end a member's sessions and delete the ways they sign in. When Zeabur OSS could not read some of them, for example because the cluster did not answer or refused, it went on and reported success, and a session could stay open. It now stops before it deletes anything and says what it could not read.

If you reset or removed a member with an earlier version, check that no older session of theirs is left. As an administrator of the cluster, run this and look for their username with a time before the reset:

```sh
kubectl -n zeabur-identity get grants.identity.zeabur.com \
  -o custom-columns=NAME:.metadata.name,USER:.spec.user,CREATED:.metadata.creationTimestamp
```

To end such a session, delete its object with `kubectl -n zeabur-identity delete grants.identity.zeabur.com <name>`.
