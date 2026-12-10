---
default: patch
---

# A config file or secret is shared when several services read it

Project settings no longer has a **Shared variables** section, and Zeabur no longer uses the `zeabur.com/shared-variables` label. A config file or secret that two or more services read is shared, whatever made it, and its editor lists every service that reads it. On a service's **Variables** tab, **Read a config file or secret** lists every config file and secret of the project and says which other services already read the one you choose. A config file or secret that no service reads shows as **Unused** under **Other objects**, where you can delete it. A label left on an existing object changes nothing, so there is nothing to do when you upgrade.
