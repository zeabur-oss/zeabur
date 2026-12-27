---
default: patch
---

# Templates no longer suggest deleting an object that already exists

When a project already has an object that a template would create, such as another application's secret, nothing is deployed and the page names the object. The page now suggests another project. It no longer says to delete the object first, because a secret can hold the other application's passwords.
