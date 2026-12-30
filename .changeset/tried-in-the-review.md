---
default: patch
---

# The review of a change tries it on your cluster first

Before you apply a change to a server, backup, member, channel or storage location, Zeabur OSS asks Kubernetes to try it as you. If Kubernetes would refuse it, for example because you lack a permission, you see that in the review and not after **Apply**. What the review shows is what Kubernetes answered, and **Apply** then sends exactly those writes. The YAML marks an object as **Not checked** when it can only be tried after another one is created.
