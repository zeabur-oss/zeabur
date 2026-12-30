---
default: patch
---

# A value that someone else changes after your review stays

- When you upgrade an app and choose the template's value for a field, Zeabur OSS checks that the field still has the value the review showed. If someone changed it in between, nothing is written and you review the upgrade again.
- The same applies when you copy the keys of a storage location into a secret that exists, and to the generated secret of an app that you upgrade.
