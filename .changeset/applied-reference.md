---
default: patch
---

# Apply errors identify objects by API version, kind and name

The applied and unknown objects in an apply error no longer include the redundant `plural` field.
