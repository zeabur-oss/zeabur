---
default: patch
---

# A component Job says where it stopped, and removal runs through it

A component Job that stops on fields other tools own lists each field and the tool that owns it, and the dialog offers to take them over. Removing a component writes its Job too: the Job upgrades the components it added to, removes its releases in reverse order and deletes its values Secrets. Namespaces and CRDs stay.
