---
default: patch
---

# Zeabur Catalog v0.7.11

The MySQL and Dragonfly templates have a name input. It names the template's objects and its generated Secret, so they no longer take fixed names such as `dragonfly-auth`.

When you deploy one of these templates with a name such as `cache`, Zeabur keeps its generated password in the Secret `cache-auth` and labels each of its objects with `app.kubernetes.io/instance: cache`. Two copies with different names can then run in one project.
