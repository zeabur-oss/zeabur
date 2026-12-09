---
default: patch
---

# Generated passwords are made when the plan is applied

The restic password of a volume backup and the passwords of a new or restored database are no longer in the plan: Zeabur makes them when the plan is applied. In the API, a planned write's `fill` is now `fills`, a list.
