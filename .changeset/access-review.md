---
default: patch
---

# A change of access makes only the changes you reviewed

When you change or remove someone's access, or allow builds in projects, Zeabur OSS makes only the changes you reviewed. If another administrator gives the person a role at the same moment, that role stays, and **Members** shows it. A person or API token that gets a role while you remove it isn't removed yet: Zeabur OSS says which project the role is in, and you confirm again to remove that too.
