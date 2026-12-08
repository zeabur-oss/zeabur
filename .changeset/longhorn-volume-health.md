---
default: patch
---

# Longhorn volume health

A volume on Longhorn shows how many copies of its data are usable, next to its storage class. When Longhorn reports a volume as degraded or faulted, the service that mounts it shows a gap that opens its **Storage** tab. You see these details only if you may read `longhorn-system`; without that right the volume shows as before, with no error.
