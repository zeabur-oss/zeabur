---
default: patch
---

# Objects with the same name are told apart

Deleting a database keeps the backup settings of other databases with the same name, also when there are more than two. Deleting a service keeps its limit on outgoing connections while another service with the same name uses it, and the review says so. A certificate Secret that you made yourself stays unless you choose it. When you delete an Ingress and make it again, the new one no longer shows the maintenance page of the earlier one.
