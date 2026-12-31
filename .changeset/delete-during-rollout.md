---
default: patch
---

# You can delete a service while it is still starting

- Deleting a service, a project, a notification channel or another object no longer says "It changed after you reviewed it" when Kubernetes only updated its status. If another object was made with the same name in the meantime, it stays.
- When Zeabur OSS doesn't know whether a variable was saved and you continue, it asks you if the container at that place in the pod is another one by now.
