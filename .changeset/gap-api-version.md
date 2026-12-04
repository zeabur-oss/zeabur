---
default: patch
---

# A field Zeabur cannot read names its apiVersion

When Zeabur cannot use a field of an operator's object, the message now names the `apiVersion` it read the object as, such as `postgresql.cnpg.io/v1`, in place of an operator release. The release was typed by hand and could differ from the one the catalog installs.
