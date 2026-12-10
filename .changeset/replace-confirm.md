---
default: patch
---

# The plan says why it deletes and creates an object again

When Kubernetes cannot change an object in place, the plan dialog now says that Zeabur deletes the object and creates it again. If this also deletes the data in its volumes, you type the object's name to confirm.
