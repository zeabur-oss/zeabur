---
default: patch
---

# Failed component changes report the objects already written

When a component step fails, the API returns the confirmed writes in the problem’s applied field. It identifies dry runs in the error detail and reports writes with an uncertain outcome separately.
