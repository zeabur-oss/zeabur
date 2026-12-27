---
default: patch
---

# A name that is taken no longer comes with the advice to delete

When a project already has an object that a template would create, such as a secret of another application, nothing is deployed and the page names the object. It now suggests another project instead of deleting the object first. A secret like this can hold the other application's passwords.
