---
default: patch
---

# A value that someone else changes after your review stays

- When you upgrade an app and choose the template's value for a field, the upgrade changes that object only while it is as the review showed it. If someone changed it in between, the upgrade stops there and you review the rest again.
- The same applies when you copy the keys of a storage location into a secret that exists, and to the generated secret of an app that you upgrade.
